//! Lucide icons, copied exactly from `design/icons.md` / `src/renderer/index.html` (ISC licence,
//! Lucide Contributors; parts derived from Feather, MIT, Cole Bemis). 24x24 paths, stroke 1.75,
//! round caps and joins, drawn in the element's colour (`.color()`), as `design/pet.css` does.

use rune::Icon;

/// Wrap Lucide's inner shapes in the group attributes `design/pet.css`'s `.icon` rule sets, since
/// Rune paints an icon's own SVG and has no stylesheet to inherit them from.
macro_rules! lucide {
    ($name:ident, $id:literal, $($shape:expr),+ $(,)?) => {
        pub static $name: Icon = Icon {
            name: $id,
            view: 24.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">"#,
                $($shape),+,
                "</g>",
            ),
        };
    };
}

/// The round card buttons draw their 12px icon at stroke 2.5 (`design/pet.css`).
macro_rules! lucide_bold {
    ($name:ident, $id:literal, $($shape:expr),+ $(,)?) => {
        pub static $name: Icon = Icon {
            name: $id,
            view: 24.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">"#,
                $($shape),+,
                "</g>",
            ),
        };
    };
}

lucide!(
    EXTERNAL_LINK,
    "external-link",
    r#"<path d="M15 3h6v6"/>"#,
    r#"<path d="M10 14 21 3"/>"#,
    r#"<path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>"#,
);
lucide!(
    BELL,
    "bell",
    r#"<path d="M10.268 21a2 2 0 0 0 3.464 0"/>"#,
    r#"<path d="M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326"/>"#,
);
lucide!(
    SETTINGS,
    "settings",
    r#"<path d="M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915"/>"#,
    r#"<circle cx="12" cy="12" r="3"/>"#,
);
lucide!(CHEVRON_UP, "chevron-up", r#"<path d="m18 15-6-6-6 6"/>"#,);
lucide!(CHEVRON_DOWN, "chevron-down", r#"<path d="m6 9 6 6 6-6"/>"#,);
lucide!(
    CHEVRON_RIGHT,
    "chevron-right",
    r#"<path d="m9 18 6-6-6-6"/>"#,
);
lucide!(
    CHECK_CIRCLE,
    "circle-check",
    r#"<circle cx="12" cy="12" r="10"/>"#,
    r#"<path d="m16 9-5.5 5.5L8 12"/>"#,
);
lucide!(
    X_CIRCLE,
    "circle-x",
    r#"<circle cx="12" cy="12" r="10"/>"#,
    r#"<path d="m15 9-6 6"/>"#,
    r#"<path d="m9 9 6 6"/>"#,
);
lucide!(
    ALERT_CIRCLE,
    "circle-alert",
    r#"<circle cx="12" cy="12" r="10"/>"#,
    r#"<line x1="12" x2="12" y1="8" y2="12"/>"#,
    r#"<line x1="12" x2="12.01" y1="16" y2="16"/>"#,
);
lucide_bold!(
    X,
    "x",
    r#"<path d="M18 6 6 18"/>"#,
    r#"<path d="m6 6 12 12"/>"#
);
lucide!(
    LOADER,
    "loader-circle",
    r#"<path d="M21 12a9 9 0 1 1-6.219-8.56"/>"#,
);
lucide!(
    CHECK_CHECK,
    "check-check",
    r#"<path d="M18 6 7 17l-5-5"/>"#,
    r#"<path d="m22 10-7.5 7.5L13 16"/>"#,
);
lucide!(
    HEART,
    "heart",
    r#"<path d="M2 9.5a5.5 5.5 0 0 1 9.591-3.676.56.56 0 0 0 .818 0A5.49 5.49 0 0 1 22 9.5c0 2.29-1.5 4-3 5.5l-5.492 5.313a2 2 0 0 1-3 .019L5 15c-1.5-1.5-3-3.2-3-5.5"/>"#,
);
lucide!(
    PAUSE,
    "pause",
    r#"<rect x="14" y="3" width="5" height="18" rx="1"/>"#,
    r#"<rect x="5" y="3" width="5" height="18" rx="1"/>"#,
);
lucide!(
    PLAY,
    "play",
    r#"<path d="M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z"/>"#,
);
lucide!(
    ARROW_LEFT_RIGHT,
    "arrow-left-right",
    r#"<path d="M8 3 4 7l4 4"/>"#,
    r#"<path d="M4 7h16"/>"#,
    r#"<path d="m16 21 4-4-4-4"/>"#,
    r#"<path d="M20 17H4"/>"#,
);
lucide!(
    ARROW_UP,
    "arrow-up",
    r#"<path d="m5 12 7-7 7 7"/>"#,
    r#"<path d="M12 19V5"/>"#,
);
lucide!(
    ARROW_DOWN,
    "arrow-down",
    r#"<path d="M12 5v14"/>"#,
    r#"<path d="m19 12-7 7-7-7"/>"#,
);
lucide!(
    LOG_OUT,
    "log-out",
    r#"<path d="m16 17 5-5-5-5"/>"#,
    r#"<path d="M21 12H9"/>"#,
    r#"<path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/>"#,
);
lucide!(CHECK, "check", r#"<path d="M20 6 9 17l-5-5"/>"#);
lucide!(
    SQUARE,
    "square",
    r#"<rect width="18" height="18" x="3" y="3" rx="2"/>"#,
);
lucide!(
    MESSAGE_SQUARE,
    "message-square",
    r#"<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>"#,
);
lucide!(
    REPLY,
    "reply",
    r#"<polyline points="9 17 4 12 9 7"/>"#,
    r#"<path d="M20 18v-2a4 4 0 0 0-4-4H4"/>"#,
);
/// A solid square, drawn in the element's colour: the card's Stop button icon (#233).
pub static SQUARE_FILLED: Icon = Icon {
    name: "square-filled",
    view: 24.0,
    body: r#"<rect x="6" y="6" width="12" height="12" rx="2.5" fill="currentColor"/>"#,
};
lucide!(
    LIST_END,
    "list-end",
    r#"<path d="M16 12H3"/>"#,
    r#"<path d="M16 6H3"/>"#,
    r#"<path d="M10 18H3"/>"#,
    r#"<path d="M21 6v10a2 2 0 0 1-2 2h-5"/>"#,
    r#"<path d="m16 16-2 2 2 2"/>"#,
);
lucide!(
    NAVIGATION,
    "navigation",
    r#"<path d="M3 11 22 2 13 21 11 13 3 11"/>"#,
);
lucide!(
    SEARCH,
    "search",
    r#"<path d="m21 21-4.34-4.34"/>"#,
    r#"<circle cx="11" cy="11" r="8"/>"#,
);
lucide!(
    PAW_PRINT,
    "paw-print",
    r#"<circle cx="11" cy="4" r="2"/>"#,
    r#"<circle cx="18" cy="8" r="2"/>"#,
    r#"<circle cx="20" cy="16" r="2"/>"#,
    r#"<path d="M9 10a5 5 0 0 1 5 5v3.5a3.5 3.5 0 0 1-6.84 1.045Q6.52 17.48 4.46 16.84A3.5 3.5 0 0 1 5.5 10Z"/>"#,
);
lucide!(
    LAYERS,
    "layers",
    r#"<path d="M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83z"/>"#,
    r#"<path d="M2 12a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 12"/>"#,
    r#"<path d="M2 17a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 17"/>"#,
);
lucide!(
    KEYBOARD,
    "keyboard",
    r#"<path d="M10 8h.01"/>"#,
    r#"<path d="M12 12h.01"/>"#,
    r#"<path d="M14 8h.01"/>"#,
    r#"<path d="M16 12h.01"/>"#,
    r#"<path d="M18 8h.01"/>"#,
    r#"<path d="M6 8h.01"/>"#,
    r#"<path d="M7 16h10"/>"#,
    r#"<path d="M8 12h.01"/>"#,
    r#"<rect width="20" height="16" x="2" y="4" rx="2"/>"#,
);
lucide!(
    PLUG,
    "plug",
    r#"<path d="M12 22v-5"/>"#,
    r#"<path d="M9 8V2"/>"#,
    r#"<path d="M15 8V2"/>"#,
    r#"<path d="M18 8v5a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V8Z"/>"#,
);
lucide!(
    INFO,
    "info",
    r#"<circle cx="12" cy="12" r="10"/>"#,
    r#"<path d="M12 16v-4"/>"#,
    r#"<path d="M12 8h.01"/>"#,
);
lucide!(
    ROTATE_CCW,
    "rotate-ccw",
    r#"<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/>"#,
    r#"<path d="M3 3v5h5"/>"#,
);
// The snooze menu's rows (#253).
lucide!(
    CLOCK,
    "clock",
    r#"<circle cx="12" cy="12" r="10"/>"#,
    r#"<path d="M12 6v6l4 2"/>"#,
);
lucide!(
    SUN,
    "sun",
    r#"<circle cx="12" cy="12" r="4"/>"#,
    r#"<path d="M12 2v2M12 20v2M2 12h2M20 12h2"/>"#,
    r#"<path d="m4.93 4.93 1.41 1.41M17.66 17.66l1.41 1.41"/>"#,
    r#"<path d="m6.34 17.66-1.41 1.41M19.07 4.93l-1.41 1.41"/>"#,
);
lucide!(
    MOON,
    "moon",
    r#"<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/>"#,
);
// A woken card's chip (#111): the same alarm-clock shape `src/renderer/index.html` draws.
lucide!(
    ALARM_CLOCK,
    "alarm-clock",
    r#"<circle cx="12" cy="13" r="8"/>"#,
    r#"<path d="M12 9v4l2 2"/>"#,
    r#"<path d="M5 3 2 6"/>"#,
    r#"<path d="m22 6-3-3"/>"#,
    r#"<path d="M6.38 18.7 4 21"/>"#,
    r#"<path d="M17.64 18.67 20 21"/>"#,
);

/// The icon named by a menu row's `icon` field (`t3pet_core::shell::menu_items`, `snooze_items`).
pub fn for_menu(name: &str) -> Option<&'static Icon> {
    Some(match name {
        "external-link" => &EXTERNAL_LINK,
        "check-check" => &CHECK_CHECK,
        "heart" => &HEART,
        "pause" => &PAUSE,
        "play" => &PLAY,
        "arrow-down" => &ARROW_DOWN,
        "arrow-up" => &ARROW_UP,
        "arrow-left-right" => &ARROW_LEFT_RIGHT,
        "settings" => &SETTINGS,
        "log-out" => &LOG_OUT,
        "clock" => &CLOCK,
        "sun" => &SUN,
        "moon" => &MOON,
        _ => return None,
    })
}

/// Petdex's mark (`src/settings/index.html`, `#i-petdex`), in its own colours: a pet tile shows it
/// before the name of a pet that came from Petdex (#220). A 64-unit box.
pub static PETDEX_MARK: Icon = Icon {
    name: "petdex",
    view: 64.0,
    body: concat!(
        r##"<defs><linearGradient id="petdex-body" x1="8" y1="8" x2="56" y2="56" gradientUnits="userSpaceOnUse"><stop stop-color="#3847f5"/><stop offset="1" stop-color="#1a1d2e"/></linearGradient></defs>"##,
        r##"<rect x="4" y="4" width="56" height="56" rx="16" fill="url(#petdex-body)"/>"##,
        r##"<g fill="#ffffff"><rect x="22" y="20" width="6" height="6"/><rect x="36" y="20" width="6" height="6"/><rect x="16" y="26" width="6" height="18"/><rect x="42" y="26" width="6" height="18"/><rect x="22" y="38" width="20" height="6"/></g>"##,
    ),
};

/// OpenAI's Blossom (`#i-openai`), used as provided and filled with the element's colour so the
/// theme can make it black or white, the two colours OpenAI ships. A 716-unit box that carries its
/// own clear space (about half), so it is drawn larger than the other marks (#220).
pub static OPENAI_BLOSSOM: Icon = Icon {
    name: "openai",
    view: 716.0,
    body: r##"<path fill="currentColor" d="M508.749 317.399C516.777 287.314 508.991 253.884 485.389 230.282C461.788 206.681 428.36 198.895 398.273 206.923C376.231 184.928 343.39 174.956 311.148 183.596C278.906 192.234 255.45 217.292 247.36 247.361C217.291 255.451 192.233 278.91 183.595 311.149C174.957 343.391 184.927 376.232 206.924 398.274C198.896 428.359 206.683 461.789 230.284 485.391C253.885 508.992 287.313 516.779 317.401 508.75C339.442 530.745 372.286 540.717 404.525 532.079C436.767 523.441 460.223 498.384 468.313 468.315C498.383 460.224 523.44 436.766 532.078 404.526C540.716 372.285 530.747 339.443 508.749 317.402V317.399ZM470.899 244.776C486.892 260.77 493.488 282.601 490.687 303.412L415.577 260.046C412.411 258.218 408.509 258.218 405.345 260.046L317.401 310.82V277.526C317.401 275.191 318.652 273.005 320.676 271.837L387.644 233.174C414.178 218.353 448.346 222.223 470.901 244.776H470.899ZM357.837 311.144L398.275 334.491V381.185L357.837 404.532L317.398 381.185V334.491L357.837 311.144ZM264.776 269.693C265.207 239.305 285.644 211.649 316.453 203.393C338.3 197.54 360.505 202.744 377.127 215.573L302.014 258.937C298.848 260.764 296.898 264.144 296.898 267.798V369.346L268.065 352.699C266.043 351.531 264.776 349.353 264.776 347.017V269.691V269.693ZM203.391 316.454C209.244 294.608 224.854 277.978 244.276 269.999V356.73C244.276 360.384 246.226 363.763 249.392 365.591L337.337 416.365L308.503 433.013C306.481 434.181 303.961 434.188 301.939 433.02L234.971 394.357C208.868 378.789 195.138 347.261 203.391 316.454ZM244.775 470.9C228.781 454.906 222.186 433.075 224.986 412.264L300.096 455.63C303.263 457.457 307.164 457.457 310.328 455.63L398.273 404.856V438.149C398.273 440.485 397.022 442.671 394.997 443.839L328.029 482.502C301.495 497.322 267.327 493.452 244.772 470.9H244.775ZM450.897 445.982C450.466 476.371 430.029 504.027 399.22 512.283C377.373 518.136 355.168 512.932 338.547 500.102L413.659 456.738C416.826 454.911 418.775 451.532 418.775 447.877V346.329L447.609 362.977C449.631 364.145 450.897 366.323 450.897 368.659V445.985V445.982ZM512.282 399.221C506.429 421.068 490.819 437.697 471.397 445.676V358.946C471.397 355.292 469.448 351.912 466.281 350.085L378.336 299.311L407.17 282.663C409.192 281.495 411.712 281.487 413.734 282.655L480.702 321.318C506.805 336.887 520.536 368.415 512.282 399.221Z"/>"##,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_menu_icon_resolves() {
        for name in [
            "external-link",
            "check-check",
            "heart",
            "pause",
            "play",
            "arrow-down",
            "arrow-up",
            "arrow-left-right",
            "settings",
            "log-out",
        ] {
            assert!(for_menu(name).is_some(), "missing menu icon {name}");
        }
        assert!(for_menu("not-an-icon").is_none());
    }

    #[test]
    fn the_woke_chip_icon_is_the_alarm_clock() {
        assert_eq!(ALARM_CLOCK.name, "alarm-clock");
        assert!(ALARM_CLOCK.body.contains("<circle"));
        assert!(ALARM_CLOCK.body.contains("stroke=\"currentColor\""));
    }

    #[test]
    fn icons_carry_the_stylesheet_colour_and_stroke() {
        assert!(EXTERNAL_LINK.body.contains("stroke=\"currentColor\""));
        assert!(EXTERNAL_LINK.body.contains("stroke-width=\"1.75\""));
        assert!(X.body.contains("stroke-width=\"2.5\""));
        assert_eq!(EXTERNAL_LINK.view, 24.0);
    }
}
