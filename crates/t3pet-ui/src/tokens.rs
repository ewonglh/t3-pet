//! The design tokens from `design/tokens.css`: the one place for the overlay's colours, radii and
//! geometry. Every value below quotes the token file, so a change there is a change here.

use rune::{Color, El, MaterialParams, Shadow, SystemMaterial};
use t3pet_core::settings::ResolvedTheme;

// ---- geometry (tokens.css: Pet geometry and Stack depth) --------------------------------

pub const CARD_WIDTH: f32 = 384.0;
pub const CARD_HEIGHT: f32 = 64.0;
pub const PILL_HEIGHT: f32 = 38.0;
pub const PILL_BUTTON: f32 = 30.0;
pub const ROUND_BTN: f32 = 24.0;
pub const RADIUS_CARD: f32 = 12.0;
/// A capsule. Rune clamps a radius to half the box, so the CSS `999px` never needs more.
pub const RADIUS_PILL: f32 = 999.0;
/// The follow-up bar: one line, as wide as a card (`--reply-bar-height`).
pub const REPLY_BAR_HEIGHT: f32 = 36.0;
pub const STACK_STEP_Y: f32 = 7.0;
pub const STACK_STEP_SCALE: f32 = 0.02;
pub const STACK_STEP_FADE: f32 = 0.22;

/// The pill's width: 4px padding, three 30px buttons, two 5px separators and four 2px gaps.
pub const PILL_WIDTH: f32 = 116.0;
/// Between the pill and the deck (`--space-1` in shell.css).
pub const DECK_GAP: f32 = 4.0;
/// The deck's box: the front card and three peeking behind it.
pub const DECK_HEIGHT: f32 = CARD_HEIGHT + 3.0 * STACK_STEP_Y;
/// The menu's width and item height (`design/pet.css`).
pub const MENU_WIDTH: f32 = 224.0;
pub const MENU_ITEM_HEIGHT: f32 = 30.0;
pub const MENU_PAD: f32 = 4.0;
/// A separator: 1px plus its 4px vertical margins.
pub const MENU_SEP_HEIGHT: f32 = 9.0;

/// The settings window's size and sidebar (`design/settings.html`).
pub const SETTINGS_WIDTH: f32 = 860.0;
pub const SETTINGS_HEIGHT: f32 = 640.0;
/// T3's own settings sidebar is 240px wide with 32px rows and 8px padding.
pub const SETTINGS_SIDEBAR: f32 = 240.0;
pub const SETTINGS_NAV: f32 = 32.0;

// ---- colours ------------------------------------------------------------------------------

/// One appearance's palette. Field names are the CSS custom properties, camel-cased.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeTokens {
    pub dark: bool,
    pub background: Color,
    pub foreground: Color,
    pub popover: Color,
    pub muted_foreground: Color,
    pub border: Color,
    pub primary: Color,
    /// `primary` about 10% darker: a blue button under the pointer (#233).
    pub primary_hover: Color,
    /// Text and thin rings on glass (`--accent-glass`), kept legible over any wallpaper.
    pub accent_glass: Color,
    pub success: Color,
    pub success_foreground: Color,
    pub error: Color,
    pub error_foreground: Color,
    /// A filled red button's background (`--error-fill`, #209/#211): the bare `--error` with white
    /// text is 3.81:1 in light and 3.53:1 in dark, under 4.5:1. Mixed 80% with black it is 5.59:1
    /// and 5.21:1, and still plainly the danger red. The icon and text keep `--error-foreground`.
    pub error_fill: Color,
    pub waiting_foreground: Color,
    pub card_surface: Color,
    pub card_border: Color,
    pub card_hover_surface: Color,
    pub card_shadow: Color,
    /// The second, tighter shadow in the same `--card-shadow` token.
    pub card_shadow_soft: Color,
    /// The inset top highlight in `--card-highlight`.
    pub card_highlight: Color,
    pub pill_surface: Color,
    pub pill_hover: Color,
    pub pill_divider: Color,
    pub pill_shadow: Color,
    pub badge_bg: Color,
    pub badge_fg: Color,
    pub chip_active: Color,
    /// `--glass-saturation`: Windows 11 Acrylic's colour saturation multiplier.
    pub glass_saturation: f32,
    // The settings window's own roles, straight from tokens.css.
    pub sidebar: Color,
    pub sidebar_foreground: Color,
    pub sidebar_muted_foreground: Color,
    pub sidebar_row_hover: Color,
    pub sidebar_row_active: Color,
    pub sidebar_row_selected: Color,
    pub sidebar_border: Color,
    pub control_surface: Color,
    pub control_surface_hover: Color,
    pub switch_off: Color,
    pub border_strong: Color,
    pub input: Color,
    pub muted: Color,
}

fn hex(value: &str) -> Color {
    rune::color::hex(value).unwrap_or(Color::BLACK)
}

impl ThemeTokens {
    pub fn for_theme(theme: ResolvedTheme) -> Self {
        match theme {
            ResolvedTheme::Light => Self::light(),
            ResolvedTheme::Dark => Self::dark(),
        }
    }

    /// `:root, [data-theme="light"]` in tokens.css.
    pub fn light() -> Self {
        let foreground = hex("#27272a");
        Self {
            dark: false,
            background: hex("#fcfcfc"),
            foreground,
            popover: hex("#ffffff"),
            muted_foreground: hex("#52525b"),
            border: hex("#e4e4e7"),
            primary: hex("#1b4ed8"),
            primary_hover: hex("#1846c3"),
            accent_glass: hex("#1b4ed8"),
            success: hex("#10b981"),
            success_foreground: hex("#047857"),
            error: hex("#fb2c36"),
            error_foreground: hex("#c10007"),
            // color-mix(in srgb, var(--error) 80%, black)
            error_fill: hex("#c9232b"),
            waiting_foreground: hex("#b45309"),
            // color-mix(popover 88%, transparent)
            card_surface: hex("#ffffff").alpha(0.88),
            card_border: foreground.alpha(0.10),
            card_hover_surface: hex("#ffffff").alpha(0.96),
            card_shadow: hex("#18181b").alpha(0.38),
            card_shadow_soft: hex("#18181b").alpha(0.18),
            card_highlight: hex("#ffffff").alpha(0.60),
            pill_surface: hex("#ffffff").alpha(0.88),
            pill_hover: foreground.alpha(0.09),
            pill_divider: hex("#e4e4e7"),
            pill_shadow: hex("#18181b").alpha(0.40),
            badge_bg: hex("#047857"),
            badge_fg: hex("#ffffff"),
            chip_active: hex("#1b4ed8").alpha(0.14),
            glass_saturation: 1.14,
            sidebar: hex("#fafafa"),
            sidebar_foreground: foreground,
            sidebar_muted_foreground: hex("#71717b"),
            sidebar_row_hover: hex("#fcfcfc"),
            sidebar_row_active: hex("#ffffff"),
            sidebar_row_selected: hex("#ffffff"),
            sidebar_border: hex("#e4e4e7"),
            control_surface: foreground.alpha(0.05),
            control_surface_hover: foreground.alpha(0.09),
            switch_off: hex("#8b8b93"),
            border_strong: hex("#8b8b93"),
            input: hex("#d4d4d8"),
            muted: hex("#fafafa"),
        }
    }

    /// `[data-theme="dark"]` in tokens.css.
    pub fn dark() -> Self {
        let foreground = hex("#f5f5f5");
        Self {
            dark: true,
            background: hex("#0a0a0a"),
            foreground,
            popover: hex("#111111"),
            muted_foreground: hex("#a3a3a3"),
            border: hex("#191919"),
            primary: hex("#346bf1"),
            primary_hover: hex("#2f60d9"),
            accent_glass: hex("#6a9bff"),
            success: hex("#10b981"),
            success_foreground: hex("#34d399"),
            error: hex("#fb414a"),
            error_foreground: hex("#ff6467"),
            // color-mix(in srgb, var(--error) 80%, black)
            error_fill: hex("#c9343b"),
            waiting_foreground: hex("#fbbf24"),
            card_surface: hex("#111111").alpha(0.88),
            card_border: hex("#ffffff").alpha(0.10),
            card_hover_surface: hex("#181818").alpha(0.94),
            card_shadow: hex("#000000").alpha(0.80),
            card_shadow_soft: hex("#000000").alpha(0.50),
            card_highlight: hex("#ffffff").alpha(0.07),
            pill_surface: hex("#111111").alpha(0.88),
            pill_hover: hex("#ffffff").alpha(0.11),
            pill_divider: hex("#191919"),
            pill_shadow: hex("#000000").alpha(0.70),
            badge_bg: hex("#34d399"),
            badge_fg: hex("#022c22"),
            chip_active: hex("#346bf1").alpha(0.14),
            glass_saturation: 1.08,
            sidebar: hex("#000000"),
            sidebar_foreground: hex("#f1f3f7"),
            sidebar_muted_foreground: hex("#a3a3a3"),
            sidebar_row_hover: hex("#131313"),
            sidebar_row_active: hex("#1a1b1b"),
            sidebar_row_selected: hex("#111111"),
            sidebar_border: hex("#141414"),
            control_surface: hex("#ffffff").alpha(0.06),
            control_surface_hover: hex("#ffffff").alpha(0.11),
            switch_off: hex("#6f6f6f"),
            border_strong: hex("#6f6f6f"),
            input: hex("#1e1e1e"),
            muted: hex("#111111"),
        }
    }

    /// The card's primary text: `--card-foreground`, which equals `--foreground` in both themes.
    pub fn card_foreground(&self) -> Color {
        self.foreground
    }

    /// A control surface under the pointer (`--control-surface-hover`), used by menu rows.
    pub fn control_hover(&self) -> Color {
        self.control_surface_hover
    }
}

/// A frosted-glass surface: rounded rect, translucent fill, 1px edge, the card's two shadows and
/// its inset highlight, over Windows 11's Acrylic (`SystemMaterial::Glass`).
///
/// The fill stays translucent so Windows draws the live blur under it; an opaque fill would make
/// Rune drop the material (see `El::system_material`). Where the system refuses the effect, Rune
/// paints this fill as a flat tint, which still reads.
pub fn glass_surface(el: El, t: &ThemeTokens, radius: f32, hover: bool) -> El {
    let surface = if hover {
        t.card_hover_surface
    } else {
        t.card_surface
    };
    let shadowed = el
        .fill(surface)
        .border(1.0, t.card_border)
        .box_shadow(Shadow {
            y: 10.0,
            blur: 28.0,
            spread: -12.0,
            color: t.card_shadow,
            inset: false,
            ..Shadow::default()
        })
        .box_shadow(Shadow {
            y: 2.0,
            blur: 6.0,
            spread: -2.0,
            color: t.card_shadow_soft,
            inset: false,
            ..Shadow::default()
        })
        .box_shadow(Shadow {
            y: 1.0,
            color: t.card_highlight,
            inset: true,
            ..Shadow::default()
        });
    shadowed.radius(radius).system_material_with(
        SystemMaterial::Glass,
        MaterialParams::new().saturation(t.glass_saturation),
    )
}

/// The pill's frosted surface: the same glass with `--pill-shadow` instead of the card's.
pub fn pill_surface(el: El, t: &ThemeTokens) -> El {
    el.fill(t.pill_surface)
        .border(1.0, t.card_border)
        .box_shadow(Shadow {
            y: 10.0,
            blur: 24.0,
            spread: -12.0,
            color: t.pill_shadow,
            inset: false,
            ..Shadow::default()
        })
        .radius(RADIUS_PILL)
        .system_material_with(
            SystemMaterial::Glass,
            MaterialParams::new().saturation(t.glass_saturation),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_themes_keep_their_contrast_tokens() {
        for tokens in [ThemeTokens::light(), ThemeTokens::dark()] {
            // Text on the card surface must differ clearly; `--card-foreground` is the pair.
            assert!(
                (tokens.foreground.luminance() - tokens.card_surface.luminance()).abs() > 0.3,
                "contrast: fg {:?} on card {:?}, dark {}",
                tokens.foreground,
                tokens.card_surface,
                tokens.dark
            );
            assert_ne!(tokens.foreground, tokens.muted_foreground);
            assert_ne!(tokens.success_foreground, tokens.error_foreground);
            assert_ne!(tokens.waiting_foreground, tokens.foreground);
            // Glass must stay translucent or Rune drops the material on Windows.
            assert!(tokens.card_surface.a < 1.0);
            assert!(tokens.pill_surface.a < 1.0);
        }
        assert!(ThemeTokens::light().glass_saturation > 1.0);
        assert!(ThemeTokens::dark().glass_saturation > 1.0);
    }

    #[test]
    fn geometry_matches_tokens_css() {
        assert_eq!(CARD_WIDTH, 384.0);
        assert_eq!(CARD_HEIGHT, 64.0);
        assert_eq!(PILL_HEIGHT, 38.0);
        assert_eq!(RADIUS_CARD, 12.0);
        assert_eq!(DECK_HEIGHT, 85.0);
        assert_eq!(PILL_WIDTH, 116.0);
    }
}
