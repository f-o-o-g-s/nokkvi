//! Theater Mode's moving light: the background behind the cover and the words
//! while a song's lyrics show beside the cover (ui-theater.md "The split").
//!
//! Slow fields of the playing cover's colours crossed by thin threads of
//! light, the ones on Harbour's sea floor (`harbour_light.wgsl`'s
//! `caustic_at`), dimmer behind the words. No feedback buffer: the picture is
//! a function of the pixel and a clock the frame tick runs
//! (`state::TheaterSplit::light_clock`), so it stands still whenever no frame
//! is asked for.

use iced::{
    Color, Element, Length, Rectangle, Widget as _, mouse, wgpu,
    widget::shader::{self, Viewport},
};

const WGSL: &str = include_str!("theater_light.wgsl");

/// The colours the light is made of, in display space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LightColors {
    /// What the fields drift over.
    pub ground: Color,
    pub field_a: Color,
    pub field_b: Color,
    /// The threads run from one of these into the other.
    pub thread: Color,
    pub thread_b: Color,
}

impl LightColors {
    /// `self` turned `t` of the way into `to`.
    pub(crate) fn toward(self, to: Self, t: f32) -> Self {
        let mix = |a: Color, b: Color| Color {
            r: a.r + (b.r - a.r) * t,
            g: a.g + (b.g - a.g) * t,
            b: a.b + (b.b - a.b) * t,
            a: 1.0,
        };
        Self {
            ground: mix(self.ground, to.ground),
            field_a: mix(self.field_a, to.field_a),
            field_b: mix(self.field_b, to.field_b),
            thread: mix(self.thread, to.thread),
            thread_b: mix(self.thread_b, to.thread_b),
        }
    }
}

/// What the light is drawn with this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TheaterLight {
    pub colors: LightColors,
    /// The light's own clock, in seconds.
    pub clock: f32,
    /// The words' column, its left and right edge as shares of the width.
    pub words: (f32, f32),
    /// The whole layer's opacity (it fades in over the panel it replaces).
    pub opacity: f32,
    /// A light theme: the ground is pale and the words are dark.
    pub day: bool,
}

/// The GPU uniform. Mirrors `struct Light` in `theater_light.wgsl` field for
/// field (`the_uniform_matches_the_shaders_layout`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct LightUniform {
    frame: [f32; 4],
    words: [f32; 4],
    ground: [f32; 4],
    field_a: [f32; 4],
    field_b: [f32; 4],
    thread: [f32; 4],
    thread_b: [f32; 4],
}

// SAFETY: `repr(C)`, every field an `f32` array, no padding (all 16-byte
// rows), so any bit pattern is valid and the bytes are fully initialized.
unsafe impl bytemuck::Pod for LightUniform {}
unsafe impl bytemuck::Zeroable for LightUniform {}

/// The light over all the room it is given. Event-transparent.
pub(crate) fn theater_light<'a, M: 'a>(light: TheaterLight) -> Element<'a, M> {
    iced::widget::shader(LightProgram(light))
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
}

struct LightProgram(TheaterLight);

impl<Message> shader::Program<Message> for LightProgram {
    type State = ();
    type Primitive = LightPrimitive;

    fn draw(&self, _state: &(), _cursor: mouse::Cursor, bounds: Rectangle) -> LightPrimitive {
        let light = &self.0;
        let rgb = |c: Color| [c.r, c.g, c.b, 1.0];
        LightPrimitive(LightUniform {
            frame: [
                bounds.width.max(1.0),
                bounds.height.max(1.0),
                light.clock,
                0.0,
            ],
            words: [
                light.words.0,
                light.words.1,
                light.opacity.clamp(0.0, 1.0),
                if light.day { 1.0 } else { 0.0 },
            ],
            ground: rgb(light.colors.ground),
            field_a: rgb(light.colors.field_a),
            field_b: rgb(light.colors.field_b),
            thread: rgb(light.colors.thread),
            thread_b: rgb(light.colors.thread_b),
        })
    }
}

#[derive(Debug)]
pub(crate) struct LightPrimitive(LightUniform);

impl shader::Primitive for LightPrimitive {
    type Pipeline = LightPipeline;

    fn prepare(
        &self,
        pipeline: &mut LightPipeline,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _bounds: &Rectangle,
        _viewport: &Viewport,
    ) {
        // Theater Mode draws one, so one buffer serves.
        let mut uniform = self.0;
        uniform.frame[3] = if pipeline.decode_srgb { 1.0 } else { 0.0 };
        queue.write_buffer(&pipeline.uniform, 0, bytemuck::bytes_of(&uniform));
    }

    fn draw(&self, pipeline: &LightPipeline, render_pass: &mut wgpu::RenderPass<'_>) -> bool {
        render_pass.set_pipeline(&pipeline.pipeline);
        render_pass.set_bind_group(0, &pipeline.bind_group, &[]);
        render_pass.draw(0..3, 0..1);
        true
    }
}

pub(crate) struct LightPipeline {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    /// iced's surface is normally non-sRGB, where display-space values pass
    /// straight through; an sRGB target would brighten them, so the shader
    /// decodes first (as Harbour's light does).
    decode_srgb: bool,
}

impl shader::Pipeline for LightPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("theater light shader"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(WGSL)),
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("theater light uniform"),
            size: std::mem::size_of::<LightUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("theater light bind group layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("theater light bind group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("theater light pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("theater light pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // It fades in over the panel it replaces.
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            bind_group,
            uniform,
            decode_srgb: format.is_srgb(),
        }
    }
}

#[cfg(test)]
mod tests {
    use iced::wgpu::naga;

    use super::*;

    fn module() -> naga::Module {
        naga::front::wgsl::parse_str(WGSL).unwrap_or_else(|e| {
            panic!("{}", e.emit_to_string_with_path(WGSL, "theater_light.wgsl"))
        })
    }

    /// wgpu validates the WGSL at first paint and panics on an error.
    #[test]
    fn the_shader_compiles() {
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module())
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string_with_path(WGSL, "theater_light.wgsl")));
    }

    /// `bytemuck::Pod` turns a drift between the two declarations into silent
    /// reinterpretation.
    #[test]
    fn the_uniform_matches_the_shaders_layout() {
        let module = module();
        let (_, ty) = module
            .types
            .iter()
            .find(|(_, ty)| ty.name.as_deref() == Some("Light"))
            .expect("theater_light.wgsl lost `struct Light`");
        let naga::TypeInner::Struct { members, span } = &ty.inner else {
            panic!("`Light` is not a struct");
        };
        assert_eq!(*span as usize, std::mem::size_of::<LightUniform>());
        let shader: Vec<_> = members
            .iter()
            .map(|m| (m.name.as_deref().unwrap_or_default(), m.offset as usize))
            .collect();
        macro_rules! offsets {
            ($($field:ident),* $(,)?) => {
                [$((stringify!($field), std::mem::offset_of!(LightUniform, $field))),*]
            };
        }
        let rust = offsets![frame, words, ground, field_a, field_b, thread, thread_b];
        assert_eq!(shader, rust);
    }
}
