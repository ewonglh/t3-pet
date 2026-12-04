//! t3-pet, rewritten on Rune.
//!
//! Phase 0 smoke app: one frosted-glass card in a transparent, non-activating overlay. The card is
//! a hit region, so the overlay takes the pointer exactly where the card is and passes clicks
//! everywhere else through to whatever is behind it.
//!
//! Headless tooling works from the same binary, so a change can be checked without a desktop:
//!
//! ```sh
//! cargo run -p t3pet-app -- --snap target/smoke.png --tree target/smoke.json
//! ```
//!
//! Headless runs draw windows rather than overlays, so the capture shows the card inside the
//! app's own window. A windowed run shows the same card in a Windows 11 overlay.

#![forbid(unsafe_code)]

use rune::{
    App, AppSpec, Color, Cx, El, KeyPolicy, OverlayInput, OverlayOptions, OverlayPlacement,
    OverlaySpec, TextStyle, col, el, text, tok,
};

use t3pet_core::PetState;

/// The overlay's size in points.
const OVERLAY_SIZE: (f32, f32) = (280.0, 104.0);

/// Where the overlay sits, in points from the primary display's top-left.
const OVERLAY_AT: (f32, f32) = (120.0, 120.0);

/// The label on the card, shown while the smoke app has nothing else to say.
const LABEL: &str = "Pip ready";

/// What the smoke app remembers between frames.
struct Smoke {
    state: PetState,
    presses: u32,
}

fn init() -> Smoke {
    Smoke {
        state: PetState::Idle,
        presses: 0,
    }
}

/// The card: a glass material, and a hit region so the overlay's regional input reaches it.
fn card(s: &Smoke) -> El {
    let count = match s.presses {
        0 => String::new(),
        1 => "1 press".to_owned(),
        n => format!("{n} presses"),
    };
    let subtitle = if count.is_empty() {
        s.state.label().to_owned()
    } else {
        format!("{} · {count}", s.state.label())
    };
    t3pet_ui::tokens::glass_surface(
        col().key("pip-card").px(18.0).py(14.0).gap(3.0),
        &t3pet_ui::tokens::ThemeTokens::dark(),
        18.0,
        false,
    )
    .hit()
    .on_press(|s: &mut Smoke| s.presses += 1)
    .child(
        text(LABEL)
            .font(TextStyle::new(14.0, 600.0))
            .color(Color::WHITE),
    )
    .child(
        text(subtitle)
            .font(TextStyle::new(12.0, 450.0))
            .color(Color::WHITE.alpha(0.7)),
    )
}

/// The overlay's view. Its root draws no fill, so everything the card leaves clear stays
/// transparent, and only the card takes the pointer.
fn overlay_view(s: &Smoke, _: &mut Cx<Smoke>) -> El {
    el().key("overlay-root")
        .w_full()
        .h_full()
        .child(card(s).w_full().h_full())
}

/// The app's own window, which headless `--snap` and `--tree` capture. A windowed run shows it as
/// well, so a person can see something without T3 running.
fn window_view(s: &Smoke, _: &mut Cx<Smoke>) -> El {
    el().key("root")
        .w_full()
        .h_full()
        .center()
        .fill(tok::theme(true).bg)
        .child(card(s).size(OVERLAY_SIZE.0 - 40.0, OVERLAY_SIZE.1 - 40.0))
}

fn spec() -> AppSpec<Smoke> {
    AppSpec::new("t3-pet", OVERLAY_SIZE, init, window_view)
}

fn main() {
    let mut app = App::new(spec());
    // Headless tooling draws windows, not overlays, and an overlay needs a native window to sit
    // above, so it is only registered for a windowed run.
    if !rune::is_headless() {
        let hit = app.overlay(
            OverlaySpec::new("pip-overlay", OVERLAY_SIZE, overlay_view).options(OverlayOptions {
                placement: Some(OverlayPlacement::Rect {
                    x: OVERLAY_AT.0,
                    y: OVERLAY_AT.1,
                    width: OVERLAY_SIZE.0,
                    height: OVERLAY_SIZE.1,
                }),
                input: OverlayInput::Regions,
                keys: KeyPolicy::None,
                ..Default::default()
            }),
            init(),
        );
        hit.show();
    }
    app.run();
}
