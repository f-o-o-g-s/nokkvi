//! Shared scaling utilities for dynamic UI sizing
//!
//! These helpers calculate appropriate sizes from row heights. Used by slot
//! list views to maintain consistent proportions across pages.

/// Calculate font size based on row height
///
/// iced lays text out in logical pixels, so the result is a logical size and
/// the display's scale factor has no part in it.
///
/// # Arguments
/// * `base_size` - Base font size at reference height
/// * `row_height` - Current row height based on window size
///
/// # Returns
/// Scaled font size clamped to min/max bounds
pub fn calculate_font_size(base_size: f32, row_height: f32) -> f32 {
    let reference_height = 60.0;
    let height_scale_factor = row_height / reference_height;
    let final_size = base_size * height_scale_factor;
    let (min_size, max_size) = (8.0, 24.0);

    final_size.clamp(min_size, max_size).round()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_font_size_at_reference_height() {
        let size = calculate_font_size(16.0, 60.0);
        assert_eq!(size, 16.0);
    }

    #[test]
    fn test_font_size_clamped_at_max() {
        let size = calculate_font_size(30.0, 60.0);
        assert_eq!(size, 24.0); // Capped at max
    }

    /// iced lays text out in logical pixels, so the 8..24 clamp bounds the
    /// size every caller draws at, whatever the display's scale factor.
    #[test]
    fn the_clamp_bounds_the_logical_size() {
        assert_eq!(calculate_font_size(14.0, 60.0), 14.0);
        assert_eq!(calculate_font_size(10.0, 30.0), 8.0); // floored at min
        assert_eq!(calculate_font_size(16.0, 120.0), 24.0); // capped at max
    }
}
