//! The colors, font and marks the overlay draws with.

use bevy::{color::Color, ecs::resource::Resource, text::FontSource};

pub const CAPTION_FONT_SIZE: f32 = 18.0;

/// Plain ASCII: the bundled font draws the dingbat check marks as empty boxes.
pub const PASS_MARK: &str = "PASS";
pub const FAIL_MARK: &str = "FAIL";
pub const SKIPPED_MARK: &str = "-";

#[derive(Resource, Debug, Clone)]
pub struct OverlayTheme {
    pub cursor: Color,
    pub cursor_held: Color,
    pub held_ring: Color,
    pub finger: Color,
    pub touch_down_mark: Color,
    pub touch_up_mark: Color,
    pub press_ring: Color,
    pub trail: Color,
    pub caption_background: Color,
    pub step_text: Color,
    pub caption_text: Color,
    pub pass_text: Color,
    pub fail_text: Color,
    pub checkpoint_flash: Color,
    pub checkpoint_text: Color,
    pub pick_hovered: Color,
    pub pick_selected: Color,
    pub pick_tag_background: Color,
    pub pick_tag_text: Color,
    pub font_size: f32,
    /// The bundled font only has ASCII; to use `\u{2714}` and `\u{2718}`, set a font
    /// that has them along with the marks.
    pub font: FontSource,
    pub pass_mark: String,
    pub fail_mark: String,
    pub skipped_mark: String,
}

impl Default for OverlayTheme {
    fn default() -> Self {
        Self {
            cursor: Color::WHITE,
            cursor_held: Color::srgb(1.0, 0.75, 0.2),
            held_ring: Color::srgba(1.0, 0.75, 0.2, 0.9),
            finger: Color::srgba(0.2, 0.8, 0.9, 0.55),
            touch_down_mark: Color::srgba(0.3, 0.9, 0.4, 0.95),
            touch_up_mark: Color::srgba(0.7, 0.4, 1.0, 0.95),
            press_ring: Color::srgba(1.0, 0.4, 0.2, 0.9),
            trail: Color::srgba(1.0, 1.0, 1.0, 0.5),
            caption_background: Color::srgba(0.05, 0.05, 0.08, 0.85),
            step_text: Color::WHITE,
            caption_text: Color::srgb(0.7, 0.85, 1.0),
            pass_text: Color::srgb(0.4, 0.9, 0.5),
            fail_text: Color::srgb(1.0, 0.4, 0.4),
            checkpoint_flash: Color::srgba(1.0, 0.85, 0.3, 0.35),
            checkpoint_text: Color::srgb(1.0, 0.85, 0.3),
            pick_hovered: Color::srgb(0.2, 0.65, 1.0),
            pick_selected: Color::srgb(1.0, 0.3, 0.75),
            pick_tag_background: Color::srgba(0.05, 0.12, 0.25, 0.92),
            pick_tag_text: Color::WHITE,
            font_size: CAPTION_FONT_SIZE,
            font: FontSource::default(),
            pass_mark: PASS_MARK.into(),
            fail_mark: FAIL_MARK.into(),
            skipped_mark: SKIPPED_MARK.into(),
        }
    }
}
