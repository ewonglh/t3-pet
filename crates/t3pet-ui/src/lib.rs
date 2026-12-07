//! The overlay's look, built with Rune: the pet sprite, the frosted pill, the card stack, the
//! right-click menu and the settings window.
//!
//! Colours, radii and spacing come from `design/tokens.css`, which stays the source of truth; the
//! constants and palettes here quote it. [`overlay::view`] is the whole frame's view; the app
//! feeds it a [`overlay::OverlayViewState`] and receives [`overlay::OverlayEvent`]s back.
//! [`settings::view`] is the settings window, with [`settings::SettingsEvent`]s sent the other way.

#![forbid(unsafe_code)]

pub mod icons;
pub mod overlay;
pub mod settings;
pub mod sprite;
pub mod tokens;
