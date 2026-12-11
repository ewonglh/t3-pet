//! The pet's own settings file in the app data folder (never under `~/.t3`). Tolerant on read: a
//! missing, corrupt or odd file gives the defaults. Written atomically.
//!
//! Keys are the exact camelCase ones the Electron build writes, so an existing `settings.json`
//! keeps working in both directions.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value, json};

/// Longest settings file read; room for 200 per-pet frame rates with long names.
pub const MAX_BYTES: u64 = 64 * 1024;

/// The settings window's panes, in menu order.
pub const SECTIONS: [&str; 6] = ["general", "pets", "cards", "keyboard", "service", "about"];

/// Poll intervals offered: 1 s, 5 s and 30 s, and nothing else (owner decision, #20).
pub const POLL_CHOICES: [u32; 3] = [1000, 5000, 30000];

pub const GAZE_MIN: u32 = 80;
pub const GAZE_MAX: u32 = 400;
pub const GAZE_DEFAULT: u32 = 220;

/// The key the built-in pet's frame rate is saved under; an installed pet called "Pip" cannot clash.
pub const BUILTIN_FPS_KEY: &str = ":builtin";
pub const FPS_MIN: u32 = 1;
pub const FPS_MAX: u32 = 30;
pub const FPS_KEY_MAX: usize = 80;
pub const FPS_ENTRIES_MAX: usize = 200;

pub const MIN_W: i64 = 560;
pub const MIN_H: i64 = 420;
pub const MAX_W: i64 = 1600;
pub const MAX_H: i64 = 1400;

pub const IDLE_DELAY_MIN: u32 = 0;
pub const IDLE_DELAY_MAX: u32 = 10_000;
pub const IDLE_DELAY_STEP: u32 = 500;
pub const IDLE_DELAY_DEFAULT: u32 = 2_500;

/// A saved idle pause in ms: a multiple of [`IDLE_DELAY_STEP`] from 0 to 10 000.
pub type IdleDelay = u32;

pub const PET_SCALE_MIN: f32 = 0.5;
pub const PET_SCALE_MAX: f32 = 2.0;
pub const PET_SCALE_STEP: f32 = 0.25;
pub const PET_SCALE_DEFAULT: f32 = 1.0;

/// The theme choice. `Auto` is "Match system".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    #[default]
    Auto,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::Auto, ThemeChoice::Light, ThemeChoice::Dark];

    pub fn as_str(self) -> &'static str {
        match self {
            ThemeChoice::Auto => "auto",
            ThemeChoice::Light => "light",
            ThemeChoice::Dark => "dark",
        }
    }

    /// A saved value, or `Auto` for anything else.
    pub fn parse(value: &str) -> Self {
        match value {
            "light" => ThemeChoice::Light,
            "dark" => ThemeChoice::Dark,
            _ => ThemeChoice::Auto,
        }
    }
}

/// The theme actually drawn after `Auto` has been resolved against the OS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolvedTheme {
    Light,
    Dark,
}

impl ResolvedTheme {
    pub fn as_str(self) -> &'static str {
        match self {
            ResolvedTheme::Light => "light",
            ResolvedTheme::Dark => "dark",
        }
    }
}

/// A fixed choice wins; `Auto` follows the OS.
pub fn resolve_theme(choice: ThemeChoice, system_dark: bool) -> ResolvedTheme {
    match choice {
        ThemeChoice::Light => ResolvedTheme::Light,
        ThemeChoice::Dark => ResolvedTheme::Dark,
        ThemeChoice::Auto if system_dark => ResolvedTheme::Dark,
        ThemeChoice::Auto => ResolvedTheme::Light,
    }
}

/// What Enter does in the live card's follow-up bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FollowUpBehavior {
    #[default]
    Queue,
    Steer,
}

impl FollowUpBehavior {
    pub const ALL: [FollowUpBehavior; 2] = [FollowUpBehavior::Queue, FollowUpBehavior::Steer];

    pub fn as_str(self) -> &'static str {
        match self {
            FollowUpBehavior::Queue => "queue",
            FollowUpBehavior::Steer => "steer",
        }
    }

    /// A saved value, or `Queue` for anything else.
    pub fn parse(value: &str) -> Self {
        match value {
            "steer" => FollowUpBehavior::Steer,
            _ => FollowUpBehavior::Queue,
        }
    }

    /// The other choice, for Ctrl+Enter.
    pub fn other(self) -> Self {
        match self {
            FollowUpBehavior::Queue => FollowUpBehavior::Steer,
            FollowUpBehavior::Steer => FollowUpBehavior::Queue,
        }
    }

    /// What Enter (`ctrl == false`) or Ctrl+Enter does.
    pub fn for_key(self, ctrl: bool) -> Self {
        if ctrl { self.other() } else { self }
    }

    /// The word the live card shows for about two seconds after a send.
    pub fn notice(self) -> &'static str {
        match self {
            FollowUpBehavior::Queue => "Queued",
            FollowUpBehavior::Steer => "Steered",
        }
    }
}

/// Two seconds, the follow-up notice's lifetime.
pub const FOLLOW_UP_NOTICE_MS: u32 = 2000;

/// Which display the pet follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayMode {
    #[default]
    Never,
    Cursor,
    Window,
}

impl DisplayMode {
    pub const ALL: [DisplayMode; 3] =
        [DisplayMode::Cursor, DisplayMode::Window, DisplayMode::Never];

    pub fn as_str(self) -> &'static str {
        match self {
            DisplayMode::Never => "never",
            DisplayMode::Cursor => "cursor",
            DisplayMode::Window => "window",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "cursor" => DisplayMode::Cursor,
            "window" => DisplayMode::Window,
            _ => DisplayMode::Never,
        }
    }
}

/// Which settings pane a save names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    General,
    Pets,
    Cards,
    Keyboard,
    Service,
    About,
}

impl Section {
    pub const ALL: [Section; 6] = [
        Section::General,
        Section::Pets,
        Section::Cards,
        Section::Keyboard,
        Section::Service,
        Section::About,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Section::General => "general",
            Section::Pets => "pets",
            Section::Cards => "cards",
            Section::Keyboard => "keyboard",
            Section::Service => "service",
            Section::About => "about",
        }
    }

    /// A saved pane, following removed or renamed panes to the one that replaced them: Appearance
    /// merged into General, and "Live data" became Connection (`service`, once saved as `live`).
    pub fn parse(value: &str) -> Self {
        match value {
            "pets" => Section::Pets,
            "cards" => Section::Cards,
            "keyboard" => Section::Keyboard,
            "service" | "live" => Section::Service,
            "about" => Section::About,
            "appearance" | "general" => Section::General,
            _ => Section::General,
        }
    }
}

/// The Browse tab's view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrowseView {
    #[default]
    List,
    Grid,
}

impl BrowseView {
    pub fn as_str(self) -> &'static str {
        match self {
            BrowseView::List => "list",
            BrowseView::Grid => "grid",
        }
    }
}

/// The Browse tab's kind filter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrowseKind {
    #[default]
    All,
    Character,
    Creature,
    Object,
}

impl BrowseKind {
    pub const ALL: [BrowseKind; 4] = [
        BrowseKind::All,
        BrowseKind::Character,
        BrowseKind::Creature,
        BrowseKind::Object,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            BrowseKind::All => "",
            BrowseKind::Character => "character",
            BrowseKind::Creature => "creature",
            BrowseKind::Object => "object",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "character" => BrowseKind::Character,
            "creature" => BrowseKind::Creature,
            "object" => BrowseKind::Object,
            _ => BrowseKind::All,
        }
    }
}

/// The pet's drawn size: 0.5 to 2 in steps of 0.25, 1 by default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetScale(f32);

impl Default for PetScale {
    fn default() -> Self {
        Self(PET_SCALE_DEFAULT)
    }
}

impl PetScale {
    /// A value inside the offered range, snapped to the nearest step. Anything that is not a
    /// finite number gives the default.
    pub fn new(value: f32) -> Self {
        if !value.is_finite() {
            return Self::default();
        }
        let clamped = value.clamp(PET_SCALE_MIN, PET_SCALE_MAX);
        Self((clamped / PET_SCALE_STEP).round() * PET_SCALE_STEP)
    }

    pub fn value(self) -> f32 {
        self.0
    }

    /// The whole percentage Settings shows: 1.25 -> 125.
    pub fn percent(self) -> u32 {
        (self.0 * 100.0).round() as u32
    }
}

/// The saved settings window size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowSize {
    pub width: i64,
    pub height: i64,
}

/// One action -> accelerator map, in the order the settings window lists the actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    entries: Vec<(String, String)>,
}

/// `action -> accelerator`, one key per card action.
pub const DEFAULT_KEYS: [(&str, &str); 4] = [
    ("prev", "Up"),
    ("next", "Down"),
    ("open", "Enter"),
    ("settle", "Delete"),
];

/// The testing aid's defaults: force a status without a live T3 task. Off until turned on.
pub const DEFAULT_TEST_KEYS: [(&str, &str); 6] = [
    ("live", "Control+Alt+0"),
    ("idle", "Control+Alt+1"),
    ("working", "Control+Alt+2"),
    ("waiting", "Control+Alt+3"),
    ("done", "Control+Alt+4"),
    ("error", "Control+Alt+5"),
];

/// The order the settings window lists the card actions in.
pub const ACTIONS: [(&str, &str); 4] = [
    ("prev", "Previous card"),
    ("next", "Next card"),
    ("open", "Open thread"),
    ("settle", "Dismiss card"),
];

/// The order the settings window lists the test commands in.
pub const TEST_COMMANDS: [(&str, &str); 6] = [
    ("live", "Live T3 status"),
    ("idle", "Force idle"),
    ("working", "Force working"),
    ("waiting", "Force waiting on you"),
    ("done", "Force done"),
    ("error", "Force error"),
];

impl Default for Keymap {
    fn default() -> Self {
        Self::from_defaults(&DEFAULT_KEYS)
    }
}

impl Keymap {
    fn from_defaults(defaults: &[(&str, &str)]) -> Self {
        Self {
            entries: defaults
                .iter()
                .map(|(action, key)| ((*action).to_owned(), (*key).to_owned()))
                .collect(),
        }
    }

    /// The card action keys.
    pub fn card_defaults() -> Self {
        Self::default()
    }

    /// The test command keys.
    pub fn test_defaults() -> Self {
        Self::from_defaults(&DEFAULT_TEST_KEYS)
    }

    /// A map with `defaults` filled in wherever the saved pairs give nothing usable.
    pub fn with_defaults(pairs: &[(String, String)], defaults: &Keymap) -> Self {
        let entries = defaults
            .entries
            .iter()
            .map(|(action, fallback)| {
                let saved = pairs
                    .iter()
                    .find(|(a, _)| a == action)
                    .map(|(_, key)| key.trim())
                    .filter(|key| valid_accelerator(key));
                (action.clone(), saved.unwrap_or(fallback).to_owned())
            })
            .collect();
        Self { entries }
    }

    /// Reads one action -> accelerator object, filling in defaults.
    pub fn from_json(value: Option<&Value>, defaults: &Keymap) -> Self {
        let mut pairs = Vec::new();
        if let Some(Value::Object(map)) = value {
            for (action, key) in map {
                if let Some(key) = key.as_str() {
                    pairs.push((action.clone(), key.to_owned()));
                }
            }
        }
        Self::with_defaults(&pairs, defaults)
    }

    pub fn entries(&self) -> &[(String, String)] {
        &self.entries
    }

    pub fn get(&self, action: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(a, _)| a == action)
            .map(|(_, key)| key.as_str())
    }

    /// The action bound to an accelerator, or `None`. The first action wins a clash.
    pub fn action_for(&self, accelerator: &str) -> Option<&str> {
        if accelerator.is_empty() {
            return None;
        }
        self.entries
            .iter()
            .find(|(_, key)| key == accelerator)
            .map(|(action, _)| action.as_str())
    }

    /// action -> the earlier action already using the same chord.
    pub fn conflicts(&self) -> BTreeMap<String, String> {
        conflicts(&self.entries)
    }

    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        for (action, key) in &self.entries {
            map.insert(action.clone(), Value::String(key.clone()));
        }
        Value::Object(map)
    }
}

/// action -> the earlier action already using the same chord, in the order given.
pub fn conflicts(entries: &[(String, String)]) -> BTreeMap<String, String> {
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for (action, key) in entries {
        let normalized = normalize_accelerator(key);
        if normalized.is_empty() {
            continue;
        }
        if let Some(first) = seen.get(&normalized) {
            out.insert(action.clone(), first.clone());
        } else {
            seen.insert(normalized, action.clone());
        }
    }
    out
}

/// `event.key` -> the accelerator's name for it.
fn key_name(key: &str) -> Option<&'static str> {
    Some(match key {
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        " " | "Spacebar" => "Space",
        "Enter" => "Enter",
        "Tab" => "Tab",
        "Backspace" => "Backspace",
        "Delete" => "Delete",
        "Insert" => "Insert",
        "Home" => "Home",
        "End" => "End",
        "PageUp" => "PageUp",
        "PageDown" => "PageDown",
        "Escape" | "Esc" => "Escape",
        "Capslock" => "Capslock",
        "Printscreen" => "PrintScreen",
        _ => return None,
    })
}

fn is_modifier_key(key: &str) -> bool {
    matches!(
        key,
        "Shift"
            | "Control"
            | "Alt"
            | "Meta"
            | "AltGraph"
            | "OS"
            | "Super"
            | "Hyper"
            | "Fn"
            | "FnLock"
            | "Symbol"
            | "SymbolLock"
            | "Dead"
    )
}

/// Key names Electron knows, which `singleKey` accepts.
const ELECTRON_KEYS: [&str; 16] = [
    "Up",
    "Down",
    "Left",
    "Right",
    "Space",
    "Enter",
    "Tab",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "Escape",
    "PrintScreen",
];

fn single_key(key: &str) -> bool {
    key.chars().count() == 1 || is_function_key(key) || ELECTRON_KEYS.contains(&key)
}

fn is_function_key(key: &str) -> bool {
    let Some(rest) = key.strip_prefix(['F', 'f']) else {
        return false;
    };
    matches!(rest.parse::<u32>(), Ok(1..=24))
}

/// A usable accelerator: no spaces, no empty chord parts, a bounded length.
pub fn valid_accelerator(accelerator: &str) -> bool {
    let accel = accelerator.trim();
    !accel.is_empty()
        && accel.chars().count() <= 48
        && !accel.chars().any(char::is_whitespace)
        && accel.split('+').all(|part| !part.is_empty())
}

/// An accelerator as Electron wants it: modifiers in a fixed order, then one key, joined by `+`.
/// `None` for a modifier-only key or anything that is not a single key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: String,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

/// A key event as an Electron accelerator, or `""` when it cannot be one.
pub fn accelerator_from_event(event: &KeyEvent) -> String {
    if event.key.is_empty() || is_modifier_key(&event.key) {
        return String::new();
    }
    let key = key_name(&event.key).unwrap_or(&event.key);
    if !single_key(key) {
        return String::new();
    }
    let mut parts = Vec::new();
    if event.ctrl {
        parts.push("Control");
    }
    if event.alt {
        parts.push("Alt");
    }
    if event.shift {
        parts.push("Shift");
    }
    if event.meta {
        parts.push("Super");
    }
    parts.push(key);
    parts.join("+")
}

/// Modifier spellings normalised to Electron's names.
fn modifier(name: &str) -> &str {
    match name.to_ascii_lowercase().as_str() {
        "ctrl" | "cmd" | "command" | "control" | "cmdorctrl" | "commandorcontrol" => "control",
        "alt" | "option" => "alt",
        "shift" => "shift",
        "meta" | "super" | "win" => "super",
        _ => "",
    }
}

/// A comparison form: modifiers in one order, one case. `ctrl+alt+K` and `Control+Alt+k` match.
pub fn normalize_accelerator(accelerator: &str) -> String {
    if !valid_accelerator(accelerator) {
        return String::new();
    }
    let trimmed = accelerator.trim();
    let mut parts: Vec<&str> = trimmed.split('+').collect();
    let key = parts.pop().unwrap_or_default();
    let normalised: Vec<&str> = parts
        .iter()
        .map(|part| {
            let mapped = modifier(part);
            if mapped.is_empty() { *part } else { mapped }
        })
        .collect();
    let mut head: Vec<&str> = ["control", "alt", "shift", "super"]
        .into_iter()
        .filter(|m| normalised.contains(m))
        .collect();
    let mut extra: Vec<&str> = normalised
        .iter()
        .copied()
        .filter(|m| !["control", "alt", "shift", "super"].contains(m))
        .collect();
    extra.sort_unstable();
    extra.dedup();
    head.extend(extra);
    let key = if key.chars().count() == 1 {
        key.to_lowercase()
    } else {
        key.to_owned()
    };
    head.push(&key);
    head.join("+")
}

fn shown_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "Up" => "↑ Up",
        "Down" => "↓ Down",
        "Left" => "← Left",
        "Right" => "→ Right",
        "Space" => "Space",
        "Escape" => "Esc",
        _ => return None,
    })
}

fn shown_modifier(name: &str) -> &str {
    match name {
        "control" => "Ctrl",
        "alt" => "Alt",
        "shift" => "Shift",
        "super" => "Win",
        _ => name,
    }
}

/// What the reader sees: `↑ Up`, `Ctrl+Alt+4`, `A`.
pub fn accelerator_label(accelerator: &str) -> String {
    if !valid_accelerator(accelerator) {
        return String::new();
    }
    let mut parts: Vec<&str> = accelerator.trim().split('+').collect();
    let key = parts.pop().unwrap_or_default();
    let mut mods: Vec<&str> = Vec::new();
    for part in parts {
        let mapped = modifier(part);
        let mapped = if mapped.is_empty() { part } else { mapped };
        if !mods.contains(&mapped) {
            mods.push(mapped);
        }
    }
    let mut out: Vec<String> = ["control", "alt", "shift", "super"]
        .into_iter()
        .filter(|m| mods.contains(m))
        .map(|m| shown_modifier(m).to_owned())
        .collect();
    out.push(shown_key(key).unwrap_or(key).to_owned());
    out.join("+")
}

/// A spoken form for aria-labels: arrows read as words.
pub fn spoken_accelerator(accelerator: &str) -> String {
    if !valid_accelerator(accelerator) {
        return String::new();
    }
    let mut parts: Vec<&str> = accelerator.trim().split('+').collect();
    let key = parts.pop().unwrap_or_default();
    let words = match key {
        "Up" => "Up arrow",
        "Down" => "Down arrow",
        "Left" => "Left arrow",
        "Right" => "Right arrow",
        "Space" => "Space",
        "Escape" => "Escape",
        _ => key,
    };
    let mut out: Vec<String> = parts
        .into_iter()
        .map(|part| {
            let mapped = modifier(part);
            let mapped = if mapped.is_empty() { part } else { mapped };
            shown_modifier(mapped).to_owned()
        })
        .collect();
    out.push(words.to_owned());
    out.join(" ")
}

/// The display name a frame rate is saved under, or the built-in key. Names are capped at 80
/// characters and `__proto__` is refused, matching a pet manifest's name cap.
pub fn fps_key_for(pet_name: Option<&str>) -> String {
    let Some(name) = pet_name else {
        return BUILTIN_FPS_KEY.to_owned();
    };
    let key: String = name.trim().chars().take(FPS_KEY_MAX).collect();
    if !key.is_empty() && key != "__proto__" {
        key
    } else {
        BUILTIN_FPS_KEY.to_owned()
    }
}

/// A saved per-pet frame rate map: only objects, valid keys and integer values in 1..=30.
pub fn read_pet_fps(value: Option<&Value>) -> BTreeMap<String, u32> {
    let mut out = BTreeMap::new();
    let Some(Value::Object(map)) = value else {
        return out;
    };
    for (key, value) in map.iter().take(FPS_ENTRIES_MAX) {
        if key.is_empty() || key.chars().count() > FPS_KEY_MAX || key == "__proto__" {
            continue;
        }
        let Some(n) = value.as_i64() else {
            continue;
        };
        out.insert(key.clone(), n.clamp(FPS_MIN as i64, FPS_MAX as i64) as u32);
    }
    out
}

/// The saved frame rate for a key, if there is one.
pub fn pet_fps_for(pet_fps: &BTreeMap<String, u32>, key: &str) -> Option<u32> {
    pet_fps.get(key).copied()
}

/// An installed pet, as the frame-rate migration needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledPet {
    pub key: String,
    pub name: String,
}

/// Before #130 the keys were folder names. Move a key that is an installed pet's folder name to
/// that pet's name. Unknown keys stay. A key that is also the name of some installed pet is left
/// alone, since it is probably already a name. When the name already has a value, that wins.
/// `exclude` names a folder being removed: its key is moved or dropped too.
pub fn migrate_pet_fps(
    pet_fps: &BTreeMap<String, u32>,
    installed: &[InstalledPet],
    exclude: Option<&str>,
) -> (BTreeMap<String, u32>, bool) {
    let mut out = pet_fps.clone();
    let names: Vec<String> = installed
        .iter()
        .map(|pet| fps_key_for(Some(&pet.name)))
        .collect();
    let mut changed = false;
    for pet in installed {
        let to = fps_key_for(Some(&pet.name));
        let going = exclude == Some(pet.key.as_str());
        let has_value = out.contains_key(&pet.key);
        if pet.key == to || !has_value || names.contains(&pet.key) {
            continue;
        }
        if !going && !out.contains_key(&to) {
            let value = out[&pet.key];
            out.insert(to, value);
        }
        out.remove(&pet.key);
        changed = true;
    }
    (out, changed)
}

/// A saved idle pause in ms: a multiple of 500 from 0 to 10 000.
pub fn read_idle_delay(value: Option<&Value>) -> u32 {
    let Some(n) = value.and_then(Value::as_f64) else {
        return IDLE_DELAY_DEFAULT;
    };
    if !n.is_finite() {
        return IDLE_DELAY_DEFAULT;
    }
    let clamped = n.clamp(IDLE_DELAY_MIN as f64, IDLE_DELAY_MAX as f64);
    ((clamped / IDLE_DELAY_STEP as f64).round() as u32) * IDLE_DELAY_STEP
}

fn read_gaze_radius(value: Option<&Value>) -> u32 {
    let Some(n) = value.and_then(Value::as_i64) else {
        return GAZE_DEFAULT;
    };
    n.clamp(GAZE_MIN as i64, GAZE_MAX as i64) as u32
}

fn read_poll(value: Option<&Value>) -> u32 {
    match value.and_then(Value::as_u64) {
        Some(ms) if POLL_CHOICES.contains(&(ms as u32)) => ms as u32,
        _ => POLL_CHOICES[0],
    }
}

fn read_window(value: Option<&Value>) -> Option<WindowSize> {
    let Value::Object(map) = value? else {
        return None;
    };
    let width = map.get("width").and_then(Value::as_i64)?;
    let height = map.get("height").and_then(Value::as_i64)?;
    if !(MIN_W..=MAX_W).contains(&width) || !(MIN_H..=MAX_H).contains(&height) {
        return None;
    }
    Some(WindowSize { width, height })
}

/// The pet key rule `pet.json`'s folder name follows: letters, digits, dot, dash, underscore.
pub fn valid_pet_key(key: &str) -> bool {
    !key.is_empty()
        && key != "."
        && key != ".."
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// Every setting, in the shape `settings.json` stores.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Folder name of the chosen pet, or `None` for Pip.
    pub pet: Option<String>,
    /// Whether the pet follows the cursor. Off until turned on.
    pub follow: bool,
    /// Card action -> accelerator.
    pub keys: Keymap,
    /// Whether the opt-in shortcuts that force a status are on.
    pub test_keys: bool,
    /// The test commands' bindings.
    pub test: Keymap,
    pub launch_at_login: bool,
    pub poll_ms: u32,
    pub gaze_radius: u32,
    pub section: Section,
    pub window: Option<WindowSize>,
    pub theme: ThemeChoice,
    /// Off (the default) the pet floats; on it walks, falls and can be hurt.
    pub gravity: bool,
    pub display: DisplayMode,
    /// Frame rate per pet, keyed by display name; Pip is `:builtin`.
    pub pet_fps: BTreeMap<String, u32>,
    pub idle_delay_ms: u32,
    pub pet_scale: PetScale,
    pub follow_up: FollowUpBehavior,
    pub browse_view: BrowseView,
    pub browse_kind: BrowseKind,
    pub show_thought: bool,
    /// On, the pet stays put and the UI fades instead of sliding. Adds to the OS setting.
    pub reduce_motion: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            pet: None,
            follow: false,
            keys: Keymap::card_defaults(),
            test_keys: false,
            test: Keymap::test_defaults(),
            launch_at_login: false,
            poll_ms: POLL_CHOICES[0],
            gaze_radius: GAZE_DEFAULT,
            section: Section::General,
            window: None,
            theme: ThemeChoice::Auto,
            gravity: false,
            display: DisplayMode::Never,
            pet_fps: BTreeMap::new(),
            idle_delay_ms: IDLE_DELAY_DEFAULT,
            pet_scale: PetScale::default(),
            follow_up: FollowUpBehavior::Queue,
            browse_view: BrowseView::List,
            browse_kind: BrowseKind::All,
            show_thought: true,
            reduce_motion: false,
        }
    }
}

impl Settings {
    /// A tolerant read of a JSON value: bad individual fields fall back to their defaults.
    pub fn from_json(raw: &Value) -> Self {
        let Value::Object(raw) = raw else {
            return Self::default();
        };
        let get = |key: &str| raw.get(key);
        let default = Self::default();
        let pet = get("pet")
            .and_then(Value::as_str)
            .filter(|pet| valid_pet_key(pet))
            .map(str::to_owned);
        Self {
            pet,
            follow: get("follow") == Some(&Value::Bool(true)),
            keys: Keymap::from_json(get("keys"), &default.keys),
            test_keys: get("testKeys") == Some(&Value::Bool(true)),
            test: Keymap::from_json(get("test"), &default.test),
            launch_at_login: get("launchAtLogin") == Some(&Value::Bool(true)),
            poll_ms: read_poll(get("pollMs")),
            gaze_radius: read_gaze_radius(get("gazeRadius")),
            section: get("section")
                .and_then(Value::as_str)
                .map(Section::parse)
                .unwrap_or_default(),
            window: read_window(get("window")),
            theme: get("theme")
                .and_then(Value::as_str)
                .map(ThemeChoice::parse)
                .unwrap_or_default(),
            gravity: get("gravity") == Some(&Value::Bool(true)),
            display: get("display")
                .and_then(Value::as_str)
                .map(DisplayMode::parse)
                .unwrap_or_default(),
            pet_fps: read_pet_fps(get("petFps")),
            idle_delay_ms: read_idle_delay(get("idleDelayMs")),
            pet_scale: PetScale::new(get("petScale").and_then(Value::as_f64).unwrap_or(1.0) as f32),
            follow_up: get("followUp")
                .and_then(Value::as_str)
                .map(FollowUpBehavior::parse)
                .unwrap_or_default(),
            browse_view: match get("browseView").and_then(Value::as_str) {
                Some("grid") => BrowseView::Grid,
                _ => BrowseView::List,
            },
            browse_kind: get("browseKind")
                .and_then(Value::as_str)
                .map(BrowseKind::parse)
                .unwrap_or_default(),
            show_thought: get("showThought") != Some(&Value::Bool(false)),
            reduce_motion: get("reduceMotion") == Some(&Value::Bool(true)),
        }
    }

    /// The exact JSON `settings.json` holds, normalised first.
    pub fn to_json(&self) -> Value {
        let mut pet_fps = Map::new();
        for (key, fps) in self.pet_fps.iter().take(FPS_ENTRIES_MAX) {
            if !key.is_empty() && key.chars().count() <= FPS_KEY_MAX && key != "__proto__" {
                pet_fps.insert(key.clone(), Value::from((*fps).clamp(FPS_MIN, FPS_MAX)));
            }
        }
        let window = match self.window {
            Some(size) => json!({ "width": size.width, "height": size.height }),
            None => Value::Null,
        };
        json!({
            "pet": self.pet,
            "follow": self.follow,
            "keys": self.keys.to_json(),
            "testKeys": self.test_keys,
            "test": self.test.to_json(),
            "launchAtLogin": self.launch_at_login,
            "pollMs": read_poll(Some(&Value::from(self.poll_ms))),
            "gazeRadius": self.gaze_radius.clamp(GAZE_MIN, GAZE_MAX),
            "section": self.section.as_str(),
            "window": window,
            "theme": self.theme.as_str(),
            "gravity": self.gravity,
            "display": self.display.as_str(),
            "petFps": Value::Object(pet_fps),
            "idleDelayMs": read_idle_delay(Some(&Value::from(self.idle_delay_ms))),
            "petScale": PetScale::new(self.pet_scale.value()).value(),
            "followUp": self.follow_up.as_str(),
            "browseView": self.browse_view.as_str(),
            "browseKind": self.browse_kind.as_str(),
            "showThought": self.show_thought,
            "reduceMotion": self.reduce_motion,
        })
    }
}

/// Reads `settings.json`. A missing, oversized, corrupt or non-object file gives the defaults, and
/// so does any individual field that is not usable.
pub fn read_settings(path: impl AsRef<Path>) -> Settings {
    let path = path.as_ref();
    let Ok(metadata) = std::fs::metadata(path) else {
        return Settings::default();
    };
    if metadata.len() > MAX_BYTES {
        return Settings::default();
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return Settings::default();
    };
    let Ok(raw) = serde_json::from_str::<Value>(&text) else {
        return Settings::default();
    };
    Settings::from_json(&raw)
}

/// Writes every setting atomically (`.tmp` then rename). A failure is not fatal: the choice then
/// lasts for this run only.
pub fn write_settings(path: impl AsRef<Path>, settings: &Settings) -> bool {
    let path = path.as_ref();
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    let text = settings.to_json().to_string();
    std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, path).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn pet_key_rejects_dot_segments() {
        assert!(!valid_pet_key("."));
        assert!(!valid_pet_key(".."));
        assert!(valid_pet_key("a.b"));
        assert!(valid_pet_key("...x"));
    }

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "t3pet-settings-{name}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read_json(path: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn defaults_match_the_electron_build() {
        let s = Settings::default();
        assert_eq!(s.pet, None);
        assert!(!s.follow);
        assert_eq!(s.keys.get("prev"), Some("Up"));
        assert_eq!(s.keys.get("next"), Some("Down"));
        assert_eq!(s.keys.get("open"), Some("Enter"));
        assert_eq!(s.keys.get("settle"), Some("Delete"));
        assert_eq!(s.test.get("idle"), Some("Control+Alt+1"));
        assert_eq!(s.poll_ms, 1000);
        assert_eq!(s.gaze_radius, 220);
        assert_eq!(s.section, Section::General);
        assert_eq!(s.theme, ThemeChoice::Auto);
        assert!(!s.gravity);
        assert_eq!(s.display, DisplayMode::Never);
        assert_eq!(s.idle_delay_ms, 2500);
        assert_eq!(s.pet_scale.value(), 1.0);
        assert_eq!(s.follow_up, FollowUpBehavior::Queue);
        assert_eq!(s.browse_view, BrowseView::List);
        assert_eq!(s.browse_kind, BrowseKind::All);
        assert!(s.show_thought);
        assert!(!s.reduce_motion);
    }

    #[test]
    fn theme_choices_and_resolution() {
        assert_eq!(
            ThemeChoice::ALL.map(ThemeChoice::as_str),
            ["auto", "light", "dark"]
        );
        assert_eq!(
            resolve_theme(ThemeChoice::Light, true),
            ResolvedTheme::Light
        );
        assert_eq!(resolve_theme(ThemeChoice::Dark, false), ResolvedTheme::Dark);
        assert_eq!(resolve_theme(ThemeChoice::Auto, true), ResolvedTheme::Dark);
        assert_eq!(
            resolve_theme(ThemeChoice::Auto, false),
            ResolvedTheme::Light
        );
        assert_eq!(ThemeChoice::parse("solarized"), ThemeChoice::Auto);
    }

    #[test]
    fn follow_up_choice_and_notice() {
        assert_eq!(FollowUpBehavior::parse("steer"), FollowUpBehavior::Steer);
        assert_eq!(FollowUpBehavior::parse("later"), FollowUpBehavior::Queue);
        assert_eq!(
            FollowUpBehavior::Queue.for_key(false),
            FollowUpBehavior::Queue
        );
        assert_eq!(
            FollowUpBehavior::Queue.for_key(true),
            FollowUpBehavior::Steer
        );
        assert_eq!(
            FollowUpBehavior::Steer.for_key(true),
            FollowUpBehavior::Queue
        );
        assert_eq!(FollowUpBehavior::Queue.notice(), "Queued");
        assert_eq!(FollowUpBehavior::Steer.notice(), "Steered");
        assert_eq!(FOLLOW_UP_NOTICE_MS, 2000);
    }

    #[test]
    fn pet_scale_clamps_and_snaps() {
        for v in [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0] {
            assert_eq!(PetScale::new(v).value(), v);
        }
        assert_eq!(PetScale::new(0.1).value(), 0.5);
        assert_eq!(PetScale::new(-3.0).value(), 0.5);
        assert_eq!(PetScale::new(2.5).value(), 2.0);
        assert_eq!(PetScale::new(f32::INFINITY).value(), 1.0);
        assert_eq!(PetScale::new(1.1).value(), 1.0);
        assert_eq!(PetScale::new(1.13).value(), 1.25);
        assert_eq!(PetScale::new(1.6).value(), 1.5);
        assert_eq!(PetScale::new(1.9).value(), 2.0);
        assert_eq!(PetScale::new(1.25).percent(), 125);
    }

    #[test]
    fn idle_delay_clamps_and_snaps() {
        assert_eq!(read_idle_delay(Some(&json!(2500))), 2500);
        assert_eq!(read_idle_delay(Some(&json!(0))), 0);
        assert_eq!(read_idle_delay(Some(&json!(-500))), 0);
        assert_eq!(read_idle_delay(Some(&json!(99_999))), 10_000);
        assert_eq!(read_idle_delay(Some(&json!(1234))), 1000);
        assert_eq!(read_idle_delay(Some(&json!(1250))), 1500);
        for ms in (IDLE_DELAY_MIN..=IDLE_DELAY_MAX).step_by(IDLE_DELAY_STEP as usize) {
            assert_eq!(read_idle_delay(Some(&json!(ms))), ms);
        }
        for bad in [json!("2500"), Value::Null, json!(true), json!({})] {
            assert_eq!(read_idle_delay(Some(&bad)), IDLE_DELAY_DEFAULT);
        }
    }

    #[test]
    fn keys_are_per_action_with_defaults_for_missing_ones() {
        let keys = Keymap::with_defaults(
            &[("prev".into(), "k".into()), ("open".into(), "o".into())],
            &Keymap::card_defaults(),
        );
        assert_eq!(keys.get("prev"), Some("k"));
        assert_eq!(keys.get("open"), Some("o"));
        assert_eq!(keys.get("next"), Some("Down"));
        assert_eq!(keys.action_for("k"), Some("prev"));
        assert_eq!(keys.action_for("Up"), None);
    }

    #[test]
    fn odd_key_values_fall_back() {
        let keys = Keymap::with_defaults(
            &[
                ("prev".into(), "   ".into()),
                ("next".into(), "bad chord".into()),
                ("open".into(), "  o  ".into()),
            ],
            &Keymap::card_defaults(),
        );
        assert_eq!(keys.get("prev"), Some("Up"));
        assert_eq!(keys.get("next"), Some("Down"));
        assert_eq!(keys.get("open"), Some("o"));
    }

    #[test]
    fn a_clash_resolves_to_the_first_action() {
        let keys = Keymap::with_defaults(
            &[("prev".into(), "x".into()), ("next".into(), "x".into())],
            &Keymap::card_defaults(),
        );
        assert_eq!(keys.action_for("x"), Some("prev"));
        let mut map = BTreeMap::new();
        for (action, key) in keys.entries() {
            map.entry(key.clone()).or_insert(action.clone());
        }
        assert_eq!(map.len(), 3);
    }

    #[test]
    fn valid_and_normalize_accelerators() {
        assert!(valid_accelerator("Up"));
        assert!(valid_accelerator("Control+Alt+4"));
        assert!(valid_accelerator("  Up  "));
        assert!(!valid_accelerator(""));
        assert!(!valid_accelerator("   "));
        assert!(!valid_accelerator("Control++Up"));
        assert!(!valid_accelerator("a b"));
        assert!(!valid_accelerator(&"x".repeat(49)));
        assert_eq!(
            normalize_accelerator("ctrl+alt+K"),
            normalize_accelerator("Control+Alt+k")
        );
        assert_eq!(
            normalize_accelerator("Cmd+Up"),
            normalize_accelerator("Control+Up")
        );
        assert_eq!(
            normalize_accelerator("Alt+Control+Up"),
            normalize_accelerator("Control+Alt+Up")
        );
        assert_eq!(normalize_accelerator("Option+Up"), "alt+Up");
        assert_eq!(normalize_accelerator("bad chord"), "");
    }

    #[test]
    fn conflicts_name_the_earlier_action() {
        let entries = vec![("prev".into(), "x".into()), ("next".into(), "X".into())];
        assert_eq!(
            conflicts(&entries).get("next").map(String::as_str),
            Some("prev")
        );
        let entries = vec![
            ("next".into(), "ctrl+Up".into()),
            ("prev".into(), "Control+Up".into()),
        ];
        assert_eq!(
            conflicts(&entries).get("prev").map(String::as_str),
            Some("next")
        );
        assert!(conflicts(&Keymap::card_defaults().entries.to_vec()).is_empty());
    }

    #[test]
    fn labels_and_spoken_forms() {
        assert_eq!(accelerator_label("Up"), "↑ Up");
        assert_eq!(accelerator_label("Down"), "↓ Down");
        assert_eq!(accelerator_label("Space"), "Space");
        assert_eq!(accelerator_label("Control+Alt+4"), "Ctrl+Alt+4");
        assert_eq!(accelerator_label("Super+a"), "Win+a");
        assert_eq!(accelerator_label("not a key"), "");
        assert_eq!(spoken_accelerator("Up"), "Up arrow");
        assert_eq!(spoken_accelerator("Control+Alt+Up"), "Ctrl Alt Up arrow");
        assert_eq!(spoken_accelerator(""), "");
    }

    #[test]
    fn key_events_become_accelerators() {
        assert_eq!(accelerator_from_event(&KeyEvent::from("ArrowUp")), "Up");
        assert_eq!(accelerator_from_event(&KeyEvent::from(" ")), "Space");
        assert_eq!(accelerator_from_event(&KeyEvent::from("F24")), "F24");
        assert_eq!(accelerator_from_event(&KeyEvent::from("F25")), "");
        assert_eq!(accelerator_from_event(&KeyEvent::from("Control")), "");
        assert_eq!(accelerator_from_event(&KeyEvent::from("Unidentified")), "");
        let mut event = KeyEvent::from("k");
        event.alt = true;
        event.ctrl = true;
        assert_eq!(accelerator_from_event(&event), "Control+Alt+k");
        let mut shift = KeyEvent::from("ArrowDown");
        shift.shift = true;
        assert_eq!(accelerator_from_event(&shift), "Shift+Down");
    }

    #[test]
    fn frame_rate_keys_are_pet_display_names() {
        assert_eq!(fps_key_for(None), ":builtin");
        assert_eq!(fps_key_for(Some("")), ":builtin");
        assert_eq!(fps_key_for(Some("   ")), ":builtin");
        assert_eq!(fps_key_for(Some(":builtin")), ":builtin");
        assert_eq!(fps_key_for(Some("boba")), "boba");
        assert_eq!(fps_key_for(Some("Boba Fett")), "Boba Fett");
        assert_eq!(fps_key_for(Some("  Mochi 猫 ")), "Mochi 猫");
        assert_eq!(fps_key_for(Some("Pip")), "Pip");
        assert_eq!(fps_key_for(Some("__proto__")), ":builtin");
        assert_eq!(fps_key_for(Some(&"x".repeat(200))), "x".repeat(80));
    }

    #[test]
    fn pet_frame_rates_are_clamped_and_filtered() {
        assert!(read_pet_fps(None).is_empty());
        assert!(read_pet_fps(Some(&json!([]))).is_empty());
        assert!(read_pet_fps(Some(&json!("string"))).is_empty());
        let read = read_pet_fps(Some(&json!({ ":builtin": 0, "boba": 35 })));
        assert_eq!(read.get(":builtin"), Some(&1));
        assert_eq!(read.get("boba"), Some(&30));
        let odd = read_pet_fps(Some(
            &json!({ ":builtin": 12.5, "boba": "15", "amy": null }),
        ));
        assert!(odd.is_empty());
        let bad = read_pet_fps(Some(&json!({
            "": 10, "__proto__": 10, "boba": 10
        })));
        assert_eq!(bad.len(), 1);
        assert_eq!(pet_fps_for(&bad, "boba"), Some(10));
        assert_eq!(pet_fps_for(&bad, "constructor"), None);
        let mut many = Map::new();
        for i in 0..250 {
            many.insert(format!("pet {i}"), json!(10));
        }
        assert_eq!(read_pet_fps(Some(&Value::Object(many))).len(), 200);
    }

    #[test]
    fn migrating_folder_keys_to_names() {
        let installed = vec![
            InstalledPet {
                key: "boba".into(),
                name: "Boba Fett".into(),
            },
            InstalledPet {
                key: "mochi".into(),
                name: "Mochi".into(),
            },
            InstalledPet {
                key: "same".into(),
                name: "same".into(),
            },
        ];
        let mut before = BTreeMap::new();
        before.insert(":builtin".into(), 10);
        before.insert("boba".into(), 20);
        before.insert("gone".into(), 5);
        before.insert("Boba Fett".into(), 25);
        let (after, changed) = migrate_pet_fps(&before, &installed, None);
        assert!(changed);
        assert_eq!(after.len(), 3);
        assert_eq!(after.get("Boba Fett"), Some(&25));
        assert!(!after.contains_key("boba"));
        let mut before = BTreeMap::new();
        before.insert("boba".into(), 20);
        before.insert("mochi".into(), 6);
        let (after, changed) = migrate_pet_fps(&before, &installed, None);
        assert!(changed);
        assert_eq!(after.get("Boba Fett"), Some(&20));
        assert_eq!(after.get("Mochi"), Some(&6));
        assert!(!migrate_pet_fps(&after, &installed, None).1);
        let twins = vec![
            InstalledPet {
                key: "a".into(),
                name: "Twin".into(),
            },
            InstalledPet {
                key: "b".into(),
                name: "Twin".into(),
            },
        ];
        let mut before = BTreeMap::new();
        before.insert("a".into(), 4);
        before.insert("b".into(), 9);
        assert_eq!(
            migrate_pet_fps(&before, &twins, None).0.get("Twin"),
            Some(&4)
        );
    }

    #[test]
    fn removing_a_pet_drops_its_old_folder_key() {
        let installed = vec![
            InstalledPet {
                key: "boba".into(),
                name: "Boba Fett".into(),
            },
            InstalledPet {
                key: "amy".into(),
                name: "Amy".into(),
            },
        ];
        let mut before = BTreeMap::new();
        before.insert(":builtin".into(), 10);
        before.insert("boba".into(), 20);
        before.insert("amy".into(), 7);
        let (after, changed) = migrate_pet_fps(&before, &installed, Some("boba"));
        assert!(changed);
        assert_eq!(after.len(), 2);
        assert_eq!(after.get("Amy"), Some(&7));
        assert!(!after.contains_key("Boba Fett"));
    }

    #[test]
    fn sections_follow_renamed_panes() {
        for section in SECTIONS {
            assert_eq!(Section::parse(section).as_str(), section);
        }
        assert_eq!(Section::parse("appearance"), Section::General);
        assert_eq!(Section::parse("live"), Section::Service);
        assert_eq!(Section::parse("nope"), Section::General);
        assert_eq!(Section::parse("3"), Section::General);
    }

    #[test]
    fn settings_round_trip_through_a_file() {
        let dir = temp_dir("round-trip");
        let file = dir.join("settings.json");
        let settings = Settings {
            pet: Some("boba".into()),
            follow: true,
            theme: ThemeChoice::Dark,
            gravity: true,
            display: DisplayMode::Window,
            pet_scale: PetScale::new(1.75),
            ..Settings::default()
        };
        assert!(write_settings(&file, &settings));
        assert_eq!(read_settings(&file), settings);
        assert_eq!(
            read_json(&file)["petScale"],
            json!(1.75),
            "a bad value is never written"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reduce_motion_is_opt_in_and_round_trips() {
        // A settings file from before the switch has no field at all.
        let old = json!({ "pet": "boba", "showThought": true });
        assert!(!Settings::from_json(&old).reduce_motion);
        assert_eq!(
            Settings::default().to_json().get("reduceMotion"),
            Some(&Value::Bool(false)),
            "the switch is always written"
        );

        let dir = temp_dir("reduce-motion");
        let file = dir.join("settings.json");
        let settings = Settings {
            reduce_motion: true,
            ..Settings::default()
        };
        assert!(write_settings(&file, &settings));
        assert!(read_settings(&file).reduce_motion);
        assert_eq!(read_json(&file)["reduceMotion"], json!(true));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_or_corrupt_file_gives_defaults() {
        let dir = temp_dir("bad");
        let file = dir.join("settings.json");
        assert_eq!(read_settings(&file), Settings::default());
        std::fs::write(&file, "{not json").unwrap();
        assert_eq!(read_settings(&file), Settings::default());
        std::fs::write(&file, "[]").unwrap();
        assert_eq!(read_settings(&file), Settings::default());
        std::fs::write(&file, "{\"pet\":\"../../etc\"}").unwrap();
        assert_eq!(read_settings(&file), Settings::default());
        assert!(!write_settings(
            dir.join("missing").join("settings.json"),
            &Settings::default()
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_oversized_file_is_ignored() {
        let dir = temp_dir("big");
        let file = dir.join("settings.json");
        let pad = "x".repeat(MAX_BYTES as usize + 1);
        std::fs::write(&file, format!("{{\"pet\":\"boba\",\"pad\":\"{pad}\"}}")).unwrap();
        assert_eq!(read_settings(&file), Settings::default());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn individual_bad_fields_fall_back_without_losing_good_ones() {
        let dir = temp_dir("fields");
        let file = dir.join("settings.json");
        std::fs::write(
            &file,
            json!({
                "pet": "boba",
                "follow": "yes",
                "pollMs": 1234,
                "gazeRadius": 9000,
                "section": "live",
                "window": { "width": 1024, "height": 700 },
                "theme": 7,
                "display": "nonsense",
                "idleDelayMs": 1700,
                "petScale": 1.3,
                "browseView": "grid",
                "browseKind": "creature",
                "showThought": "no"
            })
            .to_string(),
        )
        .unwrap();
        let s = read_settings(&file);
        assert_eq!(s.pet.as_deref(), Some("boba"));
        assert!(!s.follow);
        assert_eq!(s.poll_ms, 1000);
        assert_eq!(s.gaze_radius, 400);
        assert_eq!(s.section, Section::Service);
        assert_eq!(
            s.window,
            Some(WindowSize {
                width: 1024,
                height: 700
            })
        );
        assert_eq!(s.theme, ThemeChoice::Auto);
        assert_eq!(s.display, DisplayMode::Never);
        assert_eq!(s.idle_delay_ms, 1500);
        assert_eq!(s.pet_scale.value(), 1.25);
        assert_eq!(s.browse_view, BrowseView::Grid);
        assert_eq!(s.browse_kind, BrowseKind::Creature);
        assert!(s.show_thought);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn window_sizes_are_sane_pairs_or_none() {
        for (width, height) in [(100, 700), (1024, 100), (99999, 99999)] {
            let value = json!({ "width": width, "height": height });
            assert_eq!(read_window(Some(&value)), None);
        }
        assert_eq!(
            read_window(Some(&json!({ "width": 1024.5, "height": 700 }))),
            None
        );
        assert_eq!(read_window(Some(&json!({ "width": 1024 }))), None);
        assert_eq!(read_window(Some(&json!("big"))), None);
        assert_eq!(
            read_window(Some(&json!({ "width": 560, "height": 420 }))),
            Some(WindowSize {
                width: 560,
                height: 420
            })
        );
    }

    #[test]
    fn written_keys_follow_the_schema() {
        let settings = Settings::default();
        let json = settings.to_json();
        for key in [
            "pet",
            "follow",
            "keys",
            "testKeys",
            "test",
            "launchAtLogin",
            "pollMs",
            "gazeRadius",
            "section",
            "window",
            "theme",
            "gravity",
            "display",
            "petFps",
            "idleDelayMs",
            "petScale",
            "followUp",
            "browseView",
            "browseKind",
            "showThought",
            "reduceMotion",
        ] {
            assert!(json.get(key).is_some(), "missing {key}");
        }
        assert_eq!(json["keys"]["prev"], "Up");
        assert_eq!(json["test"]["error"], "Control+Alt+5");
        assert_eq!(json["theme"], "auto");
    }

    impl KeyEvent {
        fn from(key: &str) -> Self {
            Self {
                key: key.to_owned(),
                ..Self::default()
            }
        }
    }
}
