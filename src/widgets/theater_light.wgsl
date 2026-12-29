// Theater Mode's moving light: the background behind the cover and the words
// while a song's lyrics show beside the cover (ui-theater.md "The split").
// Slow fields of the playing cover's colours, crossed by the thin threads of
// light Harbour's sea floor has (`caustic_at` in `harbour_light.wgsl`): two
// drifting noises, bright along the line where they meet. They dim behind the
// words, and so does the ground on a dark theme. Every term is a
// function of the pixel and the clock, so a resize is clean on the next frame.

struct Light {
    // panel width px, panel height px, clock s, 1 = decode to sRGB-linear
    frame: vec4<f32>,
    // the words' column (its left and right edge, 0..1 across), the whole
    // layer's opacity, 1 = on a light theme
    words: vec4<f32>,
    // the ground, its two drifting fields, the threads' two colours
    ground: vec4<f32>,
    field_a: vec4<f32>,
    field_b: vec4<f32>,
    thread: vec4<f32>,
    thread_b: vec4<f32>,
};

@group(0) @binding(0) var<uniform> light: Light;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VOut {
    // One triangle covering the viewport: uv (0,0) top-left .. (2,2).
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: VOut;
    o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    o.uv = uv;
    return o;
}

// The helpers down to `vnoise` are `harbour_light.wgsl`'s.

fn ss(a: f32, b: f32, x: f32) -> f32 {
    let t = clamp((x - a) / (b - a), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

fn hash2(c: vec2<f32>) -> f32 {
    let x = bitcast<u32>(i32(c.x));
    let y = bitcast<u32>(i32(c.y));
    return f32(pcg(x ^ pcg(y + 0x9e3779b9u))) * (1.0 / 4294967295.0);
}

// Value noise with its slope: x the value, yz its change along p.
fn vnoised(p: vec2<f32>) -> vec3<f32> {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let a = hash2(i);
    let b = hash2(i + vec2<f32>(1.0, 0.0));
    let c = hash2(i + vec2<f32>(0.0, 1.0));
    let d = hash2(i + vec2<f32>(1.0, 1.0));
    let k = a - b - c + d;
    return vec3<f32>(
        a + (b - a) * u.x + (c - a) * u.y + k * u.x * u.y,
        du * (vec2<f32>(b - a, c - a) + k * u.yx),
    );
}

fn vnoise(p: vec2<f32>) -> f32 {
    return vnoised(p).x;
}

// How fast everything drifts.
const SPEED: f32 = 0.30;
// The net's cells per window height.
const SCALE: f32 = 1.8;
// Half the width of a thread's bright middle, and how far its soft light
// reaches, in window heights.
const CORE: f32 = 0.0034;
const HALO: f32 = 0.075;
// The soft light on a thread's sharp side, as a share of HALO.
const EDGE: f32 = 0.18;
// The slope under which a thread widens. Lower keeps the width more even.
const SWELL: f32 = 1.6;
// A thread dims where the two noises run almost level, since small rings are
// born and die there, but never goes out: a gap in one reads as a fault.
const BORN_LOW: f32 = 0.15;
const BORN_HIGH: f32 = 1.2;
const BORN_LEAST: f32 = 0.38;
// The faintest a thread gets on its way through the window.
const PATCH_LOW: f32 = 0.34;

// Harbour's caustic net: x a thread's bright middle, y its soft light. The
// difference of the two noises over its slope is a distance, so a thread
// keeps its width where they are flat, and does not spread into fog.
fn net(p: vec2<f32>, t: f32) -> vec2<f32> {
    let bend = vec2<f32>(
        vnoise(p * 0.8 + vec2<f32>(t * 0.06, 3.7)),
        vnoise(p * 0.8 + vec2<f32>(8.1, -t * 0.05)),
    ) - 0.5;
    let q = p + bend;
    let a = vnoised(q * 1.6 + vec2<f32>(t * 0.192, t * 0.150));
    let b = vnoised(q * 1.5 + vec2<f32>(-t * 0.165, -t * 0.135) + 16.0);
    let slope = length(a.yz * 1.6 - b.yz * 1.5);
    let side = (a.x - b.x) / (max(slope, SWELL) * SCALE);
    let dist = abs(side);
    // A fold of light, not a tube: one side is sharp, the other falls softly.
    let fall = select(HALO * EDGE, HALO, side > 0.0);
    let born = ss(BORN_LOW, BORN_HIGH, slope);
    return vec2<f32>(exp(-dist * dist / (CORE * CORE)), exp(-dist / fall))
        * vec2<f32>(mix(BORN_LEAST, 1.0, born), mix(BORN_LEAST * 0.5, 1.0, born));
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    let t = light.frame.z * SPEED;
    let p = vec2<f32>(in.uv.x * light.frame.x / light.frame.y, in.uv.y);
    let day = light.words.w > 0.5;

    // The fields: two slow noises, each bent by a slower one.
    let bend = vec2<f32>(
        vnoise(p * 1.3 + t * 0.03),
        vnoise(p * 1.3 + vec2<f32>(7.0, 2.0) - t * 0.026),
    ) - 0.5;
    let m1 = vnoise(p * 1.25 + bend * 1.5 + vec2<f32>(t * 0.022, 4.0));
    let m2 = vnoise(p * 1.05 - bend * 1.7 + vec2<f32>(11.0, t * 0.02));
    var col = mix(light.ground.rgb, light.field_a.rgb, ss(0.22, 0.75, m1));
    col = mix(col, light.field_b.rgb, ss(0.48, 0.86, m2) * 0.75);

    // The clearing: strongest over the words, open toward the window's edges.
    let clearing = ss(light.words.x - 0.05, light.words.x + 0.09, in.uv.x)
        * ss(light.words.y + 0.045, light.words.y - 0.03, in.uv.x)
        * ss(0.0, 0.20, in.uv.y)
        * ss(1.0, 0.80, in.uv.y);

    let n = net(p * SCALE, t);
    let patchy = mix(PATCH_LOW, 1.0, ss(0.35, 0.70, vnoise(p * 1.1 + vec2<f32>(t * 0.03, 31.0))));
    let hue = ss(0.36, 0.64, vnoise(p * 0.9 + vec2<f32>(19.0, t * 0.05)));
    let thread = mix(light.thread.rgb, light.thread_b.rgb, hue);
    let corners = ss(0.40, 0.85, length(in.uv - 0.5));
    if (day) {
        let a = (n.x * 0.75 + n.y * 0.50) * patchy * mix(1.0, 0.55, clearing);
        col *= 1.0 - corners * 0.08;
        col = mix(col, thread, clamp(a, 0.0, 1.0));
    } else {
        let a = (n.x * 0.58 + n.y * 0.38) * patchy * mix(1.0, 0.28, clearing);
        col *= mix(1.0, 0.70, clearing) * (1.0 - corners * 0.35);
        col += (thread - col * 0.6) * a;
    }
    // Break up the bands of an 8-bit gradient this slow.
    col += (hash2(in.pos.xy) - 0.5) / 255.0;
    col = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
    if (light.frame.w > 0.5) {
        col = select(
            pow((col + 0.055) / 1.055, vec3<f32>(2.4)),
            col / 12.92,
            col <= vec3<f32>(0.04045),
        );
    }
    let alpha = light.words.z;
    return vec4<f32>(col * alpha, alpha);
}
