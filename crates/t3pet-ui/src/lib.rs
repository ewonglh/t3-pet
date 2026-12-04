//! The overlay's look, built with Rune: the frosted-glass card stack and, later, the pet sprite.
//!
//! Colours, radii and spacing come from `design/tokens.css`, which stays the source of truth; the
//! constants here mirror it until the token file is read at build time.

#![forbid(unsafe_code)]

use rune::{Color, El, SystemMaterial, TextStyle, el, text};

/// The corner radius of a completed-thread card, in points (`--radius-card` in the design tokens).
pub const CARD_RADIUS: f32 = 18.0;

/// The card's horizontal and vertical padding, in points.
pub const CARD_PADDING: (f32, f32) = (18.0, 14.0);

/// A frosted-glass card holding one line of text: the shape the completed-thread stack uses.
///
/// The material is Windows 11's Acrylic through `windows-system-material`, so the card frosts
/// whatever is behind the overlay rather than faking it with a translucent fill.
pub fn card(key: impl Into<String>, label: impl Into<String>) -> El {
    el().key(key)
        .px(CARD_PADDING.0)
        .py(CARD_PADDING.1)
        .radius(CARD_RADIUS)
        .system_material(SystemMaterial::Glass)
        .child(
            text(label)
                .font(TextStyle::new(14.0, 600.0))
                .color(Color::WHITE),
        )
}

/// Rune's neutral component tokens, which `rune_kit` components read. The pet has no theme of its
/// own yet; the OpenCode theme that T3 uses comes with the settings work.
pub fn neutral_kit(dark: bool) -> rune_kit::Kit {
    rune_kit::Kit::neutral(dark)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_builds_without_a_runtime() {
        let card = card("thread-1", "Pip ready");
        // The key is what headless `--tree` and `--crop` address, so it must survive building.
        assert_eq!(card.key_ref(), Some("thread-1"));
    }
}
