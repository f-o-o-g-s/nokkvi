//! Typed setting values shared across the dispatcher, the settings UI items,
//! and the config writer.
//!
//! `SettingValue` is the iced-free runtime representation of a single setting's
//! value. The settings UI parses it into widget chrome (sliders, toggles,
//! enum cycles); the dispatcher pattern-matches on the variant to invoke the
//! right typed `SettingsManager::set_*` method; the TOML writer dispatches on
//! the variant to emit the appropriate scalar.

/// Determine the number of meaningful decimal places in a step value.
/// e.g. 0.1 → 1, 0.01 → 2, 0.005 → 3
fn decimal_places(step: f64) -> usize {
    let s = format!("{step}");
    s.find('.')
        .map_or(0, |dot| s[dot + 1..].trim_end_matches('0').len().max(1))
}

/// The decimals a float row shows. The step sets them, in percent points on a
/// percent row: 5% steps read "40%", half-point steps "1.5%" (a bare `{:.0}`
/// drew 0.5% as "0%"). Rounded first, so an f32 step widened to f64
/// (0.05 → 0.0500000007) stays whole.
fn shown_decimals(step: f64, unit: &str) -> usize {
    if unit == "%" {
        decimal_places((step * 100.0 * 1e6).round() / 1e6)
    } else {
        decimal_places(step)
    }
}

/// The most characters a number box takes: more than any row's range needs.
const TYPED_NUMBER_MAX: usize = 8;

/// A typed setting value with metadata for rendering and editing.
#[derive(Debug, Clone)]
pub enum SettingValue {
    /// Floating-point with range and step.
    Float {
        val: f64,
        min: f64,
        max: f64,
        step: f64,
        unit: &'static str,
    },
    /// Integer with range and step.
    Int {
        val: i64,
        min: i64,
        max: i64,
        step: i64,
        unit: &'static str,
    },
    /// Boolean toggle.
    Bool(bool),
    /// Enum-like string with a fixed set of options.
    Enum {
        val: String,
        options: Vec<&'static str>,
    },
    /// Hex color string (e.g. "#458588").
    HexColor(String),
    /// Array of hex color strings (gradient).
    ColorArray(Vec<String>),
    /// Read-only text (for display only, e.g. server URL).
    Text(String),
    /// Hotkey binding display (key combo string).
    Hotkey(String),
    /// Multi-select toggle badges — each badge independently toggleable.
    /// Vec of (display_label, setting_key, enabled).
    ToggleSet(Vec<(String, String, bool)>),
}

impl SettingValue {
    /// Human-readable display of the current value.
    pub fn display(&self) -> String {
        match self {
            SettingValue::Float {
                val, unit, step, ..
            } => {
                let shown = if *unit == "%" { val * 100.0 } else { *val };
                format!("{shown:.prec$}{unit}", prec = shown_decimals(*step, unit))
            }
            SettingValue::Int { val, unit, .. } => {
                format!("{}{}", val, if unit.is_empty() { "" } else { unit })
            }
            SettingValue::Bool(v) => {
                if *v {
                    "On".to_string()
                } else {
                    "Off".to_string()
                }
            }
            SettingValue::Enum { val, .. } => val.clone(),
            SettingValue::HexColor(hex) => hex.clone(),
            SettingValue::ColorArray(colors) => format!("{} colors", colors.len()),
            SettingValue::Text(t) => t.clone(),
            SettingValue::Hotkey(combo) => combo.clone(),
            SettingValue::ToggleSet(items) => {
                let enabled: Vec<_> = items
                    .iter()
                    .filter(|(_, _, on)| *on)
                    .map(|(label, _, _)| label.as_str())
                    .collect();
                if enabled.is_empty() {
                    "None".to_string()
                } else {
                    enabled.join(", ")
                }
            }
        }
    }

    /// Increment the value (Right arrow in edit mode).
    pub fn increment(&self) -> Option<SettingValue> {
        match self {
            SettingValue::Float {
                val,
                min,
                max,
                step,
                unit,
            } => {
                let new_val = (val + step).min(*max);
                Some(SettingValue::Float {
                    val: new_val,
                    min: *min,
                    max: *max,
                    step: *step,
                    unit,
                })
            }
            SettingValue::Int {
                val,
                min,
                max,
                step,
                unit,
            } => {
                let new_val = (val + step).min(*max);
                Some(SettingValue::Int {
                    val: new_val,
                    min: *min,
                    max: *max,
                    step: *step,
                    unit,
                })
            }
            SettingValue::Bool(v) => Some(SettingValue::Bool(!v)),
            SettingValue::Enum { val, options } => {
                if options.is_empty() {
                    return None;
                }
                let current_idx = options.iter().position(|o| o == val).unwrap_or(0);
                let next_idx = (current_idx + 1) % options.len();
                Some(SettingValue::Enum {
                    val: options[next_idx].to_string(),
                    options: options.clone(),
                })
            }
            _ => None,
        }
    }

    /// Decrement the value (Left arrow in edit mode).
    pub fn decrement(&self) -> Option<SettingValue> {
        match self {
            SettingValue::Float {
                val,
                min,
                max,
                step,
                unit,
            } => {
                let new_val = (val - step).max(*min);
                Some(SettingValue::Float {
                    val: new_val,
                    min: *min,
                    max: *max,
                    step: *step,
                    unit,
                })
            }
            SettingValue::Int {
                val,
                min,
                max,
                step,
                unit,
            } => {
                let new_val = (val - step).max(*min);
                Some(SettingValue::Int {
                    val: new_val,
                    min: *min,
                    max: *max,
                    step: *step,
                    unit,
                })
            }
            SettingValue::Bool(v) => Some(SettingValue::Bool(!v)),
            SettingValue::Enum { val, options } => {
                if options.is_empty() {
                    return None;
                }
                let current_idx = options.iter().position(|o| o == val).unwrap_or(0);
                let prev_idx = if current_idx == 0 {
                    options.len() - 1
                } else {
                    current_idx - 1
                };
                Some(SettingValue::Enum {
                    val: options[prev_idx].to_string(),
                    options: options.clone(),
                })
            }
            _ => None,
        }
    }

    /// Whether this value type supports inline increment/decrement editing.
    pub fn is_editable(&self) -> bool {
        matches!(
            self,
            SettingValue::Float { .. }
                | SettingValue::Int { .. }
                | SettingValue::Bool(_)
                | SettingValue::Enum { .. }
        )
    }

    /// Whether this value type is a numeric step value (Int/Float) that benefits
    /// from showing chevron arrow hints.
    pub fn is_incrementable(&self) -> bool {
        matches!(self, SettingValue::Float { .. } | SettingValue::Int { .. })
    }

    /// Parse a new value from a string representation.
    pub fn parse_from_str(&self, s: &str) -> Option<SettingValue> {
        match self {
            SettingValue::Bool(_) => match s {
                "true" | "On" => Some(SettingValue::Bool(true)),
                "false" | "Off" => Some(SettingValue::Bool(false)),
                _ => None,
            },
            SettingValue::Enum { options, .. } => {
                if options.contains(&s) {
                    Some(SettingValue::Enum {
                        val: s.to_string(),
                        options: options.clone(),
                    })
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// `typed` with `c` at its end, as a number box takes it: digits, one
    /// decimal point (a comma is one too) on a row that shows decimals, and a
    /// minus in front where the range goes below zero. `None` for a character
    /// that is no part of this row's number.
    pub fn typed_with(&self, typed: &str, c: char) -> Option<String> {
        let (below_zero, decimals) = match self {
            SettingValue::Float {
                min, step, unit, ..
            } => (*min < 0.0, shown_decimals(*step, unit) > 0),
            SettingValue::Int { min, .. } => (*min < 0, false),
            _ => return None,
        };
        let c = if c == ',' { '.' } else { c };
        let fits = match c {
            '0'..='9' => true,
            '.' => decimals && !typed.contains('.'),
            '-' => below_zero && typed.is_empty(),
            _ => false,
        };
        (fits && typed.len() < TYPED_NUMBER_MAX).then(|| format!("{typed}{c}"))
    }

    /// The value `typed` stands for on this row, in the unit the row shows
    /// (125 on a percent row is 1.25): held to `[min, max]` and to the decimals
    /// shown, never to the step, which only the arrows and the slider take.
    /// `None` when it is no number (nothing typed, a lone minus).
    pub fn from_typed(&self, typed: &str) -> Option<SettingValue> {
        let number: f64 = typed.parse().ok().filter(|n: &f64| n.is_finite())?;
        match self {
            SettingValue::Float {
                min,
                max,
                step,
                unit,
                ..
            } => {
                let ten = 10_f64.powi(shown_decimals(*step, unit) as i32);
                let shown = (number * ten).round() / ten;
                let val = if *unit == "%" { shown / 100.0 } else { shown };
                Some(SettingValue::Float {
                    val: val.clamp(*min, *max),
                    min: *min,
                    max: *max,
                    step: *step,
                    unit,
                })
            }
            SettingValue::Int {
                min,
                max,
                step,
                unit,
                ..
            } => Some(SettingValue::Int {
                val: (number.round() as i64).clamp(*min, *max),
                min: *min,
                max: *max,
                step: *step,
                unit,
            }),
            _ => None,
        }
    }

    /// Map a fraction in [0.0, 1.0] to a `Float`/`Int` value within `[min, max]`,
    /// snapped to `step`. Used by the draggable settings slider.
    pub fn set_fraction(&self, fraction: f32) -> Option<SettingValue> {
        let frac = fraction.clamp(0.0, 1.0) as f64;
        match self {
            SettingValue::Float {
                min,
                max,
                step,
                unit,
                ..
            } => {
                let raw = min + frac * (max - min);
                let snapped = ((raw - min) / step).round() * step + min;
                let val = snapped.clamp(*min, *max);
                Some(SettingValue::Float {
                    val,
                    min: *min,
                    max: *max,
                    step: *step,
                    unit,
                })
            }
            SettingValue::Int {
                min,
                max,
                step,
                unit,
                ..
            } => {
                let span = (*max - *min) as f64;
                let raw = *min as f64 + frac * span;
                let step_f = *step as f64;
                let snapped = ((raw - *min as f64) / step_f).round() as i64 * *step + *min;
                let val = snapped.clamp(*min, *max);
                Some(SettingValue::Int {
                    val,
                    min: *min,
                    max: *max,
                    step: *step,
                    unit,
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn percent(val: f64, step: f64) -> String {
        SettingValue::Float {
            val,
            min: 0.0,
            max: 1.0,
            step,
            unit: "%",
        }
        .display()
    }

    /// A percent row shows as many decimals as its step needs: whole-point
    /// steps stay whole, half-point steps show the half.
    #[test]
    fn percent_rows_show_the_decimals_their_step_needs() {
        assert_eq!(percent(0.40, 0.05), "40%");
        assert_eq!(percent(0.03, 0.01), "3%");
        assert_eq!(percent(0.005, 0.005), "0.5%");
        assert_eq!(percent(0.02, 0.005), "2.0%");
        // An f32 step widened to f64 (Interface Scale's) stays whole.
        assert_eq!(percent(1.0, f64::from(0.05_f32)), "100%");
    }

    fn float(val: f64, min: f64, max: f64, step: f64, unit: &'static str) -> SettingValue {
        SettingValue::Float {
            val,
            min,
            max,
            step,
            unit,
        }
    }

    fn int(val: i64, min: i64, max: i64, step: i64) -> SettingValue {
        SettingValue::Int {
            val,
            min,
            max,
            step,
            unit: "",
        }
    }

    /// What `row` makes of the keys of `text`, one after the other.
    fn type_in(row: &SettingValue, text: &str) -> String {
        text.chars().fold(String::new(), |typed, c| {
            row.typed_with(&typed, c).unwrap_or(typed)
        })
    }

    #[test]
    fn a_number_box_takes_what_its_row_can_hold() {
        let scale = float(1.0, 0.5, 2.0, f64::from(0.05_f32), "%");
        assert_eq!(type_in(&scale, "1a2.5-%"), "125", "whole percent only");
        let gain = float(0.0, -15.0, 15.0, 0.1, "");
        assert_eq!(type_in(&gain, "-3,2.5"), "-3.25", "one point, one minus");
        assert_eq!(type_in(&int(5, 0, 10, 1), "-1.5"), "15");
        assert_eq!(type_in(&int(5, 0, 10, 1), "1234567890"), "12345678");
        assert_eq!(SettingValue::Bool(true).typed_with("", '1'), None);
    }

    #[test]
    fn a_typed_number_is_held_to_the_range_and_the_decimals_not_the_step() {
        let shown = |row: &SettingValue, typed: &str| row.from_typed(typed).map(|v| v.display());
        let scale = float(1.0, 0.5, 2.0, f64::from(0.05_f32), "%");
        assert_eq!(shown(&scale, "125").as_deref(), Some("125%"));
        assert_eq!(shown(&scale, "127").as_deref(), Some("127%"));
        assert_eq!(shown(&scale, "999").as_deref(), Some("200%"));
        assert_eq!(shown(&scale, "1").as_deref(), Some("50%"));
        let gain = float(0.0, -15.0, 15.0, 0.1, "");
        assert_eq!(shown(&gain, "-3.25").as_deref(), Some("-3.3"));
        assert_eq!(shown(&gain, ".5").as_deref(), Some("0.5"));
        assert_eq!(
            shown(&int(1000, 20, 5000, 50), "333").as_deref(),
            Some("333")
        );
        assert_eq!(shown(&int(1000, 20, 5000, 50), "7").as_deref(), Some("20"));
        for nothing in ["", "-", "."] {
            assert_eq!(shown(&gain, nothing), None, "{nothing:?}");
        }
    }
}
