//! The settings window, as `design/settings.html` draws it: a 240px sidebar with a search field and
//! six panes, and a scrolling list of grouped rows. The view is pure; [`SettingsUi`] holds what the
//! window shows and [`SettingsEvent`] carries every change back to the app, which owns the pet and
//! the pairing.

use rune::{
    Color, Cursor, Drag, El, Key, KeyEvent, Phase, Pixels, ScrollSpec, TextEdit, TextStyle, Tx,
    col, edit_access, el, icon, row, text, text_input,
};
use std::collections::HashMap;
use std::rc::Rc;
use t3pet_core::settings::{
    self as core_settings, ACTIONS, BrowseKind, BrowseView, DEFAULT_KEYS, DEFAULT_TEST_KEYS,
    DisplayMode, FPS_MAX, FPS_MIN, GAZE_MAX, GAZE_MIN, IDLE_DELAY_STEP, Keymap, POLL_CHOICES,
    PetScale, ResolvedTheme, Settings, ThemeChoice,
};
use t3pet_core::shell::{TrayAction, UpdateState};
use t3pet_petdex::catalogue::{self as petdex, CataloguePet};
use t3pet_petdex::thumbnails::THUMB;

use crate::icons;
use crate::tokens::{
    RADIUS_PILL, SETTINGS_HEIGHT, SETTINGS_NAV, SETTINGS_SIDEBAR, SETTINGS_WIDTH, ThemeTokens,
};

pub const SETTINGS_SIZE: (f32, f32) = (SETTINGS_WIDTH, SETTINGS_HEIGHT);

/// The search field's key, so `/` and the clear button can focus it.
pub const SEARCH_KEY: &str = "settings-search";
/// The Browse tab's own search field.
pub const BROWSE_KEY: &str = "settings-browse-search";
/// The scrolling pane column, for `scroll_into_view`.
const PANES_KEY: &str = "settings-panes";

const BODY: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0);
const LABEL: TextStyle = TextStyle::new(13.0, 500.0).lh(18.0);
const HINT: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
const TITLE: TextStyle = TextStyle::new(15.0, 600.0).lh(20.0);
const NAV: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0);
const NAV_ON: TextStyle = TextStyle::new(13.0, 500.0).lh(18.0);
const VALUE: TextStyle = TextStyle::new(12.0, 500.0).lh(16.0);
const SMALL: TextStyle = TextStyle::new(11.0, 400.0).lh(14.0);
const KEYCAP: TextStyle = TextStyle::new(12.0, 500.0).lh(16.0).mono();

/// Slider track width, in points (`input[type=range]` is 200px in the mockup; the controls column
/// here also holds the value and reset button).
const TRACK: f32 = 168.0;
/// The Installed picker's tiles: the Electron app's compact pet tile (#220), a small rounded card
/// with the thumbnail above one line naming the pet.
const PET_TILE_W: f32 = 104.0;
const PET_TILE_H: f32 = 108.0;
const PET_TILE_GAP: f32 = 8.0;
/// The cross that removes a pet: 22x22 in the tile's top-right corner, 4pt from the edges.
const PET_REMOVE_BTN: f32 = 22.0;
const PET_REMOVE_INSET: f32 = 4.0;
/// The map key for Pip's preview: the built-in pet has no folder name.
pub const PIP_THUMB_KEY: &str = ":pip";
/// The pet preview drawn in a tile, kept under one frame's height.
const PET_THUMB: f32 = 56.0;
/// The tile's source marks: Petdex's own colours at 12pt, and OpenAI's Blossom drawn larger because
/// its art carries clear space of its own (`src/settings/settings.css`).
const PET_MARK: f32 = 12.0;
const PET_MARK_CODEX: f32 = 22.0;
/// How wide a name may get before it ends in an ellipsis: the tile inside its 8pt padding, less the
/// mark's footprint and the gap before the name, so a long name never widens its tile. Both marks
/// occupy `PET_MARK`: the Blossom's extra width is cancelled by its negative margins.
const PET_NAME_W: f32 = PET_TILE_W - 16.0 - PET_MARK - 4.0;
/// One row in the Browse list, tall enough for a thumbnail.
const BROWSE_ROW_H: f32 = 48.0;
/// The Browse row thumbnail.
const BROWSE_THUMB: f32 = 32.0;
/// The Browse viewport: `window height - 250`, clamped so a short window still scrolls and a tall
/// one does not strand the list in the middle of the pane.
const BROWSE_LIST_MIN_H: f32 = 240.0;
const BROWSE_LIST_MAX_H: f32 = 760.0;
/// The Browse gallery: as many compact tiles as the pane fits, each at most this wide.
const GALLERY_TILE_TARGET_W: f32 = 170.0;
const GALLERY_MIN_COLS: usize = 2;
const GALLERY_MAX_COLS: usize = 8;
const GALLERY_THUMB: f32 = 96.0;
const GALLERY_TILE_H: f32 = 188.0;
const GALLERY_GAP: f32 = 8.0;
const GALLERY_ROW_H: f32 = GALLERY_TILE_H + GALLERY_GAP;

/// The settings window's panes, in sidebar order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    General,
    Pets,
    Cards,
    Connection,
    Keyboard,
    About,
}

impl Pane {
    pub const ALL: [Pane; 6] = [
        Pane::General,
        Pane::Pets,
        Pane::Cards,
        Pane::Connection,
        Pane::Keyboard,
        Pane::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Pane::General => "General",
            Pane::Pets => "Pets",
            Pane::Cards => "Cards",
            Pane::Connection => "Connection",
            Pane::Keyboard => "Keyboard",
            Pane::About => "About",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Pane::General => "general",
            Pane::Pets => "pets",
            Pane::Cards => "cards",
            Pane::Connection => "connection",
            Pane::Keyboard => "keyboard",
            Pane::About => "about",
        }
    }

    fn icon(self) -> &'static rune::Icon {
        match self {
            Pane::General => &icons::SETTINGS,
            Pane::Pets => &icons::PAW_PRINT,
            Pane::Cards => &icons::LAYERS,
            Pane::Connection => &icons::PLUG,
            Pane::Keyboard => &icons::KEYBOARD,
            Pane::About => &icons::INFO,
        }
    }
}

/// Where a pet tile came from. Both Petdex and Codex folders get a Remove (#164, #165); the source
/// is what tells the main process which folder to delete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetSource {
    BuiltIn,
    Petdex,
    Codex,
}

impl PetSource {
    fn label(self) -> &'static str {
        match self {
            PetSource::BuiltIn => "Built in",
            PetSource::Petdex => "Petdex",
            PetSource::Codex => "Codex",
        }
    }

    fn removable(self) -> bool {
        matches!(self, PetSource::Petdex | PetSource::Codex)
    }
}

/// One tile in the pet picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetTile {
    /// The folder name, or `None` for Pip.
    pub key: Option<String>,
    pub name: String,
    pub source: PetSource,
}

impl PetTile {
    pub fn removable(&self) -> bool {
        self.source.removable()
    }
}

/// The Pets pane's two tabs: the installed picker, or the Petdex catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetTab {
    Installed,
    Browse,
}

impl PetTab {
    fn label(self) -> &'static str {
        match self {
            PetTab::Installed => "Installed",
            PetTab::Browse => "Browse",
        }
    }
}

/// The Browse pane's kind filter. `All` passes everything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetKind {
    All,
    Character,
    Creature,
    Object,
}

/// How the Browse tab draws the catalogue: large previews in a grid, or one row per pet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrowseLayout {
    /// Three large tiles per row.
    #[default]
    Gallery,
    /// A dense list with a small thumbnail.
    List,
}

impl BrowseLayout {
    pub const ALL: [BrowseLayout; 2] = [BrowseLayout::Gallery, BrowseLayout::List];

    fn label(self) -> &'static str {
        match self {
            BrowseLayout::Gallery => "Gallery",
            BrowseLayout::List => "List",
        }
    }

    /// The saved view this layout stands for. The core keeps Electron's names: Gallery is Grid.
    fn view(self) -> BrowseView {
        match self {
            BrowseLayout::Gallery => BrowseView::Grid,
            BrowseLayout::List => BrowseView::List,
        }
    }

    /// The layout a saved view asks for.
    fn from_view(view: BrowseView) -> Self {
        match view {
            BrowseView::Grid => BrowseLayout::Gallery,
            BrowseView::List => BrowseLayout::List,
        }
    }
}

impl PetKind {
    pub const ALL: [PetKind; 4] = [
        PetKind::All,
        PetKind::Character,
        PetKind::Creature,
        PetKind::Object,
    ];

    fn label(self) -> &'static str {
        match self {
            PetKind::All => "All",
            PetKind::Character => "Character",
            PetKind::Creature => "Creature",
            PetKind::Object => "Object",
        }
    }

    fn key(self) -> Option<&'static str> {
        match self {
            PetKind::All => None,
            PetKind::Character => Some("character"),
            PetKind::Creature => Some("creature"),
            PetKind::Object => Some("object"),
        }
    }

    /// The saved kind this filter stands for.
    fn browse_kind(self) -> BrowseKind {
        match self {
            PetKind::All => BrowseKind::All,
            PetKind::Character => BrowseKind::Character,
            PetKind::Creature => BrowseKind::Creature,
            PetKind::Object => BrowseKind::Object,
        }
    }

    /// The filter a saved kind asks for.
    fn from_kind(kind: BrowseKind) -> Self {
        match kind {
            BrowseKind::All => PetKind::All,
            BrowseKind::Character => PetKind::Character,
            BrowseKind::Creature => PetKind::Creature,
            BrowseKind::Object => PetKind::Object,
        }
    }
}

/// The Browse tab's state. The catalogue is held twice: once whole, once as the indices the
/// search and kind filter kept, so a frame does not re-filter thousands of rows.
pub struct BrowseState {
    pub pets: Rc<Vec<CataloguePet>>,
    filtered: Rc<Vec<usize>>,
    pub query: String,
    pub query_edit: TextEdit,
    pub kind: PetKind,
    /// The list or gallery, saved as the core's `browse_view`.
    pub layout: BrowseLayout,
    pub loading: bool,
    pub error: Option<String>,
    /// The slug being downloaded, if any.
    pub installing: Option<String>,
    pub notice: Option<String>,
    /// Decoded thumbnails, keyed by slug. A row draws a placeholder until its own arrives.
    pub thumbs: HashMap<String, Pixels>,
}

impl Default for BrowseState {
    fn default() -> Self {
        Self {
            pets: Rc::new(Vec::new()),
            filtered: Rc::new(Vec::new()),
            query: String::new(),
            query_edit: TextEdit::new(""),
            kind: PetKind::All,
            layout: BrowseLayout::Gallery,
            loading: false,
            error: None,
            installing: None,
            notice: None,
            thumbs: HashMap::new(),
        }
    }
}

impl BrowseState {
    /// Installs a new catalogue, keeping whatever is being typed.
    pub fn set_pets(&mut self, pets: Vec<CataloguePet>) {
        self.pets = Rc::new(pets);
        self.refilter();
    }

    /// Takes the saved view and kind, keeping whatever is being typed.
    fn adopt_settings(&mut self, settings: &Settings) {
        self.layout = BrowseLayout::from_view(settings.browse_view);
        let kind = PetKind::from_kind(settings.browse_kind);
        if self.kind != kind {
            self.kind = kind;
            self.refilter();
        }
    }

    fn refilter(&mut self) {
        self.filtered = Rc::new(petdex::filter(&self.pets, &self.query, self.kind.key()));
    }

    pub fn pet(&self, slug: &str) -> Option<&CataloguePet> {
        self.pets.iter().find(|pet| pet.slug == slug)
    }
}

/// The Connection pane's chip: the live socket's state, never the token.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConnectionStatus {
    #[default]
    NotPaired,
    Connecting,
    Connected,
    Failed,
}

impl ConnectionStatus {
    pub fn label(self) -> &'static str {
        match self {
            ConnectionStatus::NotPaired => "Not paired",
            ConnectionStatus::Connecting => "Connecting",
            ConnectionStatus::Connected => "Connected",
            ConnectionStatus::Failed => "Failed",
        }
    }
}

/// What the app pushes when the pairing or the socket changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConnectionView {
    pub status: ConnectionStatus,
    /// A test run's `T3PET_T3_TOKEN`: nothing is saved.
    pub via_env: bool,
    /// The last pairing failure, already safe to show: it never contains the token.
    pub message: Option<String>,
}

/// The Connection pane's state. The field is app state only, never saved.
pub struct ConnectionUi {
    pub status: ConnectionStatus,
    pub via_env: bool,
    /// The secure input's model; it holds the pasted link or token only until a pair succeeds.
    pub input: TextEdit,
    pub busy: bool,
    pub message: Option<String>,
}

impl Default for ConnectionUi {
    fn default() -> Self {
        Self {
            status: ConnectionStatus::NotPaired,
            via_env: false,
            input: TextEdit::new(""),
            busy: false,
            message: None,
        }
    }
}

impl ConnectionUi {
    pub fn paired(&self) -> bool {
        !matches!(self.status, ConnectionStatus::NotPaired)
    }

    /// Takes the app's view without touching what is being typed.
    pub fn set_view(&mut self, view: ConnectionView) {
        self.status = view.status;
        self.via_env = view.via_env;
        self.message = view.message;
    }

    /// The hint under the chip, in the order the pane shows it: the run-only note, a failure,
    /// then a short explanation of the chip.
    pub fn hint(&self) -> String {
        if self.via_env {
            return "Paired for this run only. Nothing is saved.".to_owned();
        }
        if let Some(message) = &self.message {
            return message.clone();
        }
        match self.status {
            ConnectionStatus::NotPaired => {
                "Run t3 auth session issue --token-only --ttl 30d --scope orchestration:read --scope orchestration:operate, then paste the token. T3 0.1.14 and later refuse the older /pair links.".to_owned()
            }
            ConnectionStatus::Connecting => {
                "Trying T3 Code. The database poller keeps working meanwhile.".to_owned()
            }
            ConnectionStatus::Connected => {
                "Live updates from T3 Code. The database poller stays as the fallback.".to_owned()
            }
            ConnectionStatus::Failed => {
                "Could not connect. Check T3 Code is running, then Retry.".to_owned()
            }
        }
    }
}

/// The key row being captured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyTarget {
    Card(String),
    Test(String),
}

impl KeyTarget {
    fn action(&self) -> &str {
        match self {
            KeyTarget::Card(action) | KeyTarget::Test(action) => action,
        }
    }

    fn key(&self) -> String {
        match self {
            KeyTarget::Card(action) => format!("settings-key-card-{action}"),
            KeyTarget::Test(action) => format!("settings-key-test-{action}"),
        }
    }
}

/// What the settings window can ask the app to do. The app applies settings and pushes them to
/// the pet; the filesystem (removal) and the OS (launch at login) stay in the app.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsEvent {
    Pane(Pane),
    QueryChanged,
    ClearQuery,
    ShowRow(Pane, &'static str),
    SetFollow(bool),
    SetGravity(bool),
    SetDisplay(DisplayMode),
    SetTheme(ThemeChoice),
    SetLaunchAtLogin(bool),
    SetPoll(u32),
    SetShowThought(bool),
    SetReduceMotion(bool),
    SetTestKeys(bool),
    SetPetTab(PetTab),
    BrowseChanged,
    BrowseClear,
    SetBrowseKind(PetKind),
    /// Gallery or List, saved as the core's `browse_view`.
    SetBrowseLayout(BrowseLayout),
    RefreshCatalogue,
    InstallPet(String),
    OpenPetdex(String),
    /// The slugs in the Browse list's visible range; the app loads their thumbnails.
    ThumbsVisible(Vec<String>),
    SetScale(f32),
    ResetScale,
    SetFps(u32),
    ResetFps,
    SetIdlePause(u32),
    ResetIdlePause,
    SetGazeRadius(u32),
    ResetGazeRadius,
    PickPet(Option<String>),
    RequestRemove(String),
    CancelRemove,
    ConfirmRemove,
    StartKey(KeyTarget),
    CancelKey,
    KeyCaptured(KeyTarget, String),
    ResetKey(KeyTarget),
    CheckUpdate,
    DownloadUpdate,
    RestartUpdate,
    /// The secure field's text: a bearer session token, or an older pairing link.
    PairToken(String),
    Unpair,
    Retry,
}

/// Everything the settings view shows.
pub struct SettingsUi {
    pub settings: Settings,
    pub theme: ThemeTokens,
    pub system_dark: bool,
    pub pane: Pane,
    pub query: String,
    pub query_edit: TextEdit,
    pub pets: Vec<PetTile>,
    /// Frame 0 of each installed pet's sheet, keyed by folder name ([`PIP_THUMB_KEY`] for Pip).
    /// A tile without an entry draws the paw until the app's loader sends one.
    pub pet_thumbs: HashMap<String, Pixels>,
    /// The Petdex Browse tab, its catalogue and its download state.
    pub pet_tab: PetTab,
    pub browse: BrowseState,
    /// The chosen pet's folder, or `None` for Pip.
    pub chosen: Option<String>,
    pub pet_name: String,
    /// The key the current pet's frame rate is saved under, and its own default.
    pub fps_key: String,
    pub fps_default: u32,
    pub listening: Option<KeyTarget>,
    pub key_notice: Option<(KeyTarget, String)>,
    pub confirm_remove: Option<PetTile>,
    pub remove_error: Option<String>,
    pub login_note: Option<String>,
    /// Settings > Connection: the chip, the secure field and the last failure.
    pub connection: ConnectionUi,
    /// A row opened from the search results, outlined until another search or pane pick.
    pub highlight: Option<&'static str>,
    /// The updater's state as the app last pushed it, and whether this copy may check at all.
    pub update: UpdateState,
    pub update_enabled: bool,
    /// What About says instead of the update controls when checking is off.
    pub update_off: String,
}

/// One message from the app: the pet's saved settings and the folders it found.
#[derive(Clone, Debug)]
pub struct SettingsSnapshot {
    pub settings: Settings,
    pub pets: Vec<PetTile>,
    pub chosen: Option<String>,
    pub pet_name: String,
    pub fps_key: String,
    pub fps_default: u32,
    pub system_dark: bool,
}

impl SettingsUi {
    pub fn new(settings: Settings, system_dark: bool) -> Self {
        let theme =
            ThemeTokens::for_theme(core_settings::resolve_theme(settings.theme, system_dark));
        let mut browse = BrowseState::default();
        browse.adopt_settings(&settings);
        Self {
            settings,
            theme,
            system_dark,
            pane: Pane::General,
            query: String::new(),
            query_edit: TextEdit::new(""),
            pets: Vec::new(),
            pet_thumbs: HashMap::new(),
            pet_tab: PetTab::Installed,
            browse,
            chosen: None,
            pet_name: "Pip".to_owned(),
            fps_key: core_settings::fps_key_for(None),
            fps_default: 8,
            listening: None,
            key_notice: None,
            confirm_remove: None,
            remove_error: None,
            login_note: None,
            connection: ConnectionUi::default(),
            highlight: None,
            update: UpdateState::initial(),
            update_enabled: false,
            update_off: "Updates only run in an installed copy.".to_owned(),
        }
    }

    /// Takes the app's copy without losing where the reader is or what they were typing.
    pub fn sync(&mut self, snapshot: SettingsSnapshot) {
        self.system_dark = snapshot.system_dark;
        self.settings = snapshot.settings;
        self.browse.adopt_settings(&self.settings);
        self.pets = snapshot.pets;
        self.chosen = snapshot.chosen;
        self.pet_name = snapshot.pet_name;
        self.fps_key = snapshot.fps_key;
        self.fps_default = snapshot.fps_default;
        self.refresh_theme();
    }

    fn refresh_theme(&mut self) {
        self.theme = ThemeTokens::for_theme(core_settings::resolve_theme(
            self.settings.theme,
            self.system_dark,
        ));
    }

    /// The frame rate the slider shows: the saved override, else the pet's own rate.
    pub fn current_fps(&self) -> u32 {
        self.settings
            .pet_fps
            .get(&self.fps_key)
            .copied()
            .unwrap_or(self.fps_default)
            .clamp(FPS_MIN, FPS_MAX)
    }

    fn keymap(&self, target: &KeyTarget) -> &Keymap {
        match target {
            KeyTarget::Card(_) => &self.settings.keys,
            KeyTarget::Test(_) => &self.settings.test,
        }
    }

    fn keymap_mut(&mut self, target: &KeyTarget) -> &mut Keymap {
        match target {
            KeyTarget::Card(_) => &mut self.settings.keys,
            KeyTarget::Test(_) => &mut self.settings.test,
        }
    }

    fn defaults(target: &KeyTarget) -> Keymap {
        match target {
            KeyTarget::Card(_) => Keymap::card_defaults(),
            KeyTarget::Test(_) => Keymap::test_defaults(),
        }
    }

    /// True when the event changed something saved, so the app can push it to the pet.
    pub fn apply(&mut self, event: &SettingsEvent) -> bool {
        let mut changed = false;
        match event {
            SettingsEvent::Pane(pane) => {
                self.pane = *pane;
                self.highlight = None;
            }
            SettingsEvent::QueryChanged => {
                self.query = self.query_edit.text.clone();
                self.highlight = None;
            }
            SettingsEvent::ClearQuery => {
                self.query.clear();
                self.query_edit.replace_text(String::new());
                self.highlight = None;
            }
            SettingsEvent::ShowRow(pane, key) => {
                self.pane = *pane;
                self.highlight = Some(key);
                if *pane == Pane::Pets {
                    self.pet_tab = PetTab::Installed;
                }
            }
            SettingsEvent::SetFollow(on) => changed = set(&mut self.settings.follow, *on),
            SettingsEvent::SetGravity(on) => changed = set(&mut self.settings.gravity, *on),
            SettingsEvent::SetDisplay(mode) => changed = set(&mut self.settings.display, *mode),
            SettingsEvent::SetTheme(choice) => {
                changed = set(&mut self.settings.theme, *choice);
                self.refresh_theme();
            }
            SettingsEvent::SetLaunchAtLogin(on) => {
                changed = set(&mut self.settings.launch_at_login, *on);
                self.login_note = None;
            }
            SettingsEvent::SetPoll(ms) => {
                let ms = nearest_choice(*ms);
                changed = set(&mut self.settings.poll_ms, ms);
            }
            SettingsEvent::SetShowThought(on) => {
                changed = set(&mut self.settings.show_thought, *on)
            }
            SettingsEvent::SetReduceMotion(on) => {
                changed = set(&mut self.settings.reduce_motion, *on)
            }
            SettingsEvent::SetTestKeys(on) => changed = set(&mut self.settings.test_keys, *on),
            SettingsEvent::PairToken(_) => {
                self.connection.busy = true;
                self.connection.message = None;
                self.connection.status = ConnectionStatus::Connecting;
            }
            SettingsEvent::Unpair => {
                self.connection.input.replace_text(String::new());
                self.connection.busy = false;
                self.connection.message = None;
                self.connection.status = ConnectionStatus::NotPaired;
                self.connection.via_env = false;
            }
            SettingsEvent::Retry => {
                self.connection.busy = true;
                self.connection.message = None;
                self.connection.status = ConnectionStatus::Connecting;
            }
            SettingsEvent::SetPetTab(tab) => self.pet_tab = *tab,
            SettingsEvent::BrowseChanged => {
                self.browse.query = self.browse.query_edit.text.clone();
                self.browse.refilter();
            }
            SettingsEvent::BrowseClear => {
                self.browse.query.clear();
                self.browse.query_edit.replace_text(String::new());
                self.browse.refilter();
            }
            SettingsEvent::SetBrowseKind(kind) => {
                if self.browse.kind != *kind {
                    self.browse.kind = *kind;
                    self.browse.refilter();
                }
                changed = set(&mut self.settings.browse_kind, kind.browse_kind());
            }
            SettingsEvent::SetBrowseLayout(layout) => {
                self.browse.layout = *layout;
                changed = set(&mut self.settings.browse_view, layout.view());
            }
            SettingsEvent::RefreshCatalogue
            | SettingsEvent::InstallPet(_)
            | SettingsEvent::OpenPetdex(_)
            | SettingsEvent::CheckUpdate
            | SettingsEvent::DownloadUpdate
            | SettingsEvent::RestartUpdate
            | SettingsEvent::ThumbsVisible(_) => {}
            SettingsEvent::SetScale(scale) => {
                let scale = PetScale::new(*scale);
                changed = set(&mut self.settings.pet_scale, scale);
            }
            SettingsEvent::ResetScale => {
                changed = set(&mut self.settings.pet_scale, PetScale::default());
            }
            SettingsEvent::SetFps(fps) => {
                let fps = (*fps).clamp(FPS_MIN, FPS_MAX);
                if self.current_fps() != fps {
                    self.settings.pet_fps.insert(self.fps_key.clone(), fps);
                    changed = true;
                }
            }
            SettingsEvent::ResetFps => {
                changed = self.settings.pet_fps.remove(&self.fps_key).is_some();
            }
            SettingsEvent::SetIdlePause(ms) => {
                let ms = snap_value(0.0, 10_000.0, IDLE_DELAY_STEP as f32, *ms as f32) as u32;
                changed = set(&mut self.settings.idle_delay_ms, ms);
            }
            SettingsEvent::ResetIdlePause => {
                changed = set(
                    &mut self.settings.idle_delay_ms,
                    core_settings::IDLE_DELAY_DEFAULT,
                );
            }
            SettingsEvent::SetGazeRadius(radius) => {
                let radius = (*radius).clamp(GAZE_MIN, GAZE_MAX);
                changed = set(&mut self.settings.gaze_radius, radius);
            }
            SettingsEvent::ResetGazeRadius => {
                changed = set(&mut self.settings.gaze_radius, core_settings::GAZE_DEFAULT);
            }
            SettingsEvent::PickPet(key) => {
                changed = set(&mut self.settings.pet, key.clone());
                if changed {
                    self.chosen = key.clone();
                }
            }
            SettingsEvent::RequestRemove(key) => {
                // Key alone is enough: `list_pets` lists one pet per folder name, so a Petdex pet
                // hides a Codex one with the same name. The tile keeps its source, which is what
                // the delete uses to pick the folder (#164, #165).
                self.confirm_remove = self
                    .pets
                    .iter()
                    .find(|pet| pet.key.as_deref() == Some(key.as_str()))
                    .cloned();
                self.remove_error = None;
            }
            SettingsEvent::CancelRemove => {
                self.confirm_remove = None;
                self.remove_error = None;
            }
            SettingsEvent::ConfirmRemove => {
                self.confirm_remove = None;
                self.remove_error = None;
            }
            SettingsEvent::StartKey(target) => {
                self.listening = Some(target.clone());
                self.key_notice = None;
            }
            SettingsEvent::CancelKey => self.listening = None,
            SettingsEvent::KeyCaptured(target, accelerator) => {
                changed = self.capture_key(target, accelerator);
            }
            SettingsEvent::ResetKey(target) => {
                self.listening = None;
                self.key_notice = None;
                let Some((_, default)) = default_for(target.action(), target) else {
                    return false;
                };
                let pairs = self
                    .keymap(target)
                    .entries()
                    .iter()
                    .map(|(action, key)| {
                        (
                            action.clone(),
                            if action == target.action() {
                                default.to_owned()
                            } else {
                                key.clone()
                            },
                        )
                    })
                    .collect::<Vec<_>>();
                let before = self.keymap(target).clone();
                *self.keymap_mut(target) = Keymap::with_defaults(&pairs, &Self::defaults(target));
                changed = self.keymap(target) != &before;
            }
        }
        changed
    }

    fn capture_key(&mut self, target: &KeyTarget, accelerator: &str) -> bool {
        if !core_settings::valid_accelerator(accelerator) {
            return false;
        }
        if let Some(message) =
            key_clash_message(self.keymap(target).entries(), target.action(), accelerator)
        {
            // Keep listening: the reader can press another key without starting over.
            self.key_notice = Some((target.clone(), message));
            return false;
        }
        let pairs = self
            .keymap(target)
            .entries()
            .iter()
            .map(|(action, key)| {
                (
                    action.clone(),
                    if action == target.action() {
                        accelerator.to_owned()
                    } else {
                        key.clone()
                    },
                )
            })
            .collect::<Vec<_>>();
        *self.keymap_mut(target) = Keymap::with_defaults(&pairs, &Self::defaults(target));
        self.listening = None;
        self.key_notice = None;
        true
    }
}

fn set<T: PartialEq>(slot: &mut T, value: T) -> bool {
    if *slot == value {
        false
    } else {
        *slot = value;
        true
    }
}

fn nearest_choice(ms: u32) -> u32 {
    POLL_CHOICES
        .into_iter()
        .min_by_key(|choice| choice.abs_diff(ms))
        .unwrap_or(POLL_CHOICES[0])
}

fn default_for(action: &str, target: &KeyTarget) -> Option<(&'static str, &'static str)> {
    match target {
        KeyTarget::Card(_) => DEFAULT_KEYS.iter().find(|(a, _)| *a == action).copied(),
        KeyTarget::Test(_) => DEFAULT_TEST_KEYS
            .iter()
            .find(|(a, _)| *a == action)
            .copied(),
    }
}

// ---- the search index ---------------------------------------------------------------------

pub struct RowInfo {
    pub key: &'static str,
    pub pane: Pane,
    pub label: &'static str,
    pub hint: &'static str,
}

macro_rules! info {
    ($key:expr, $pane:ident, $label:literal, $hint:literal) => {
        RowInfo {
            key: $key,
            pane: Pane::$pane,
            label: $label,
            hint: $hint,
        }
    };
}

pub const ROW_LOGIN: &str = "row-general-login";
pub const ROW_THEME: &str = "row-general-theme";
pub const ROW_REDUCE_MOTION: &str = "row-general-reduce-motion";
pub const ROW_CHOOSE_PET: &str = "row-pets-choose";
pub const ROW_FOLLOW: &str = "row-pets-follow";
pub const ROW_DISPLAY: &str = "row-pets-display";
pub const ROW_GRAVITY: &str = "row-pets-gravity";
pub const ROW_SIZE: &str = "row-pets-size";
pub const ROW_FPS: &str = "row-pets-fps";
pub const ROW_PAUSE: &str = "row-pets-pause";
pub const ROW_RADIUS: &str = "row-pets-radius";
pub const ROW_POLL: &str = "row-cards-poll";
pub const ROW_THOUGHT: &str = "row-cards-thought";
pub const ROW_CONNECTION: &str = "row-connection-status";
pub const ROW_KEY_PREV: &str = "row-keyboard-prev";
pub const ROW_KEY_NEXT: &str = "row-keyboard-next";
pub const ROW_KEY_OPEN: &str = "row-keyboard-open";
pub const ROW_KEY_SETTLE: &str = "row-keyboard-settle";
pub const ROW_TEST_KEYS: &str = "row-keyboard-test";
pub const ROW_VERSION: &str = "row-about-version";
pub const ROW_UPDATES: &str = "row-about-updates";
pub const ROW_FORMAT: &str = "row-about-format";
pub const ROW_ICONS: &str = "row-about-icons";

/// Every searchable row, in the order the panes show them.
pub const ROWS: &[RowInfo] = &[
    info!(
        ROW_LOGIN,
        General, "Launch at login", "Start the pet when you sign in to your computer."
    ),
    info!(
        ROW_THEME,
        General, "Theme", "Match system follows your computer's light or dark setting."
    ),
    info!(
        ROW_REDUCE_MOTION,
        General,
        "Reduce motion",
        "Keep the pet still and fade the cards instead of sliding them. Your computer's own reduced motion setting is respected too."
    ),
    info!(
        ROW_CHOOSE_PET,
        Pets, "Choose your pet", "Pip, or any pet installed with Petdex."
    ),
    info!(
        ROW_FOLLOW,
        Pets, "Head and eyes follow the pointer", "The pet walks to the pointer. Needs gravity."
    ),
    info!(
        ROW_DISPLAY,
        Pets, "Display", "Where the pet appears when you move between screens."
    ),
    info!(
        ROW_GRAVITY,
        Pets, "Gravity", "On, the pet walks and falls. Off, it floats."
    ),
    info!(ROW_SIZE, Pets, "Size", "How large the pet is drawn."),
    info!(
        ROW_FPS,
        Pets, "Frame rate", "Animation speed for the current pet."
    ),
    info!(
        ROW_PAUSE,
        Pets, "Animation pause", "How long an idle animation holds still."
    ),
    info!(
        ROW_RADIUS,
        Pets, "Hover radius", "How close the pointer must be for the pet to notice it."
    ),
    info!(
        ROW_POLL,
        Cards,
        "Check for finished runs every",
        "Cards appear within about a second, or as slowly as thirty."
    ),
    info!(
        ROW_THOUGHT,
        Cards, "Show agent's latest thought", "Show the latest line in place of the status word."
    ),
    info!(
        ROW_CONNECTION,
        Connection,
        "Connection",
        "Live updates from T3 Code, once a bearer session token is pasted. Pairing is optional; the database poller works without it."
    ),
    info!(
        ROW_KEY_PREV,
        Keyboard, "Previous card", "The key that moves to the older card."
    ),
    info!(
        ROW_KEY_NEXT,
        Keyboard, "Next card", "The key that moves to the newer card."
    ),
    info!(
        ROW_KEY_OPEN,
        Keyboard, "Open thread", "The key that opens the front card's thread."
    ),
    info!(
        ROW_KEY_SETTLE,
        Keyboard, "Dismiss card", "The key that removes the front card."
    ),
    info!(
        ROW_TEST_KEYS,
        Keyboard, "Enable test shortcuts", "Global shortcuts that force a status. Off by default."
    ),
    info!(ROW_VERSION, About, "Version", "The build you are running."),
    info!(
        ROW_UPDATES,
        About, "Updates", "Check for a newer release and install it."
    ),
    info!(
        ROW_FORMAT,
        About, "Pet format", "Petdex-compatible folders: pet.json and a 192 by 208 spritesheet."
    ),
    info!(ROW_ICONS, About, "Icons", "Lucide, ISC licence."),
];

pub fn row_info(key: &str) -> Option<&'static RowInfo> {
    ROWS.iter().find(|row| row.key == key)
}

fn action_row(action: &str) -> &'static str {
    match action {
        "prev" => ROW_KEY_PREV,
        "next" => ROW_KEY_NEXT,
        "open" => ROW_KEY_OPEN,
        "settle" => ROW_KEY_SETTLE,
        _ => ROW_TEST_KEYS,
    }
}

/// Every word of the query appears in the row's label, hint or section.
pub fn matches(query: &str, row: &RowInfo) -> bool {
    let haystack = format!("{} {} {}", row.label, row.hint, row.pane.label()).to_lowercase();
    query
        .split_whitespace()
        .map(str::to_lowercase)
        .filter(|word| !word.is_empty())
        .all(|word| haystack.contains(&word))
}

/// The rows the search field finds, in pane order.
pub fn search(query: &str) -> Vec<&'static RowInfo> {
    ROWS.iter().filter(|row| matches(query, row)).collect()
}

// ---- slider maths -------------------------------------------------------------------------

/// A value clamped to the range and snapped to the step.
pub fn snap_value(min: f32, max: f32, step: f32, value: f32) -> f32 {
    if !value.is_finite() {
        return min;
    }
    let clamped = value.clamp(min, max);
    if !step.is_finite() || step <= 0.0 {
        return clamped;
    }
    (min + ((clamped - min) / step).round() * step).clamp(min, max)
}

/// The value after dragging `dx` across a `width`-point track that started at `start`.
pub fn drag_value(min: f32, max: f32, step: f32, start: f32, dx: f32, width: f32) -> f32 {
    let width = width.max(1.0);
    snap_value(min, max, step, start + dx / width * (max - min))
}

/// The value at a click `x` points along a `width`-point track.
pub fn click_value(min: f32, max: f32, step: f32, x: f32, width: f32) -> f32 {
    let width = width.max(1.0);
    snap_value(
        min,
        max,
        step,
        min + (x / width).clamp(0.0, 1.0) * (max - min),
    )
}

/// The size slider works in whole percent: 50 to 200 in steps of 25.
pub fn size_percent(scale: f32) -> f32 {
    snap_value(50.0, 200.0, 25.0, scale * 100.0)
}

pub fn pause_seconds(ms: u32) -> String {
    format!("{:.1} s", ms as f32 / 1000.0)
}

// ---- the key clash ------------------------------------------------------------------------

/// The earlier action already holding `accelerator`, if another action does.
pub fn key_clash<'a>(
    entries: &'a [(String, String)],
    action: &str,
    accelerator: &str,
) -> Option<&'a str> {
    let wanted = core_settings::normalize_accelerator(accelerator);
    if wanted.is_empty() {
        return None;
    }
    entries
        .iter()
        .find(|(other, key)| other != action && core_settings::normalize_accelerator(key) == wanted)
        .map(|(other, _)| other.as_str())
}

/// What the row says when a key is already taken.
pub fn key_clash_message(
    entries: &[(String, String)],
    action: &str,
    accelerator: &str,
) -> Option<String> {
    let other = key_clash(entries, action, accelerator)?;
    let other = ACTIONS
        .iter()
        .find(|(id, _)| *id == other)
        .map_or(other, |(_, label)| label);
    Some(format!(
        "{} is already used for \"{}\". Pick another key.",
        core_settings::accelerator_label(accelerator),
        other
    ))
}

/// The accelerator a Rune key event spells, or `None` for a modifier alone.
pub fn accelerator_from_key_event(event: &KeyEvent) -> Option<String> {
    let key = match &event.key {
        Key::Text(text) if text == " " => "Space".to_owned(),
        Key::Text(text) if text.chars().count() == 1 => text.clone(),
        Key::Command(c) => c.to_string(),
        Key::Enter => "Enter".to_owned(),
        Key::Backspace => "Backspace".to_owned(),
        Key::Delete => "Delete".to_owned(),
        Key::Left => "Left".to_owned(),
        Key::Right => "Right".to_owned(),
        Key::Up => "Up".to_owned(),
        Key::Down => "Down".to_owned(),
        Key::Home => "Home".to_owned(),
        Key::End => "End".to_owned(),
        Key::PageUp => "PageUp".to_owned(),
        Key::PageDown => "PageDown".to_owned(),
        Key::Insert => "Insert".to_owned(),
        Key::PrintScreen => "PrintScreen".to_owned(),
        Key::Escape => "Escape".to_owned(),
        Key::Tab => "Tab".to_owned(),
        Key::Function(n) => format!("F{n}"),
        _ => return None,
    };
    let mut parts = Vec::new();
    if event.mods.ctrl {
        parts.push("Control");
    }
    if event.mods.alt {
        parts.push("Alt");
    }
    if event.mods.shift {
        parts.push("Shift");
    }
    if event.mods.logo {
        parts.push("Super");
    }
    parts.push(&key);
    let accelerator = parts.join("+");
    core_settings::valid_accelerator(&accelerator).then_some(accelerator)
}

// ---- the view -----------------------------------------------------------------------------

type Sink<S> = fn(&mut S, SettingsEvent);

/// The whole settings window. `width` and `height` are the content size in points, so the Browse
/// tab can fill whatever the reader resized it to. `edit_search`, `edit_browse` and
/// `edit_connection` are the lenses from the app's state to the text fields' models.
pub fn view<S: 'static>(
    s: &SettingsUi,
    width: f32,
    height: f32,
    on: Sink<S>,
    edit_search: fn(&mut S) -> &mut TextEdit,
    edit_browse: fn(&mut S) -> &mut TextEdit,
    edit_connection: fn(&mut S) -> &mut TextEdit,
) -> El {
    let t = &s.theme;
    let mut root = row()
        .key("settings")
        .w_full()
        .h_full()
        .fill(t.background)
        .child(sidebar(s, on, edit_search))
        .child(panes(s, width, height, on, edit_browse, edit_connection));
    if s.confirm_remove.is_some() {
        root = root.child(remove_dialog(s, on));
    }
    root
}

fn sidebar<S: 'static>(s: &SettingsUi, on: Sink<S>, edit: fn(&mut S) -> &mut TextEdit) -> El {
    let t = &s.theme;
    let searching = !s.query.trim().is_empty();
    let side = col()
        .key("settings-side")
        .w(SETTINGS_SIDEBAR)
        .h_full()
        .min_h(0.0)
        .padding(8.0)
        .gap(8.0)
        .fill(t.sidebar)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.sidebar_border)
        .child(search_field(s, on, edit));
    if searching {
        side.child(search_results(s, on))
    } else {
        let mut list = col().key("settings-nav").gap(4.0);
        for pane in [
            Pane::General,
            Pane::Pets,
            Pane::Cards,
            Pane::Connection,
            Pane::Keyboard,
        ] {
            list = list.child(nav_item(t, pane, s.pane == pane, on));
        }
        side.child(list).child(el().grow(1.0)).child(nav_item(
            t,
            Pane::About,
            s.pane == Pane::About,
            on,
        ))
    }
}

fn search_field<S: 'static>(s: &SettingsUi, on: Sink<S>, edit: fn(&mut S) -> &mut TextEdit) -> El {
    let t = &s.theme;
    let has_text = !s.query.is_empty();
    let empty = s.query.is_empty();
    let field = text_input(&s.query_edit, BODY)
        .key(SEARCH_KEY)
        .single_line()
        .label("Search settings")
        .placeholder("Search", t.sidebar_muted_foreground)
        .caret(t.sidebar_foreground, t.primary.alpha(0.22))
        .grow(1.0)
        .min_w(0.0)
        .on_edit(edit_access(edit))
        .on_input_change(move |state: &mut S, tx: &mut Tx| {
            on(state, SettingsEvent::QueryChanged);
            tx.instant();
        })
        .on_input_key(move |state: &mut S, event, tx: &mut Tx| {
            if event.key == Key::Escape && !empty {
                on(state, SettingsEvent::ClearQuery);
                tx.instant();
                true
            } else {
                false
            }
        });
    let mut bar = row()
        .h(SETTINGS_NAV)
        .w_full()
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(t.control_surface)
        .child(icon(&icons::SEARCH, 16.0).color(t.sidebar_muted_foreground))
        .child(field);
    if has_text {
        bar = bar.child(
            round_icon(t, &icons::X, "Clear search", t.sidebar_muted_foreground).on_press_tx::<S>(
                move |state, tx| {
                    on(state, SettingsEvent::ClearQuery);
                    tx.focus(SEARCH_KEY, true);
                    tx.instant();
                },
            ),
        );
    } else {
        bar = bar.child(text("/").font(SMALL).color(t.sidebar_muted_foreground));
    }
    bar
}

fn nav_item<S: 'static>(t: &ThemeTokens, pane: Pane, selected: bool, on: Sink<S>) -> El {
    let mut item = row()
        .key(format!("settings-nav-{}", pane.key()))
        .h(SETTINGS_NAV)
        .w_full()
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .role("tab")
        .label(pane.label());
    item = if selected {
        item.fill(t.sidebar_row_selected)
            .border(1.0, t.border_strong)
    } else {
        item.hover_fill(t.sidebar_row_hover)
    };
    item.on_press_tx::<S>(move |state, tx| {
        on(state, SettingsEvent::Pane(pane));
        tx.instant();
    })
    .child(icon(pane.icon(), 16.0).color(if selected {
        t.sidebar_foreground
    } else {
        t.sidebar_muted_foreground
    }))
    .child(
        text(pane.label())
            .font(if selected { NAV_ON } else { NAV })
            .color(t.sidebar_foreground),
    )
}

fn search_results<S: 'static>(s: &SettingsUi, on: Sink<S>) -> El {
    let t = &s.theme;
    let hits = search(&s.query);
    let mut list = col().key("settings-results").gap(4.0).pt(4.0);
    if hits.is_empty() {
        return list.child(
            text("No settings match")
                .font(HINT)
                .color(t.sidebar_muted_foreground)
                .py(16.0)
                .px(8.0),
        );
    }
    for hit in hits {
        let key = hit.key;
        let pane = hit.pane;
        let item = row()
            .key(format!("settings-result-{key}"))
            .w_full()
            .min_h(40.0)
            .px(8.0)
            .py(6.0)
            .gap(8.0)
            .items_start()
            .radius(6.0)
            .role("option")
            .label(hit.label)
            .hover_fill(t.sidebar_row_hover)
            .on_press_tx::<S>(move |state, tx| {
                on(state, SettingsEvent::ShowRow(pane, key));
                tx.scroll_into_view(key);
                tx.instant();
            })
            .child(icon(pane.icon(), 16.0).color(t.sidebar_muted_foreground))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .child(
                        text(hit.label)
                            .font(LABEL)
                            .color(t.sidebar_foreground)
                            .truncate(),
                    )
                    .child(
                        text(pane.label())
                            .font(SMALL)
                            .color(t.sidebar_muted_foreground),
                    ),
            );
        list = list.child(item);
    }
    list
}

fn panes<S: 'static>(
    s: &SettingsUi,
    width: f32,
    height: f32,
    on: Sink<S>,
    edit_browse: fn(&mut S) -> &mut TextEdit,
    edit_connection: fn(&mut S) -> &mut TextEdit,
) -> El {
    let content = match s.pane {
        Pane::General => general(s, on),
        Pane::Pets => pets(s, width, height, on, edit_browse),
        Pane::Cards => cards(s, on),
        Pane::Connection => connection(s, on, edit_connection),
        Pane::Keyboard => keyboard(s, on),
        Pane::About => about(s, on),
    };
    col()
        .key(PANES_KEY)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .padding(24.0)
        .gap(12.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_edge_fade(24.0)
        .child(content)
}

// ---- General ------------------------------------------------------------------------------

fn general<S: 'static>(s: &SettingsUi, on: Sink<S>) -> El {
    let t = &s.theme;
    let login_on = s.settings.launch_at_login;
    let mut login_switch = switch(t, login_on, true, "Launch at login");
    login_switch = login_switch
        .on_press_tx::<S>(move |state, _| on(state, SettingsEvent::SetLaunchAtLogin(!login_on)));
    let login = row_base(s, ROW_LOGIN, Some(login_switch));
    let theme = row_base(
        s,
        ROW_THEME,
        Some(segmented(
            t,
            &ThemeChoice::ALL.map(|choice| {
                (
                    theme_label(choice),
                    s.settings.theme == choice,
                    SettingsEvent::SetTheme(choice),
                )
            }),
            on,
        )),
    );
    let reduce_on = s.settings.reduce_motion;
    let reduce_motion = row_base(
        s,
        ROW_REDUCE_MOTION,
        Some(
            switch(t, reduce_on, true, "Reduce motion").on_press_tx::<S>(move |state, _| {
                on(state, SettingsEvent::SetReduceMotion(!reduce_on))
            }),
        ),
    );
    let mut groups = vec![group(t, vec![login, theme, reduce_motion])];
    if let Some(note) = &s.login_note {
        groups.push(
            text(note.clone())
                .font(SMALL)
                .color(t.muted_foreground)
                .max_w(420.0)
                .wrap(),
        );
    }
    section(t, Pane::General.label(), groups)
}

fn theme_label(choice: ThemeChoice) -> &'static str {
    match choice {
        ThemeChoice::Auto => "Match system",
        ThemeChoice::Light => "Light",
        ThemeChoice::Dark => "Dark",
    }
}

// The switch handlers need the current value; the view passes the wanted value directly.
fn switch(t: &ThemeTokens, on: bool, enabled: bool, label: &str) -> El {
    let mut control = el()
        .w(34.0)
        .h(20.0)
        .radius(RADIUS_PILL)
        .fill(if on { t.primary } else { t.switch_off })
        .role("switch")
        .label(label.to_owned())
        .checked(on)
        .disabled(!enabled);
    if enabled {
        control = control.cursor(Cursor::Pointer);
    }
    control.child(
        el().absolute(if on { 16.0 } else { 2.0 }, 2.0)
            .size(16.0, 16.0)
            .radius(RADIUS_PILL)
            .fill(Color::WHITE),
    )
}

// ---- Pets ---------------------------------------------------------------------------------

fn pets<S: 'static>(
    s: &SettingsUi,
    width: f32,
    height: f32,
    on: Sink<S>,
    edit_browse: fn(&mut S) -> &mut TextEdit,
) -> El {
    let t = &s.theme;
    let tabs = segmented(
        t,
        &[
            (
                PetTab::Installed.label(),
                s.pet_tab == PetTab::Installed,
                SettingsEvent::SetPetTab(PetTab::Installed),
            ),
            (
                PetTab::Browse.label(),
                s.pet_tab == PetTab::Browse,
                SettingsEvent::SetPetTab(PetTab::Browse),
            ),
        ],
        on,
    );
    let mut rows = vec![tabs];
    if s.pet_tab == PetTab::Browse {
        rows.push(browse(s, width, height, on, edit_browse));
        return section(t, Pane::Pets.label(), rows);
    }

    let picker = pet_picker(s, width, on);
    let follow_enabled = s.settings.gravity;
    let follow_on = s.settings.follow;
    let mut follow = switch(
        t,
        follow_on,
        follow_enabled,
        "Head and eyes follow the pointer",
    );
    if follow_enabled {
        follow = follow
            .on_press_tx::<S>(move |state, _| on(state, SettingsEvent::SetFollow(!follow_on)));
    }
    let follow_hint = if follow_enabled {
        Some("The pet walks to the pointer.")
    } else {
        Some("Needs gravity.")
    };
    let follow_row = row_with_hint(s, ROW_FOLLOW, follow_hint, Some(follow));
    let gravity_on = s.settings.gravity;
    let gravity = row_base(
        s,
        ROW_GRAVITY,
        Some(
            switch(t, gravity_on, true, "Gravity").on_press_tx::<S>(move |state, _| {
                on(state, SettingsEvent::SetGravity(!gravity_on))
            }),
        ),
    );
    let display = row_base(
        s,
        ROW_DISPLAY,
        Some(segmented(
            t,
            &DisplayMode::ALL.map(|mode| {
                (
                    display_label(mode),
                    s.settings.display == mode,
                    SettingsEvent::SetDisplay(mode),
                )
            }),
            on,
        )),
    );
    let size = row_base(s, ROW_SIZE, Some(size_slider(s, on)));
    let fps = row_base(s, ROW_FPS, Some(fps_slider(s, on)));
    let pause = row_base(s, ROW_PAUSE, Some(pause_slider(s, on)));
    let radius = row_base(s, ROW_RADIUS, Some(radius_slider(s, on)));

    rows.extend([
        picker,
        group(t, vec![follow_row, display, gravity]),
        group(t, vec![size, fps, pause, radius]),
    ]);
    section(t, Pane::Pets.label(), rows)
}

/// The Browse tab: a Petdex-wide search, kind filter, and an install button per tile. The list is
/// virtualised because the catalogue holds thousands of pets, and it takes the window's size so a
/// wide window gets more columns and a tall one more rows.
fn browse<S: 'static>(
    s: &SettingsUi,
    width: f32,
    height: f32,
    on: Sink<S>,
    edit: fn(&mut S) -> &mut TextEdit,
) -> El {
    let t = &s.theme;
    let b = &s.browse;
    let empty = b.query.is_empty();
    let field = text_input(&b.query_edit, BODY)
        .key(BROWSE_KEY)
        .single_line()
        .label("Search Petdex")
        .placeholder("Search by name or creator", t.muted_foreground)
        .caret(t.foreground, t.primary.alpha(0.22))
        .grow(1.0)
        .min_w(0.0)
        .on_edit(edit_access(edit))
        .on_input_change(move |state: &mut S, tx: &mut Tx| {
            on(state, SettingsEvent::BrowseChanged);
            tx.instant();
        })
        .on_input_key(move |state: &mut S, event, tx: &mut Tx| {
            if event.key == Key::Escape && !empty {
                on(state, SettingsEvent::BrowseClear);
                tx.instant();
                true
            } else {
                false
            }
        });
    let mut search = row()
        .h(SETTINGS_NAV)
        .grow(1.0)
        .min_w(0.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(t.control_surface)
        .child(icon(&icons::SEARCH, 16.0).color(t.muted_foreground))
        .child(field);
    if !b.query.is_empty() {
        search = search.child(
            round_icon(t, &icons::X, "Clear search", t.muted_foreground).on_press_tx::<S>(
                move |state, tx| {
                    on(state, SettingsEvent::BrowseClear);
                    tx.focus(BROWSE_KEY, true);
                    tx.instant();
                },
            ),
        );
    }
    let mut refresh = el()
        .h(26.0)
        .px(10.0)
        .center()
        .radius(6.0)
        .role("button")
        .label("Refresh the Petdex catalogue")
        .fill(t.control_surface)
        .hover_fill(t.control_surface_hover)
        .child(text("Refresh").font(VALUE).color(t.foreground));
    if !b.loading {
        refresh = refresh.on_press_tx::<S>(move |state, tx| {
            on(state, SettingsEvent::RefreshCatalogue);
            tx.instant();
        });
    }
    let top = row().w_full().gap(8.0).child(search).child(refresh);
    let kinds = segmented(
        t,
        &PetKind::ALL.map(|kind| {
            (
                kind.label(),
                b.kind == kind,
                SettingsEvent::SetBrowseKind(kind),
            )
        }),
        on,
    );
    let layouts = segmented(
        t,
        &BrowseLayout::ALL.map(|layout| {
            (
                layout.label(),
                b.layout == layout,
                SettingsEvent::SetBrowseLayout(layout),
            )
        }),
        on,
    );
    let filters = row()
        .w_full()
        .gap(8.0)
        .child(kinds)
        .child(el().grow(1.0))
        .child(layouts);

    let status = if let Some(error) = &b.error {
        text(format!("Could not load the catalogue: {error}")).color(t.error_foreground)
    } else if b.loading {
        text("Loading the Petdex catalogue…").color(t.muted_foreground)
    } else if b.pets.is_empty() {
        text("Press Refresh to load the Petdex catalogue.").color(t.muted_foreground)
    } else if b.filtered.is_empty() {
        text("No pets match that search.").color(t.muted_foreground)
    } else if let Some(notice) = &b.notice {
        text(notice.clone()).color(t.primary)
    } else {
        text(format!("{} of {} pets", b.filtered.len(), b.pets.len())).color(t.muted_foreground)
    };

    let columns = gallery_columns(width);
    let list_h = browse_list_height(height);
    let list = match b.layout {
        BrowseLayout::Gallery => browse_gallery(s, on, columns, list_h),
        BrowseLayout::List => browse_list(s, on, list_h),
    };

    col()
        .key("settings-browse")
        .w_full()
        .gap(10.0)
        .child(top)
        .child(filters)
        .child(status.font(HINT))
        .child(list)
}

/// The dense Browse list: one virtualised row per pet.
fn browse_list<S: 'static>(s: &SettingsUi, on: Sink<S>, list_h: f32) -> El {
    let t = &s.theme;
    let b = &s.browse;
    let installed = s
        .pets
        .iter()
        .filter_map(|pet| pet.key.clone())
        .collect::<Vec<_>>();
    let chosen = s.chosen.clone();
    let installing = b.installing.clone();
    let pets = b.pets.clone();
    let filtered = b.filtered.clone();
    let key_pets = pets.clone();
    let key_filtered = filtered.clone();
    let seen_pets = pets.clone();
    let seen_filtered = filtered.clone();
    let thumbs = b.thumbs.clone();
    let theme = *t;
    let rows = col()
        .key("settings-browse-rows")
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            filtered.len(),
            BROWSE_ROW_H,
            move |_: &S, index| {
                format!("settings-browse-{}", key_pets[key_filtered[index]].slug).into()
            },
            move |_: &S, index| {
                let pet = &pets[filtered[index]];
                browse_row(
                    &theme,
                    pet,
                    thumbs.get(&pet.slug),
                    &installed,
                    chosen.as_deref(),
                    installing.as_deref(),
                    on,
                )
            },
        )
        .on_visible_rows(move |state: &mut S, range: std::ops::Range<usize>| {
            let mut slugs = Vec::new();
            for index in range {
                if let Some(pet) = seen_filtered
                    .get(index)
                    .and_then(|index| seen_pets.get(*index))
                {
                    slugs.push(pet.slug.clone());
                }
            }
            if !slugs.is_empty() {
                on(state, SettingsEvent::ThumbsVisible(slugs));
            }
            false
        });
    col()
        .key("settings-browse-list")
        .w_full()
        .h(list_h)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(rows)
}

/// How many tiles a row holds: as many 170pt tiles as the pane fits, between two and eight.
fn gallery_columns(window_width: f32) -> usize {
    let content = (window_width - SETTINGS_SIDEBAR - 48.0).max(240.0);
    ((content / GALLERY_TILE_TARGET_W).floor() as usize).clamp(GALLERY_MIN_COLS, GALLERY_MAX_COLS)
}

/// The Browse viewport's height: the window less the header, search, filters and status.
fn browse_list_height(window_height: f32) -> f32 {
    (window_height - 250.0).clamp(BROWSE_LIST_MIN_H, BROWSE_LIST_MAX_H)
}

/// The number of gallery rows: `columns` pets per row, with a short last row kept.
fn gallery_rows(len: usize, columns: usize) -> usize {
    len.div_ceil(columns.max(1))
}

/// The slugs a gallery row shows: up to `columns`, clipped at the end of the catalogue.
fn gallery_row_slugs(
    pets: &[CataloguePet],
    filtered: &[usize],
    row_index: usize,
    columns: usize,
) -> Vec<String> {
    filtered
        .iter()
        .skip(row_index * columns)
        .take(columns)
        .filter_map(|index| pets.get(*index))
        .map(|pet| pet.slug.clone())
        .collect()
}

/// The virtualised gallery: `columns` tiles per row, the row mapping to that many thumbnails.
fn browse_gallery<S: 'static>(s: &SettingsUi, on: Sink<S>, columns: usize, list_h: f32) -> El {
    let b = &s.browse;
    let installed = s
        .pets
        .iter()
        .filter_map(|pet| pet.key.clone())
        .collect::<Vec<_>>();
    let chosen = s.chosen.clone();
    let installing = b.installing.clone();
    let pets = b.pets.clone();
    let filtered = b.filtered.clone();
    let key_pets = pets.clone();
    let key_filtered = filtered.clone();
    let seen_pets = pets.clone();
    let seen_filtered = filtered.clone();
    let thumbs = b.thumbs.clone();
    let theme = s.theme;
    let rows = col()
        .key("settings-browse-grid")
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            gallery_rows(filtered.len(), columns),
            GALLERY_ROW_H,
            move |_: &S, row| {
                key_filtered
                    .get(row * columns)
                    .and_then(|index| key_pets.get(*index))
                    .map_or_else(
                        || format!("settings-browse-row-{row}"),
                        |pet| format!("settings-browse-row-{}", pet.slug),
                    )
                    .into()
            },
            move |_: &S, row| {
                gallery_row(
                    &theme,
                    row,
                    columns,
                    &pets,
                    &filtered,
                    &thumbs,
                    &installed,
                    chosen.as_deref(),
                    installing.as_deref(),
                    on,
                )
            },
        )
        .on_visible_rows(move |state: &mut S, range: std::ops::Range<usize>| {
            let mut slugs = Vec::new();
            for row in range {
                slugs.extend(gallery_row_slugs(&seen_pets, &seen_filtered, row, columns));
            }
            if !slugs.is_empty() {
                on(state, SettingsEvent::ThumbsVisible(slugs));
            }
            false
        });
    col()
        .key("settings-browse-gallery")
        .w_full()
        .h(list_h)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(rows)
}

/// One gallery row: `columns` tiles, with empty slots keeping the widths equal on the last row.
#[allow(clippy::too_many_arguments)] // one row is one tile's worth of state
fn gallery_row<S: 'static>(
    t: &ThemeTokens,
    row_index: usize,
    columns: usize,
    pets: &[CataloguePet],
    filtered: &[usize],
    thumbs: &HashMap<String, Pixels>,
    installed: &[String],
    chosen: Option<&str>,
    installing: Option<&str>,
    on: Sink<S>,
) -> El {
    let mut line = row()
        .w_full()
        .h(GALLERY_ROW_H)
        .gap(GALLERY_GAP)
        .items_start();
    for slot in 0..columns {
        let pet = filtered
            .get(row_index * columns + slot)
            .and_then(|index| pets.get(*index));
        line = match pet {
            Some(pet) => line.child(gallery_tile(
                t,
                pet,
                thumbs.get(&pet.slug),
                installed,
                chosen,
                installing,
                on,
            )),
            None => line.child(el().grow(1.0).min_w(0.0)),
        };
    }
    line
}

fn gallery_tile<S: 'static>(
    t: &ThemeTokens,
    pet: &CataloguePet,
    thumb: Option<&Pixels>,
    installed: &[String],
    chosen: Option<&str>,
    installing: Option<&str>,
    on: Sink<S>,
) -> El {
    let is_installed = installed.iter().any(|key| key == &pet.slug);
    let is_chosen = chosen == Some(pet.slug.as_str());
    let slug = pet.slug.clone();
    let name = pet.name.clone();
    let image = match thumb {
        Some(pixels) => el()
            .size(GALLERY_THUMB, GALLERY_THUMB)
            .radius(8.0)
            .pixels(pixels)
            .image_filter(rune::ImageFilter::Linear),
        None => el()
            .size(GALLERY_THUMB, GALLERY_THUMB)
            .radius(8.0)
            .fill(t.control_surface),
    };
    let mut controls = row().w_full().gap(6.0).center_y();
    if installing == Some(pet.slug.as_str()) {
        controls = controls.child(
            text("Installing…")
                .font(SMALL)
                .color(t.muted_foreground)
                .truncate(),
        );
    } else if is_installed {
        let label = if is_chosen { "In use" } else { "Use" };
        let mut button = el()
            .h(24.0)
            .px(10.0)
            .center()
            .radius(6.0)
            .role("button")
            .label(label)
            .fill(t.control_surface)
            .child(text(label).font(SMALL).color(t.foreground));
        if !is_chosen {
            button =
                button
                    .hover_fill(t.control_surface_hover)
                    .on_press_tx::<S>(move |state, tx| {
                        on(state, SettingsEvent::PickPet(Some(slug.clone())));
                        tx.instant();
                    });
        }
        controls = controls.child(button);
    } else {
        controls = controls.child(
            el().h(24.0)
                .px(10.0)
                .center()
                .radius(6.0)
                .role("button")
                .label(format!("Install {name}"))
                .fill(t.control_surface)
                .hover_fill(t.control_surface_hover)
                .on_press_tx::<S>(move |state, tx| {
                    on(state, SettingsEvent::InstallPet(slug.clone()));
                    tx.instant();
                })
                .child(text("Install").font(SMALL).color(t.foreground)),
        );
    }
    if petdex::pet_page_url(&pet.slug).is_some() {
        let slug = pet.slug.clone();
        controls = controls.child(
            round_icon(
                t,
                &icons::EXTERNAL_LINK,
                "Open on Petdex",
                t.muted_foreground,
            )
            .on_press_tx::<S>(move |state, tx| {
                on(state, SettingsEvent::OpenPetdex(slug.clone()));
                tx.instant();
            }),
        );
    }
    let by = if pet.by.is_empty() {
        "Petdex".to_owned()
    } else {
        pet.by.clone()
    };
    col()
        .key(format!("settings-browse-{}", pet.slug))
        .grow(1.0)
        .min_w(0.0)
        .h(GALLERY_TILE_H)
        .padding(8.0)
        .gap(4.0)
        .radius(8.0)
        .border(1.0, t.border)
        .fill(t.popover)
        .hover_fill(t.control_surface_hover)
        .role("group")
        .label(name.clone())
        .child(row().w_full().justify_center().child(image))
        .child(text(name).font(LABEL).color(t.foreground).truncate())
        .child(
            text(format!("{by} · {}", pet.kind))
                .font(SMALL)
                .color(t.muted_foreground)
                .truncate(),
        )
        .child(el().grow(1.0))
        .child(controls)
}

fn browse_row<S: 'static>(
    t: &ThemeTokens,
    pet: &CataloguePet,
    thumb: Option<&Pixels>,
    installed: &[String],
    chosen: Option<&str>,
    installing: Option<&str>,
    on: Sink<S>,
) -> El {
    let is_installed = installed.iter().any(|key| key == &pet.slug);
    let is_chosen = chosen == Some(pet.slug.as_str());
    let slug = pet.slug.clone();
    let image = match thumb {
        Some(pixels) => el()
            .size(BROWSE_THUMB, BROWSE_THUMB)
            .radius(6.0)
            .pixels(pixels)
            .image_filter(rune::ImageFilter::Linear),
        None => el()
            .size(BROWSE_THUMB, BROWSE_THUMB)
            .radius(6.0)
            .fill(t.control_surface),
    };
    let mut line = row()
        .key(format!("settings-browse-{}", pet.slug))
        .h(BROWSE_ROW_H)
        .w_full()
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .hover_fill(t.control_surface_hover)
        .child(image)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(pet.name.clone())
                        .font(LABEL)
                        .color(t.foreground)
                        .truncate(),
                )
                .child(
                    text(format!(
                        "{} · {}",
                        if pet.by.is_empty() {
                            "Petdex"
                        } else {
                            pet.by.as_str()
                        },
                        pet.kind
                    ))
                    .font(SMALL)
                    .color(t.muted_foreground)
                    .truncate(),
                ),
        );

    if installing == Some(pet.slug.as_str()) {
        line = line.child(
            text("Installing…")
                .font(SMALL)
                .color(t.muted_foreground)
                .pr(8.0),
        );
    } else if is_installed {
        let label = if is_chosen { "In use" } else { "Use" };
        let mut button = el()
            .h(24.0)
            .px(10.0)
            .center()
            .radius(6.0)
            .role("button")
            .label(label)
            .fill(t.control_surface)
            .child(text(label).font(SMALL).color(t.foreground));
        if !is_chosen {
            button =
                button
                    .hover_fill(t.control_surface_hover)
                    .on_press_tx::<S>(move |state, tx| {
                        on(state, SettingsEvent::PickPet(Some(slug.clone())));
                        tx.instant();
                    });
        }
        line = line.child(button);
    } else {
        let button = el()
            .h(24.0)
            .px(10.0)
            .center()
            .radius(6.0)
            .role("button")
            .label(format!("Install {}", pet.name))
            .fill(t.control_surface)
            .hover_fill(t.control_surface_hover)
            .on_press_tx::<S>(move |state, tx| {
                on(state, SettingsEvent::InstallPet(slug.clone()));
                tx.instant();
            })
            .child(text("Install").font(SMALL).color(t.foreground));
        line = line.child(button);
    }

    if petdex::pet_page_url(&pet.slug).is_some() {
        let slug = pet.slug.clone();
        line = line.child(
            round_icon(
                t,
                &icons::EXTERNAL_LINK,
                "Open on Petdex",
                t.muted_foreground,
            )
            .on_press_tx::<S>(move |state, tx| {
                on(state, SettingsEvent::OpenPetdex(slug.clone()));
                tx.instant();
            }),
        );
    }
    line
}

fn display_label(mode: DisplayMode) -> &'static str {
    match mode {
        DisplayMode::Cursor => "Cursor",
        DisplayMode::Window => "Active window",
        DisplayMode::Never => "Never",
    }
}

fn pet_picker<S: 'static>(s: &SettingsUi, width: f32, on: Sink<S>) -> El {
    let t = &s.theme;
    let info = row_info(ROW_CHOOSE_PET);
    let hint = info.map_or("", |row| row.hint);
    let columns = pet_columns(width);
    let mut grid = col().w_full().padding(12.0).gap(PET_TILE_GAP);
    let mut line = row().w_full().gap(PET_TILE_GAP).items_start();
    for (i, pet) in s.pets.iter().enumerate() {
        if i > 0 && i % columns == 0 {
            grid = grid.child(line);
            line = row().w_full().gap(PET_TILE_GAP).items_start();
        }
        line = line.child(pet_tile(
            t,
            pet,
            s.pet_thumbs
                .get(pet.key.as_deref().unwrap_or(PIP_THUMB_KEY)),
            s.chosen.as_deref(),
            on,
        ));
    }
    if !s.pets.is_empty() {
        grid = grid.child(line);
    }
    let mut picker = col()
        .key(ROW_CHOOSE_PET)
        .w_full()
        .gap(2.0)
        .child(
            col()
                .w_full()
                .px(8.0)
                .pt(10.0)
                .gap(2.0)
                .child(
                    text(info.map_or("Choose your pet", |row| row.label))
                        .font(LABEL)
                        .color(t.foreground),
                )
                .child(text(hint).font(HINT).color(t.muted_foreground).wrap()),
        )
        .child(grid);
    if s.highlight == Some(ROW_CHOOSE_PET) {
        picker = picker.border(2.0, t.primary).radius(8.0);
    }
    group_surface(t, picker)
}

/// The part of a tile's element keys that names its pet. Pip's own tile has no folder key and is
/// "pip"; an installed folder that is also called "pip" gets its own name, so two tiles never share
/// a key.
fn tile_name(pet: &PetTile) -> &str {
    match pet.key.as_deref() {
        None => "pip",
        Some("pip") => "pip-installed",
        Some(folder) => folder,
    }
}

/// How many compact tiles a row holds: as many 104pt tiles and 8pt gaps as the picker's inner
/// width fits, never fewer than one.
fn pet_columns(window_width: f32) -> usize {
    // The window less the sidebar and the panes' 24pt padding, then the picker grid's own 12pt.
    let available = (window_width - SETTINGS_SIDEBAR - 48.0 - 24.0).max(0.0);
    let fit = ((available + PET_TILE_GAP) / (PET_TILE_W + PET_TILE_GAP)).floor();
    (fit as usize).max(1)
}

fn pet_tile<S: 'static>(
    t: &ThemeTokens,
    pet: &PetTile,
    thumb: Option<&Pixels>,
    chosen: Option<&str>,
    on: Sink<S>,
) -> El {
    let selected = pet.key.as_deref() == chosen;
    let key = pet.key.clone();
    let name = tile_name(pet);
    // Where it comes from is said in words for a screen reader, since the mark is decorative.
    let label = if pet.source == PetSource::BuiltIn {
        format!("Use {}", pet.name)
    } else {
        format!("Use {}, {}", pet.name, pet.source.label())
    };
    let art = match thumb {
        // Decorative: the tile's label already names the pet.
        Some(pixels) => el()
            .key(format!("settings-pet-thumb-{name}"))
            .size(PET_THUMB, PET_THUMB)
            .radius(6.0)
            .pixels(pixels)
            .image_filter(rune::ImageFilter::Linear),
        None => el()
            .key(format!("settings-pet-paw-{name}"))
            .size(PET_THUMB, PET_THUMB)
            .center()
            .child(icon(&icons::PAW_PRINT, 24.0).color(if selected {
                t.primary
            } else {
                t.muted_foreground
            })),
    };
    let mut tile = col()
        .key(format!("settings-pet-{name}"))
        .w(PET_TILE_W)
        .h(PET_TILE_H)
        .padding(8.0)
        .gap(4.0)
        .radius(8.0)
        .role("button")
        .label(label)
        .checked(selected);
    tile = if selected {
        tile.fill(t.chip_active).border(1.0, t.primary)
    } else {
        tile.fill(t.control_surface)
            .border(1.0, t.border)
            .hover_fill(t.control_surface_hover)
    };
    let mut line = row().w_full().gap(4.0).justify_center().center_y();
    match pet.source {
        PetSource::BuiltIn => {}
        // Petdex's mark carries its own colours, so it is drawn as provided.
        PetSource::Petdex => {
            line = line.child(icon(&icons::PETDEX_MARK, PET_MARK));
        }
        // OpenAI's Blossom carries about half its box as clear space, so it is drawn larger and
        // pulled back in with negative margins, filled with the tile's text colour.
        PetSource::Codex => {
            line = line.child(
                icon(&icons::OPENAI_BLOSSOM, PET_MARK_CODEX)
                    .mx(-5.0)
                    .my(-5.0)
                    .color(t.foreground),
            );
        }
    }
    line = line.child(
        text(pet.name.clone())
            .font(LABEL)
            .color(t.foreground)
            .min_w(0.0)
            .max_w(PET_NAME_W)
            .truncate(),
    );
    let tile = tile
        .on_press_tx::<S>(move |state, _| {
            on(state, SettingsEvent::PickPet(key.clone()));
        })
        .child(row().w_full().justify_center().child(art))
        // The thumbnail sits at the top and the name at the bottom of the tile, as the Electron
        // tile did, with the leftover height between them.
        .child(el().grow(1.0))
        .child(line);
    // The tile is a radio button, so it may hold no button of its own: the cross is its sibling,
    // under a wrapper that positions it in the tile's top-right corner (#164, #220).
    let mut item = col().w(PET_TILE_W).h(PET_TILE_H).child(tile);
    if pet.removable() {
        let remove = pet.key.clone().unwrap_or_default();
        item = item.child(
            el().key(format!("settings-pet-remove-{name}"))
                .absolute(
                    PET_TILE_W - PET_REMOVE_BTN - PET_REMOVE_INSET,
                    PET_REMOVE_INSET,
                )
                .size(PET_REMOVE_BTN, PET_REMOVE_BTN)
                .radius(6.0)
                .center()
                .role("button")
                .label(format!("Remove {}", pet.name))
                .hover_fill(t.control_surface_hover)
                .on_press_tx::<S>(move |state, tx| {
                    on(state, SettingsEvent::RequestRemove(remove.clone()));
                    tx.instant();
                })
                .child(icon(&icons::X, 13.0).color(t.muted_foreground)),
        );
    }
    item
}

fn size_slider<S: 'static>(s: &SettingsUi, on: Sink<S>) -> El {
    let pct = s.settings.pet_scale.percent() as f32;
    slider(
        &s.theme,
        "settings-slider-size",
        pct,
        50.0,
        200.0,
        25.0,
        format!("{}%", s.settings.pet_scale.percent()),
        s.settings.pet_scale != PetScale::default(),
        ev_scale,
        SettingsEvent::ResetScale,
        on,
    )
}

fn ev_scale(value: f32) -> SettingsEvent {
    SettingsEvent::SetScale(value / 100.0)
}

fn fps_slider<S: 'static>(s: &SettingsUi, on: Sink<S>) -> El {
    let fps = s.current_fps();
    slider(
        &s.theme,
        "settings-slider-fps",
        fps as f32,
        1.0,
        30.0,
        1.0,
        format!("{fps} fps"),
        fps != s.fps_default.clamp(FPS_MIN, FPS_MAX),
        ev_fps,
        SettingsEvent::ResetFps,
        on,
    )
}

fn ev_fps(value: f32) -> SettingsEvent {
    SettingsEvent::SetFps(value.round() as u32)
}

fn pause_slider<S: 'static>(s: &SettingsUi, on: Sink<S>) -> El {
    let ms = s.settings.idle_delay_ms;
    slider(
        &s.theme,
        "settings-slider-pause",
        ms as f32,
        0.0,
        10_000.0,
        IDLE_DELAY_STEP as f32,
        pause_seconds(ms),
        ms != core_settings::IDLE_DELAY_DEFAULT,
        ev_pause,
        SettingsEvent::ResetIdlePause,
        on,
    )
}

fn ev_pause(value: f32) -> SettingsEvent {
    SettingsEvent::SetIdlePause(value.round() as u32)
}

fn radius_slider<S: 'static>(s: &SettingsUi, on: Sink<S>) -> El {
    let radius = s.settings.gaze_radius;
    slider(
        &s.theme,
        "settings-slider-radius",
        radius as f32,
        GAZE_MIN as f32,
        GAZE_MAX as f32,
        10.0,
        format!("{radius} px"),
        radius != core_settings::GAZE_DEFAULT,
        ev_radius,
        SettingsEvent::ResetGazeRadius,
        on,
    )
}

fn ev_radius(value: f32) -> SettingsEvent {
    SettingsEvent::SetGazeRadius(value.round() as u32)
}

// ---- Cards --------------------------------------------------------------------------------

fn cards<S: 'static>(s: &SettingsUi, on: Sink<S>) -> El {
    let t = &s.theme;
    let poll = row_base(
        s,
        ROW_POLL,
        Some(segmented(
            t,
            &POLL_CHOICES.map(|ms| {
                (
                    poll_label(ms),
                    s.settings.poll_ms == ms,
                    SettingsEvent::SetPoll(ms),
                )
            }),
            on,
        )),
    );
    let thought_on = s.settings.show_thought;
    let thought = row_base(
        s,
        ROW_THOUGHT,
        Some(
            switch(t, thought_on, true, "Show agent's latest thought").on_press_tx::<S>(
                move |state, _| on(state, SettingsEvent::SetShowThought(!thought_on)),
            ),
        ),
    );
    section(t, Pane::Cards.label(), vec![group(t, vec![poll, thought])])
}

fn poll_label(ms: u32) -> &'static str {
    match ms {
        1000 => "1 s",
        5000 => "5 s",
        _ => "30 s",
    }
}

// ---- Connection ---------------------------------------------------------------------------

fn connection<S: 'static>(s: &SettingsUi, on: Sink<S>, edit: fn(&mut S) -> &mut TextEdit) -> El {
    let t = &s.theme;
    let c = &s.connection;
    let hint = c.hint();
    let chip = connection_chip(t, c);
    let status = row_with_hint(s, ROW_CONNECTION, Some(&hint), Some(chip));

    let paired = c.paired();
    let busy = c.busy;
    let field = text_input(&c.input, BODY)
        .key("settings-connection-input")
        .single_line()
        .secure()
        .label("Bearer session token")
        .placeholder("Paste a bearer session token", t.muted_foreground)
        .caret(t.foreground, t.primary.alpha(0.22))
        .grow(1.0)
        .min_w(0.0)
        .on_edit(edit_access(edit));
    let raw = c.input.text.clone();
    let pair_label = if paired { "Replace" } else { "Pair" };
    let mut pair = el()
        .key("settings-connection-pair")
        .h(30.0)
        .px(12.0)
        .center()
        .radius(6.0)
        .role("button")
        .label(pair_label)
        .fill(t.primary)
        .child(text(pair_label).font(VALUE).color(Color::WHITE));
    if !busy {
        pair = pair.on_press_tx::<S>(move |state, tx| {
            on(state, SettingsEvent::PairToken(raw.clone()));
            tx.instant();
        });
    } else {
        pair = pair.disabled(true).opacity(0.5);
    }

    let mut buttons = row().gap(6.0).center_y().child(pair);
    if paired {
        let mut unpair = el()
            .key("settings-connection-unpair")
            .h(30.0)
            .px(12.0)
            .center()
            .radius(6.0)
            .role("button")
            .label("Unpair")
            .fill(t.control_surface)
            .hover_fill(t.control_surface_hover)
            .child(text("Unpair").font(VALUE).color(t.foreground));
        if busy {
            unpair = unpair.disabled(true).opacity(0.5);
        } else {
            unpair = unpair.on_press_tx::<S>(move |state, tx| {
                on(state, SettingsEvent::Unpair);
                tx.instant();
            });
        }
        buttons = buttons.child(unpair);
        if c.status != ConnectionStatus::Connected {
            let mut retry = el()
                .key("settings-connection-retry")
                .h(30.0)
                .px(12.0)
                .center()
                .radius(6.0)
                .role("button")
                .label("Retry")
                .fill(t.control_surface)
                .hover_fill(t.control_surface_hover)
                .child(text("Retry").font(VALUE).color(t.foreground));
            if busy {
                retry = retry.disabled(true).opacity(0.5);
            } else {
                retry = retry.on_press_tx::<S>(move |state, tx| {
                    on(state, SettingsEvent::Retry);
                    tx.instant();
                });
            }
            buttons = buttons.child(retry);
        }
    }

    let input_row = col()
        .key("settings-connection-form")
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .child(
            text("Bearer session token".to_owned())
                .font(LABEL)
                .color(t.foreground),
        )
        .child(
            text("The token is stored encrypted beside settings.json, never in it, and never shown again.".to_owned())
                .font(HINT)
                .color(t.muted_foreground)
                .max_w(560.0)
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .h(SETTINGS_NAV)
                        .px(8.0)
                        .radius(6.0)
                        .fill(t.control_surface)
                        .child(field),
                )
                .child(buttons),
        );

    section(
        t,
        Pane::Connection.label(),
        vec![group(t, vec![status]), group(t, vec![input_row])],
    )
}

fn connection_chip(t: &ThemeTokens, c: &ConnectionUi) -> El {
    let (glyph, colour, fill) = match c.status {
        ConnectionStatus::Connected => (
            &icons::CHECK_CIRCLE,
            t.success_foreground,
            t.success.alpha(0.14),
        ),
        ConnectionStatus::Connecting => (&icons::LOADER, t.primary, t.primary.alpha(0.12)),
        ConnectionStatus::Failed => (
            &icons::ALERT_CIRCLE,
            t.error_foreground,
            t.error.alpha(0.14),
        ),
        ConnectionStatus::NotPaired => (&icons::PLUG, t.muted_foreground, t.control_surface),
    };
    row()
        .key("settings-connection-status")
        .h(24.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(RADIUS_PILL)
        .role("status")
        .label(format!("Connection: {}", c.status.label()))
        .fill(fill)
        .child(icon(glyph, 13.0).color(colour))
        .child(text(c.status.label().to_owned()).font(VALUE).color(colour))
}

// ---- Keyboard -----------------------------------------------------------------------------

fn keyboard<S: 'static>(s: &SettingsUi, on: Sink<S>) -> El {
    let t = &s.theme;
    let mut rows = Vec::new();
    for (action, label) in ACTIONS {
        rows.extend(key_row(s, KeyTarget::Card(action.to_owned()), label, on));
    }
    let test_on = s.settings.test_keys;
    let test = row_base(
        s,
        ROW_TEST_KEYS,
        Some(
            switch(t, test_on, true, "Enable test shortcuts")
                .on_press_tx::<S>(move |state, _| on(state, SettingsEvent::SetTestKeys(!test_on))),
        ),
    );
    let mut test_rows = Vec::new();
    for (action, label) in core_settings::TEST_COMMANDS {
        test_rows.push(plain_key_row(
            t,
            label,
            core_settings::accelerator_label(s.settings.test.get(action).unwrap_or("")),
            !s.settings.test_keys,
        ));
    }
    test_rows.insert(0, test);
    section(
        t,
        Pane::Keyboard.label(),
        vec![
            text("Keys work while your pointer is over the cards.")
                .font(HINT)
                .color(t.muted_foreground)
                .wrap(),
            group(t, rows),
            text("Test commands")
                .font(LABEL)
                .color(t.foreground)
                .pt(4.0),
            text("Global shortcuts that force a status without a live T3 task. Off by default.")
                .font(HINT)
                .color(t.muted_foreground)
                .wrap(),
            group(t, test_rows),
        ],
    )
}

fn key_row<S: 'static>(
    s: &SettingsUi,
    target: KeyTarget,
    label: &'static str,
    on: Sink<S>,
) -> Vec<El> {
    let t = &s.theme;
    let accelerator = s
        .keymap(&target)
        .get(target.action())
        .unwrap_or("")
        .to_owned();
    let default = default_for(target.action(), &target)
        .map(|(_, key)| key)
        .unwrap_or("");
    let listening = s.listening.as_ref() == Some(&target);
    let clicked = target.clone();
    let focus_key = target.key();
    let mut capture = el()
        .key(focus_key.clone())
        .h(30.0)
        .min_w(100.0)
        .px(10.0)
        .center()
        .radius(6.0)
        .fill(t.control_surface)
        .border(
            1.0,
            if listening {
                t.primary
            } else {
                t.border_strong
            },
        )
        .role("button")
        .label(if listening {
            format!("{label} shortcut. Press a key.")
        } else {
            format!(
                "{label} shortcut, {}. Press to change.",
                core_settings::spoken_accelerator(&accelerator)
            )
        })
        .focusable(true)
        .on_press_tx::<S>(move |state, tx| {
            on(state, SettingsEvent::StartKey(clicked.clone()));
            tx.focus(focus_key.clone(), true);
            tx.instant();
        });
    if listening {
        let captured = target.clone();
        capture = capture
            .on_key::<S>(move |state, event: &KeyEvent, tx: &mut Tx| {
                if event.key == Key::Escape {
                    on(state, SettingsEvent::CancelKey);
                    tx.instant();
                    return true;
                }
                if event.key == Key::Tab {
                    on(state, SettingsEvent::CancelKey);
                    return false;
                }
                let Some(accelerator) = accelerator_from_key_event(event) else {
                    return true;
                };
                on(
                    state,
                    SettingsEvent::KeyCaptured(captured.clone(), accelerator),
                );
                tx.instant();
                true
            })
            .child(text("Press a key…").font(BODY).color(t.muted_foreground));
    } else {
        capture = capture.child(
            text(core_settings::accelerator_label(&accelerator))
                .font(KEYCAP)
                .color(t.foreground),
        );
    }
    let row_key = action_row(target.action());
    let reset_target = target.clone();
    let mut control = row().gap(6.0).center_y();
    if accelerator != default {
        control = control.child(
            round_icon(t, &icons::ROTATE_CCW, "Reset", t.muted_foreground).on_press_tx::<S>(
                move |state, _| on(state, SettingsEvent::ResetKey(reset_target.clone())),
            ),
        );
    }
    control = control.child(capture);
    let row = row_base(s, row_key, Some(control));
    let mut out = vec![row];
    if let Some((notice_target, message)) = &s.key_notice
        && notice_target == &target
    {
        out.push(
            text(message.clone())
                .font(HINT)
                .color(t.error_foreground)
                .px(16.0)
                .pb(10.0)
                .wrap(),
        );
    }
    out
}

fn plain_key_row(t: &ThemeTokens, label: &str, accelerator: String, disabled: bool) -> El {
    let mut cap = el()
        .h(30.0)
        .min_w(100.0)
        .px(10.0)
        .center()
        .radius(6.0)
        .fill(t.control_surface)
        .border(1.0, t.border_strong)
        .role("button")
        .label(format!("{label} shortcut, {accelerator}. Press to change."))
        .child(text(accelerator).font(KEYCAP).color(t.foreground));
    if disabled {
        cap = cap.disabled(true).opacity(0.5);
    }
    row()
        .w_full()
        .min_h(48.0)
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .center_y()
        .child(
            text(label.to_owned())
                .font(LABEL)
                .color(t.foreground)
                .grow(1.0),
        )
        .child(cap)
}

// ---- About --------------------------------------------------------------------------------

fn about<S: 'static>(s: &SettingsUi, on: Sink<S>) -> El {
    let t = &s.theme;
    let version = row_with_value(t, ROW_VERSION, env!("CARGO_PKG_VERSION"));
    let format = row_base(s, ROW_FORMAT, None);
    let icons = row_base(s, ROW_ICONS, None);
    section(
        t,
        Pane::About.label(),
        vec![group(t, vec![version, format, icons]), update_group(s, on)],
    )
}

/// The settings event an update action runs. The About button and the tray's update row share it,
/// so both reach the same check, download and restart handlers.
pub fn update_event(action: TrayAction) -> SettingsEvent {
    match action {
        TrayAction::Download => SettingsEvent::DownloadUpdate,
        TrayAction::Restart => SettingsEvent::RestartUpdate,
    }
}

/// The Updates row and, when an update is offered, its notes. The app owns the state; this draws
/// it. A running download says only "Downloading…": self_update reports no bytes, so a percentage
/// would be made up.
fn update_group<S: 'static>(s: &SettingsUi, on: Sink<S>) -> El {
    let t = &s.theme;
    let view = s.update.about(s.update_enabled, &s.update_off);
    let downloading = view.kind == "downloading";
    let message = if downloading {
        if view.version.is_empty() {
            "Downloading the update…".to_owned()
        } else {
            format!("Downloading version {}…", view.version)
        }
    } else {
        view.message.clone()
    };
    let colour = if view.tone == "error" {
        t.error_foreground
    } else {
        t.muted_foreground
    };
    let action = view
        .primary
        .map(|primary| {
            let event = update_event(primary.action);
            (key_for(&event), primary.label, event)
        })
        .or_else(|| {
            view.can_check.then_some((
                "settings-update-check",
                "Check for updates",
                SettingsEvent::CheckUpdate,
            ))
        });

    let mut left = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(text("Updates".to_owned()).font(LABEL).color(t.foreground));
    if !message.is_empty() {
        left = left.child(text(message).font(HINT).color(colour).max_w(340.0).wrap());
    }
    let mut updates = row()
        .key(ROW_UPDATES)
        .w_full()
        .min_h(48.0)
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .center_y()
        .child(left);
    if let Some((key, label, event)) = action {
        updates = updates.child(action_button(t, key, label, event, on));
    }
    if s.highlight == Some(ROW_UPDATES) {
        updates = updates.border(2.0, t.primary).radius(8.0);
    }

    let mut rows = vec![updates];
    if !view.notes.is_empty() {
        rows.push(
            row()
                .key("settings-update-notes")
                .w_full()
                .px(16.0)
                .pb(12.0)
                .child(
                    text(view.notes.clone())
                        .font(HINT)
                        .color(t.muted_foreground)
                        .max_w(560.0)
                        .wrap(),
                ),
        );
    }
    group(t, rows)
}

fn key_for(event: &SettingsEvent) -> &'static str {
    match event {
        SettingsEvent::DownloadUpdate => "settings-update-download",
        SettingsEvent::RestartUpdate => "settings-update-restart",
        _ => "settings-update-check",
    }
}

/// A small filled pill button in the rows' control column.
fn action_button<S: 'static>(
    t: &ThemeTokens,
    key: &'static str,
    label: &'static str,
    event: SettingsEvent,
    on: Sink<S>,
) -> El {
    el().key(key)
        .h(26.0)
        .px(10.0)
        .center()
        .radius(6.0)
        .role("button")
        .label(label.to_owned())
        .fill(t.control_surface)
        .hover_fill(t.control_surface_hover)
        .on_press_tx::<S>(move |state, tx| {
            on(state, event.clone());
            tx.instant();
        })
        .child(text(label.to_owned()).font(VALUE).color(t.foreground))
}

fn row_with_value(t: &ThemeTokens, key: &'static str, value: &str) -> El {
    let info = row_info(key);
    row()
        .key(key)
        .w_full()
        .min_h(48.0)
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .center_y()
        .child(
            text(info.map_or("", |row| row.label))
                .font(LABEL)
                .color(t.foreground)
                .grow(1.0),
        )
        .child(text(value.to_owned()).font(BODY).color(t.muted_foreground))
}

// ---- shared bits --------------------------------------------------------------------------

fn section(t: &ThemeTokens, title: &str, groups: Vec<El>) -> El {
    let mut col = col().w_full().gap(12.0).child(
        text(title.to_owned())
            .font(TITLE)
            .color(t.foreground)
            .pb(2.0),
    );
    for group in groups {
        col = col.child(group);
    }
    col
}

fn group(t: &ThemeTokens, rows: Vec<El>) -> El {
    let mut col = col().w_full().radius(8.0).border(1.0, t.border);
    for (i, row) in rows.into_iter().enumerate() {
        if i > 0 {
            col = col.child(el().w_full().h(1.0).fill(t.border));
        }
        col = col.child(row);
    }
    group_surface(t, col)
}

fn group_surface(t: &ThemeTokens, body: El) -> El {
    body.fill(t.popover)
}

fn row_base(s: &SettingsUi, key: &'static str, control: Option<El>) -> El {
    let hint = row_info(key).map(|row| row.hint);
    row_with_hint(s, key, hint, control)
}

fn row_with_hint(s: &SettingsUi, key: &'static str, hint: Option<&str>, control: Option<El>) -> El {
    let t = &s.theme;
    let label = row_info(key).map_or("", |row| row.label);
    let mut text_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(text(label.to_owned()).font(LABEL).color(t.foreground));
    if let Some(hint) = hint.filter(|hint| !hint.is_empty()) {
        text_col = text_col.child(
            text(hint.to_owned())
                .font(HINT)
                .color(t.muted_foreground)
                .max_w(340.0)
                .wrap(),
        );
    }
    let mut out = row()
        .key(key)
        .w_full()
        .min_h(48.0)
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .center_y()
        .child(text_col);
    if let Some(control) = control {
        out = out.child(row().gap(6.0).center_y().child(control));
    }
    if s.highlight == Some(key) {
        out = out.border(2.0, t.primary).radius(8.0);
    }
    out
}

fn segmented<S: 'static>(
    t: &ThemeTokens,
    options: &[(&'static str, bool, SettingsEvent)],
    on: Sink<S>,
) -> El {
    let mut seg = row()
        .padding(2.0)
        .gap(2.0)
        .radius(8.0)
        .fill(t.control_surface)
        .role("radiogroup");
    for (label, selected, event) in options {
        let event = event.clone();
        let mut button = el()
            .h(24.0)
            .px(10.0)
            .center()
            .radius(6.0)
            .role("radio")
            .label((*label).to_owned())
            .checked(*selected)
            .on_press_tx::<S>(move |state, tx| {
                on(state, event.clone());
                tx.instant();
            })
            .child(text((*label).to_owned()).font(VALUE).color(if *selected {
                t.foreground
            } else {
                t.muted_foreground
            }));
        button = if *selected {
            button.fill(t.popover).border(1.0, t.border)
        } else {
            button.hover_fill(t.control_surface_hover)
        };
        seg = seg.child(button);
    }
    seg
}

#[allow(clippy::too_many_arguments)] // one slider is one row's worth of context
fn slider<S: 'static>(
    t: &ThemeTokens,
    key: &'static str,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    shown: String,
    changed: bool,
    event: fn(f32) -> SettingsEvent,
    reset: SettingsEvent,
    on: Sink<S>,
) -> El {
    let start = value;
    let frac = ((value - min) / (max - min)).clamp(0.0, 1.0);
    let track = el()
        .key(key)
        .w(TRACK)
        .h(24.0)
        .cursor(Cursor::Pointer)
        .role("slider")
        .label(shown.clone())
        .on_drag::<S>(move |state, drag: &mut Drag, tx: &mut Tx| {
            tx.instant();
            match drag.phase {
                Phase::Down => drag.data = start,
                Phase::Move => {
                    on(
                        state,
                        event(drag_value(min, max, step, drag.data, drag.dx, drag.w)),
                    );
                }
                Phase::Up if drag.dx.abs() < 2.0 && drag.dy.abs() < 2.0 => {
                    on(state, event(click_value(min, max, step, drag.x, drag.w)));
                }
                Phase::Up => {}
            }
        })
        .child(
            el().absolute(0.0, 10.0)
                .w_full()
                .h(4.0)
                .radius(2.0)
                .fill(t.control_surface),
        )
        .child(
            el().absolute(0.0, 10.0)
                .w(frac * TRACK)
                .h(4.0)
                .radius(2.0)
                .fill(t.primary),
        )
        .child(
            el().absolute((frac * (TRACK - 12.0)).max(0.0), 6.0)
                .size(12.0, 12.0)
                .radius(RADIUS_PILL)
                .fill(t.primary)
                .border(2.0, t.popover),
        );
    let reset = if changed {
        round_icon(t, &icons::ROTATE_CCW, "Reset", t.muted_foreground)
            .on_press_tx::<S>(move |state, _| on(state, reset.clone()))
    } else {
        el().size(28.0, 28.0)
    };
    row()
        .gap(8.0)
        .center_y()
        .child(track)
        .child(text(shown).font(VALUE).color(t.foreground).w(54.0))
        .child(reset)
}

fn round_icon(t: &ThemeTokens, glyph: &'static rune::Icon, label: &str, colour: Color) -> El {
    el().size(28.0, 28.0)
        .radius(6.0)
        .center()
        .hover_fill(t.control_surface_hover)
        .role("button")
        .label(label.to_owned())
        .child(icon(glyph, 15.0).color(colour))
}

fn remove_dialog<S: 'static>(s: &SettingsUi, on: Sink<S>) -> El {
    let t = &s.theme;
    let Some(pet) = &s.confirm_remove else {
        return el();
    };
    let name = pet.name.clone();
    let key = pet.key.clone().unwrap_or_default();
    // Say which folder goes (#164, #165). A Codex pet lives in ~/.codex/pets, which Codex itself
    // reads, so removing it takes it out of Codex too; the sentence is enough, with no second
    // warning box (#214).
    let body = match pet.source {
        PetSource::Codex => format!(
            "This deletes {name} from Codex's pets folder (~/.codex/pets/{key}). It cannot be undone."
        ),
        _ => format!(
            "This deletes {name} from the Petdex pets folder (~/.petdex/pets/{key}). You can install it again from Browse."
        ),
    };
    let panel = col()
        .key("settings-remove-dialog")
        .w(400.0)
        .padding(20.0)
        .gap(10.0)
        .radius(12.0)
        .fill(t.popover)
        .border(1.0, t.border)
        .shadow(6.0, 28.0, Color::BLACK.alpha(0.35))
        .child(
            text(format!("Remove {name}?"))
                .font(TITLE)
                .color(t.foreground),
        )
        .child(text(body).font(HINT).color(t.muted_foreground).wrap())
        .children(
            s.remove_error
                .clone()
                .map(|error| text(error).font(HINT).color(t.error_foreground).wrap()),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .pt(4.0)
                .child(
                    el().h(30.0)
                        .px(12.0)
                        .center()
                        .radius(6.0)
                        .fill(t.control_surface)
                        .role("button")
                        .label("Cancel")
                        .on_press_tx::<S>(move |state, _| on(state, SettingsEvent::CancelRemove))
                        .child(text("Cancel").font(VALUE).color(t.foreground)),
                )
                .child(
                    el().h(30.0)
                        .px(12.0)
                        .center()
                        .radius(6.0)
                        // The destructive action (#209/#211): a filled red with white text, from
                        // --error-fill, since the bare --error is 3.81:1 with white in light and
                        // 3.53:1 in dark. Hover darkens the same fill.
                        .fill(t.error_fill)
                        .role("button")
                        .label("Remove")
                        .on_press_tx::<S>(move |state, _| on(state, SettingsEvent::ConfirmRemove))
                        .child(text("Remove").font(VALUE).color(Color::WHITE)),
                ),
        );
    el().key("settings-remove-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(Color::BLACK.alpha(0.42))
        .center()
        .hit()
        .child(panel)
}

/// A flat-colour 128 square, so the Browse snapshots prove the thumbnail slots without image
/// files. Both the list and the gallery scale it down themselves.
fn solid_thumb(colour: [u8; 4]) -> Pixels {
    let side = THUMB as usize;
    let mut rgba = Vec::with_capacity(side * side * 4);
    for _ in 0..side * side {
        rgba.extend_from_slice(&colour);
    }
    Pixels::from_rgba(side as u32, side as u32, rgba)
}

/// The demo state two snapshots need: enough pets and a slider away from its default to show the
/// controls working.
pub fn demo_state(scene: &str, theme: ResolvedTheme) -> SettingsUi {
    let system_dark = theme == ResolvedTheme::Dark;
    let mut settings = Settings {
        follow: true,
        gravity: true,
        theme: if system_dark {
            ThemeChoice::Dark
        } else {
            ThemeChoice::Light
        },
        pet_scale: PetScale::new(1.25),
        gaze_radius: 240,
        show_thought: true,
        browse_view: if scene == "settings-browse-list" {
            BrowseView::List
        } else {
            BrowseView::Grid
        },
        browse_kind: BrowseKind::All,
        ..Settings::default()
    };
    settings.pet_fps.insert(":builtin".to_owned(), 12);
    let mut ui = SettingsUi::new(settings, system_dark);
    ui.pane = match scene {
        "settings-pets" | "settings-browse" | "settings-browse-list" => Pane::Pets,
        "settings-cards" => Pane::Cards,
        "settings-connection" => Pane::Connection,
        "settings-keyboard" => Pane::Keyboard,
        "settings-about" => Pane::About,
        _ => Pane::General,
    };
    if scene == "settings-connection" {
        ui.connection.status = ConnectionStatus::Connected;
    }
    if scene.starts_with("settings-browse") {
        ui.pet_tab = PetTab::Browse;
        ui.browse.query_edit.replace_text("b");
        ui.browse.query = "b".to_owned();
        ui.browse.set_pets(vec![
            CataloguePet {
                slug: "boba".to_owned(),
                name: "Boba".to_owned(),
                kind: "character".to_owned(),
                by: "ann".to_owned(),
                sheet: "/pets/boba/spritesheet.webp".to_owned(),
                json: "/pets/boba/pet.json".to_owned(),
            },
            CataloguePet {
                slug: "bramble".to_owned(),
                name: "Bramble".to_owned(),
                kind: "creature".to_owned(),
                by: "kit".to_owned(),
                sheet: "/pets/bramble/spritesheet.webp".to_owned(),
                json: "/pets/bramble/pet.json".to_owned(),
            },
            CataloguePet {
                slug: "brass-lamp".to_owned(),
                name: "Brass Lamp".to_owned(),
                kind: "object".to_owned(),
                by: "rin".to_owned(),
                sheet: "/pets/brass-lamp/spritesheet.webp".to_owned(),
                json: "/pets/brass-lamp/pet.json".to_owned(),
            },
        ]);
        for (slug, colour) in [
            ("boba", [96, 116, 136, 255]),
            ("bramble", [112, 96, 128, 255]),
            ("brass-lamp", [136, 112, 80, 255]),
        ] {
            ui.browse
                .thumbs
                .insert(slug.to_owned(), solid_thumb(colour));
        }
    }
    ui.pet_name = "Pip".to_owned();
    ui.fps_key = ":builtin".to_owned();
    ui.fps_default = 8;
    // The committed About scene is what a dev build shows: updates off, with the reason.
    ui.update_enabled = false;
    ui.update = UpdateState::none();
    ui.update_off = "Updates only run in an installed copy.".to_owned();
    ui.pets = vec![
        PetTile {
            key: None,
            name: "Pip".to_owned(),
            source: PetSource::BuiltIn,
        },
        PetTile {
            key: Some("boba".to_owned()),
            name: "Boba".to_owned(),
            source: PetSource::Petdex,
        },
        PetTile {
            key: Some("kumo".to_owned()),
            name: "Kumo".to_owned(),
            source: PetSource::Codex,
        },
    ];
    // Solid stand-ins so the headless scene proves the preview path; the app sends real sheets.
    for (key, colour) in [
        (PIP_THUMB_KEY, [214, 168, 96, 255]),
        ("boba", [96, 116, 136, 255]),
        ("kumo", [112, 132, 116, 255]),
    ] {
        ui.pet_thumbs.insert(key.to_owned(), solid_thumb(colour));
    }
    ui
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime};

    struct Demo {
        ui: SettingsUi,
    }

    fn demo_view(s: &Demo, cx: &mut Cx<Demo>) -> El {
        let (width, height) = cx.window_size();
        view(
            &s.ui,
            width,
            height,
            |_: &mut Demo, _| {},
            |s: &mut Demo| &mut s.ui.query_edit,
            |s: &mut Demo| &mut s.ui.browse.query_edit,
            |s: &mut Demo| &mut s.ui.connection.input,
        )
    }

    #[test]
    fn search_matches_every_word_across_label_hint_and_section() {
        let poll = row_info(ROW_POLL).unwrap();
        assert!(matches("card", poll));
        assert!(matches("finished runs", poll));
        assert!(matches("Cards", poll));
        assert!(matches("card finished", poll));
        assert!(!matches("card theme", poll));
        let thought = row_info(ROW_THOUGHT).unwrap();
        assert!(matches("agent thought", thought));
        assert!(!matches("gravity", thought));
        assert_eq!(search("zzzz").len(), 0);
        assert!(search("pet").iter().any(|row| row.key == ROW_GRAVITY));
    }

    #[test]
    fn slider_values_clamp_and_snap_to_their_steps() {
        assert_eq!(snap_value(0.0, 100.0, 25.0, -10.0), 0.0);
        assert_eq!(snap_value(0.0, 100.0, 25.0, 140.0), 100.0);
        assert_eq!(snap_value(0.0, 100.0, 25.0, 37.0), 25.0);
        assert_eq!(snap_value(0.0, 100.0, 25.0, 38.0), 50.0);
        assert_eq!(snap_value(0.0, 100.0, 0.0, 33.3), 33.3);
        assert_eq!(snap_value(1.0, 30.0, 1.0, 30.7), 30.0);

        assert_eq!(drag_value(1.0, 30.0, 1.0, 15.0, 1000.0, 168.0), 30.0);
        assert_eq!(drag_value(1.0, 30.0, 1.0, 15.0, -1000.0, 168.0), 1.0);
        assert_eq!(click_value(80.0, 400.0, 10.0, 84.0, 168.0), 240.0);
        assert_eq!(click_value(80.0, 400.0, 10.0, 0.0, 168.0), 80.0);

        assert_eq!(size_percent(0.5), 50.0);
        assert_eq!(size_percent(1.0), 100.0);
        assert_eq!(size_percent(1.3), 125.0);
        assert_eq!(size_percent(3.0), 200.0);
    }

    #[test]
    fn a_key_clash_names_the_action_that_already_has_it() {
        let keys = Keymap::card_defaults();
        let message = key_clash_message(keys.entries(), "prev", "Down").unwrap();
        assert!(message.contains("Next card"), "{message}");
        assert!(message.contains("↓ Down"), "{message}");
        // Normalised the same way the keymap compares chords.
        let mut keys = Keymap::card_defaults();
        keys = Keymap::with_defaults(&[("next".into(), "ctrl+Up".into())], &keys);
        assert!(key_clash(keys.entries(), "prev", "Control+Up").is_some());
        assert!(key_clash(keys.entries(), "prev", "Control+Alt+F9").is_none());
        // A key already on this action is not a clash.
        assert!(key_clash(keys.entries(), "prev", "Up").is_none());
        assert!(key_clash(keys.entries(), "prev", "not a key").is_none());
    }

    #[test]
    fn key_events_spell_the_accelerators_the_keymap_stores() {
        let plain = |key| KeyEvent {
            key,
            mods: rune::Mods::default(),
        };
        assert_eq!(
            accelerator_from_key_event(&plain(Key::Up)).as_deref(),
            Some("Up")
        );
        assert_eq!(
            accelerator_from_key_event(&plain(Key::Text(" ".into()))).as_deref(),
            Some("Space")
        );
        assert_eq!(
            accelerator_from_key_event(&plain(Key::Function(9))).as_deref(),
            Some("F9")
        );
        let chord = KeyEvent {
            key: Key::Text("k".into()),
            mods: rune::Mods {
                ctrl: true,
                alt: true,
                shift: true,
                ..rune::Mods::default()
            },
        };
        assert_eq!(
            accelerator_from_key_event(&chord).as_deref(),
            Some("Control+Alt+Shift+k")
        );
        assert_eq!(
            accelerator_from_key_event(&plain(Key::Modifier {
                modifier: rune::Modifier::ShiftLeft,
                pressed: true,
            })),
            None
        );
    }

    #[test]
    fn a_captured_chord_is_saved_and_a_clash_keeps_listening() {
        let mut ui = SettingsUi::new(Settings::default(), true);
        ui.apply(&SettingsEvent::StartKey(KeyTarget::Card("prev".into())));
        assert!(ui.listening.is_some());
        let changed = ui.apply(&SettingsEvent::KeyCaptured(
            KeyTarget::Card("prev".into()),
            "Down".to_owned(),
        ));
        assert!(!changed);
        assert!(ui.listening.is_some(), "still capturing");
        assert!(ui.key_notice.is_some());
        assert_eq!(ui.settings.keys.get("prev"), Some("Up"));

        let changed = ui.apply(&SettingsEvent::KeyCaptured(
            KeyTarget::Card("prev".into()),
            "Shift+Up".to_owned(),
        ));
        assert!(changed);
        assert!(ui.listening.is_none());
        assert_eq!(ui.settings.keys.get("prev"), Some("Shift+Up"));
        assert!(ui.apply(&SettingsEvent::ResetKey(KeyTarget::Card("prev".into()))));
        assert_eq!(ui.settings.keys.get("prev"), Some("Up"));
    }

    #[test]
    fn sliders_and_toggles_land_in_the_settings_and_say_when_nothing_changed() {
        let mut ui = SettingsUi::new(Settings::default(), true);
        assert!(!ui.apply(&SettingsEvent::SetGravity(false)), "already off");
        assert!(ui.apply(&SettingsEvent::SetGravity(true)));
        assert!(ui.settings.gravity);
        assert!(ui.apply(&SettingsEvent::SetScale(1.13)));
        assert_eq!(ui.settings.pet_scale.value(), 1.25);
        assert!(ui.apply(&SettingsEvent::ResetScale));
        assert_eq!(ui.settings.pet_scale.value(), 1.0);
        assert!(ui.apply(&SettingsEvent::SetPoll(4321)));
        assert_eq!(ui.settings.poll_ms, 5000);
        assert!(ui.apply(&SettingsEvent::SetFps(99)));
        assert_eq!(ui.current_fps(), 30);
        assert!(ui.apply(&SettingsEvent::ResetFps));
        assert_eq!(ui.current_fps(), 8);
        assert!(ui.apply(&SettingsEvent::SetIdlePause(1234)));
        assert_eq!(ui.settings.idle_delay_ms, 1000);
        assert!(ui.apply(&SettingsEvent::SetIdlePause(1750)));
        assert_eq!(ui.settings.idle_delay_ms, 2000);
        assert!(ui.apply(&SettingsEvent::SetGazeRadius(9999)));
        assert_eq!(ui.settings.gaze_radius, 400);
        assert!(ui.apply(&SettingsEvent::SetTheme(ThemeChoice::Light)));
        assert_eq!(ui.settings.theme, ThemeChoice::Light);
        assert!(!ui.theme.dark);
    }

    #[test]
    fn the_reduce_motion_switch_applies_without_touching_another_field() {
        let mut ui = SettingsUi::new(Settings::default(), true);
        let mut expected = ui.settings.clone();
        expected.reduce_motion = true;
        assert!(ui.apply(&SettingsEvent::SetReduceMotion(true)));
        assert_eq!(ui.settings, expected);
        assert!(
            !ui.apply(&SettingsEvent::SetReduceMotion(true)),
            "already on"
        );
        let info = row_info(ROW_REDUCE_MOTION).unwrap();
        assert!(
            search("reduce motion")
                .iter()
                .any(|row| row.key == info.key)
        );
    }

    #[test]
    fn every_pane_lays_out_headlessly() {
        for pane in Pane::ALL {
            let mut ui = SettingsUi::new(Settings::default(), true);
            ui.pane = pane;
            ui.pets = demo_state("settings-pets", ResolvedTheme::Dark).pets;
            ui.fps_default = 8;
            let mut rt = Runtime::new(Demo { ui }, demo_view, SETTINGS_SIZE, Env::new(true, 1.0));
            rt.frame(0.0);
            assert_eq!(rt.state.ui.pane, pane);
            assert!(rt.find(PANES_KEY).is_some(), "{}", pane.label());
        }
    }

    #[test]
    fn every_settings_scene_builds_its_pane() {
        // Scene, pane, and a key that only that pane draws.
        let scenes = [
            ("settings-general", Pane::General, ROW_LOGIN),
            ("settings-pets", Pane::Pets, ROW_FOLLOW),
            ("settings-browse", Pane::Pets, "settings-browse-boba"),
            ("settings-browse-list", Pane::Pets, "settings-browse-boba"),
            ("settings-cards", Pane::Cards, ROW_POLL),
            (
                "settings-connection",
                Pane::Connection,
                "settings-connection-input",
            ),
            (
                "settings-keyboard",
                Pane::Keyboard,
                "settings-key-card-prev",
            ),
            ("settings-about", Pane::About, ROW_VERSION),
        ];
        for (scene, pane, distinctive) in scenes {
            let ui = demo_state(scene, ResolvedTheme::Dark);
            assert_eq!(ui.pane, pane, "{scene}");
            let mut rt = Runtime::new(Demo { ui }, demo_view, SETTINGS_SIZE, Env::new(true, 1.0));
            rt.frame(0.0);
            assert_eq!(rt.state.ui.pane, pane, "{scene}");
            assert!(
                rt.find(&format!("settings-nav-{}", pane.key())).is_some(),
                "{scene} shows the {} nav item",
                pane.label()
            );
            assert!(
                rt.find(distinctive).is_some(),
                "{scene} shows {distinctive}"
            );
        }
    }

    #[test]
    fn the_about_update_rows_follow_the_update_state() {
        let view = |update: UpdateState, enabled: bool| {
            let mut ui = SettingsUi::new(Settings::default(), true);
            ui.pane = Pane::About;
            ui.update = update;
            ui.update_enabled = enabled;
            ui.update_off = "Updates only run in an installed copy.".to_owned();
            let mut rt = Runtime::new(Demo { ui }, demo_view, SETTINGS_SIZE, Env::new(true, 1.0));
            rt.frame(0.0);
            rt
        };
        let notes = serde_json::json!("<h2>Fixes</h2><p>Cards open again.</p>");

        // A dev build: the reason shows and nothing can be pressed.
        let rt = view(UpdateState::available("0.8.0", &notes), false);
        assert!(rt.find(ROW_UPDATES).is_some());
        assert!(rt.find("settings-update-check").is_none());
        assert!(rt.find("settings-update-download").is_none());
        assert!(rt.find("settings-update-notes").is_none());

        // Enabled and idle: Check.
        let rt = view(UpdateState::initial(), true);
        assert!(rt.find("settings-update-check").is_some());
        // Offered: Update, with the plain-text notes.
        let rt = view(UpdateState::available("0.8.0", &notes), true);
        assert!(rt.find("settings-update-download").is_some());
        assert!(rt.find("settings-update-notes").is_some());
        // Downloading: no button at all, and no percentage to get wrong.
        let downloading = UpdateState::downloading(&UpdateState::available("0.8.0", &notes));
        let rt = view(downloading, true);
        assert!(rt.find("settings-update-download").is_none());
        assert!(rt.find("settings-update-check").is_none());
        // Ready: Restart now.
        let ready = UpdateState::downloaded(&UpdateState::available("0.8.0", &notes), "0.8.0");
        let rt = view(ready, true);
        assert!(rt.find("settings-update-restart").is_some());
        // An error can be retried.
        let rt = view(
            UpdateState::failed(&UpdateState::checking(), "offline"),
            true,
        );
        assert!(rt.find("settings-update-check").is_some());
        // Up to date can check again too.
        let rt = view(UpdateState::none(), true);
        assert!(rt.find("settings-update-check").is_some());
    }

    #[test]
    fn update_actions_run_the_about_handlers() {
        assert_eq!(
            update_event(TrayAction::Download),
            SettingsEvent::DownloadUpdate
        );
        assert_eq!(
            update_event(TrayAction::Restart),
            SettingsEvent::RestartUpdate
        );
    }

    #[test]
    fn the_update_events_never_touch_saved_settings() {
        let mut ui = SettingsUi::new(Settings::default(), true);
        for event in [
            SettingsEvent::CheckUpdate,
            SettingsEvent::DownloadUpdate,
            SettingsEvent::RestartUpdate,
        ] {
            assert!(!ui.apply(&event));
        }
    }

    #[test]
    fn the_sidebar_search_lists_matching_rows_and_the_clear_key_resets() {
        let mut ui = SettingsUi::new(Settings::default(), true);
        ui.pane = Pane::Cards;
        ui.query = "gravity".to_owned();
        ui.query_edit.replace_text("gravity");
        let mut rt = Runtime::new(Demo { ui }, demo_view, SETTINGS_SIZE, Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("settings-result-row-pets-gravity").is_some());
        assert!(rt.find("settings-nav-pets").is_none(), "nav is replaced");
    }

    #[test]
    fn the_browse_tab_lists_and_filters_the_catalogue() {
        let mut ui = demo_state("settings-browse", ResolvedTheme::Dark);
        assert_eq!(ui.pet_tab, PetTab::Browse);
        assert_eq!(
            ui.browse.layout,
            BrowseLayout::Gallery,
            "previews by default"
        );
        assert_eq!(ui.browse.pets.len(), 3);
        assert_eq!(
            ui.browse.filtered.len(),
            3,
            "the demo query matches all three"
        );
        ui.browse.query_edit.replace_text("bram");
        ui.apply(&SettingsEvent::BrowseChanged);
        assert_eq!(ui.browse.filtered.len(), 1);
        ui.apply(&SettingsEvent::SetBrowseKind(PetKind::Object));
        assert_eq!(ui.browse.filtered.len(), 0);
        ui.apply(&SettingsEvent::BrowseClear);
        assert_eq!(ui.browse.query, "");
        assert_eq!(ui.browse.filtered.len(), 1, "the kind filter stays on");
        let mut rt = Runtime::new(Demo { ui }, demo_view, SETTINGS_SIZE, Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("settings-browse-brass-lamp").is_some());
        assert!(rt.find("settings-browse-boba").is_none());
    }

    #[test]
    fn gallery_rows_hold_the_window_columns_and_a_short_last_row() {
        let pet = |slug: &str| CataloguePet {
            slug: slug.to_owned(),
            name: slug.to_owned(),
            kind: "character".to_owned(),
            by: String::new(),
            sheet: String::new(),
            json: String::new(),
        };
        let pets = vec![pet("a"), pet("b"), pet("c"), pet("d")];
        let filtered = vec![0, 1, 2, 3];
        assert_eq!(gallery_rows(0, 3), 0);
        assert_eq!(gallery_rows(3, 3), 1);
        assert_eq!(gallery_rows(4, 3), 2);
        assert_eq!(gallery_rows(4, 4), 1);
        assert!(gallery_row_slugs(&pets, &[], 0, 3).is_empty());
        assert_eq!(gallery_row_slugs(&pets, &filtered, 0, 3), ["a", "b", "c"]);
        assert_eq!(gallery_row_slugs(&pets, &filtered, 1, 3), ["d"]);
        assert!(gallery_row_slugs(&pets, &filtered, 2, 3).is_empty());
        // A wider row takes more pets, a wider last row is short.
        assert_eq!(
            gallery_row_slugs(&pets, &filtered, 0, 4),
            ["a", "b", "c", "d"]
        );
        assert!(gallery_row_slugs(&pets, &filtered, 1, 4).is_empty());
        assert_eq!(gallery_row_slugs(&pets, &filtered, 0, 2), ["a", "b"]);
        assert_eq!(gallery_row_slugs(&pets, &filtered, 1, 2), ["c", "d"]);
        // The filter's positions decide the tiles, not the pet order.
        assert_eq!(gallery_row_slugs(&pets, &[3, 1], 0, 3), ["d", "b"]);
    }

    #[test]
    fn the_gallery_columns_and_browse_height_follow_the_window() {
        // 1920 - 240 - 48 = 1632 points of content, capped at eight columns.
        assert_eq!(gallery_columns(1920.0), 8);
        // 1160 - 240 - 48 = 872, five tiles.
        assert_eq!(gallery_columns(1160.0), 5);
        // 720 - 240 - 48 = 432, two tiles.
        assert_eq!(gallery_columns(720.0), 2);
        // A narrow window never goes below two.
        assert_eq!(gallery_columns(400.0), 2);
        // The list fills the window, clamped at both ends.
        assert_eq!(browse_list_height(1010.0), 760.0);
        assert_eq!(browse_list_height(640.0), 390.0);
        assert_eq!(browse_list_height(520.0), 270.0);
        assert_eq!(browse_list_height(400.0), 240.0);
        // The old fixed viewport was 320; only a short window keeps it.
        assert!(browse_list_height(1010.0) > 320.0);
    }

    #[test]
    fn a_wide_window_shows_eight_tiles_across_and_a_tall_list() {
        let mut ui = demo_state("settings-browse", ResolvedTheme::Dark);
        ui.browse.query_edit.replace_text("");
        ui.apply(&SettingsEvent::BrowseClear);
        ui.browse.set_pets(
            (0..20)
                .map(|i| CataloguePet {
                    slug: format!("pet-{i:02}"),
                    name: format!("Pet {i:02}"),
                    kind: "character".to_owned(),
                    by: "ann".to_owned(),
                    sheet: String::new(),
                    json: String::new(),
                })
                .collect(),
        );
        let mut rt = Runtime::new(
            Demo { ui },
            demo_view,
            (1920.0, 1010.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(
            rt.find("settings-browse-pet-00").is_some(),
            "the first tile is built"
        );
        let tiles = rt
            .elements()
            .into_iter()
            .filter(|el| {
                el.key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("settings-browse-pet-"))
            })
            .collect::<Vec<_>>();
        let top = tiles
            .iter()
            .map(|el| el.rect[1])
            .fold(f32::INFINITY, f32::min);
        let first_row = tiles
            .iter()
            .filter(|el| (el.rect[1] - top).abs() < 1.0)
            .count();
        assert_eq!(first_row, 8, "eight tiles on the first row");

        let gallery = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("settings-browse-gallery"))
            .expect("the gallery viewport");
        assert!(
            gallery.rect[3] > 320.0,
            "the gallery fills the window, not 320: {}",
            gallery.rect[3]
        );
    }

    #[test]
    fn a_tall_window_makes_the_list_view_scrollable_and_tall() {
        let ui = demo_state("settings-browse-list", ResolvedTheme::Dark);
        assert_eq!(ui.browse.layout, BrowseLayout::List);
        let mut rt = Runtime::new(
            Demo { ui },
            demo_view,
            (1920.0, 1010.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let list = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("settings-browse-list"))
            .expect("the list viewport");
        assert!(
            list.rect[3] > 320.0,
            "the list fills the window, not 320: {}",
            list.rect[3]
        );
    }

    #[test]
    fn browse_starts_from_the_saved_view_and_kind() {
        let saved = Settings {
            browse_view: BrowseView::Grid,
            browse_kind: BrowseKind::Creature,
            ..Settings::default()
        };
        let ui = SettingsUi::new(saved, true);
        assert_eq!(ui.browse.layout, BrowseLayout::Gallery);
        assert_eq!(ui.browse.kind, PetKind::Creature);

        let ui = SettingsUi::new(Settings::default(), true);
        assert_eq!(
            ui.browse.layout,
            BrowseLayout::List,
            "List is the saved default"
        );
        assert_eq!(ui.browse.kind, PetKind::All);
    }

    #[test]
    fn the_browse_layout_and_kind_are_saved_and_a_sync_keeps_them() {
        let mut ui = SettingsUi::new(Settings::default(), true);
        assert!(ui.apply(&SettingsEvent::SetBrowseLayout(BrowseLayout::Gallery)));
        assert_eq!(ui.settings.browse_view, BrowseView::Grid);
        assert!(ui.apply(&SettingsEvent::SetBrowseKind(PetKind::Object)));
        assert_eq!(ui.settings.browse_kind, BrowseKind::Object);
        assert!(
            !ui.apply(&SettingsEvent::SetBrowseLayout(BrowseLayout::Gallery)),
            "already saved"
        );
        assert!(
            !ui.apply(&SettingsEvent::SetBrowseKind(PetKind::Object)),
            "already saved"
        );

        // The app pushes its snapshot back after saving; the chosen values stay put.
        let snapshot = SettingsSnapshot {
            settings: ui.settings.clone(),
            pets: Vec::new(),
            chosen: None,
            pet_name: "Pip".to_owned(),
            fps_key: core_settings::fps_key_for(None),
            fps_default: 8,
            system_dark: true,
        };
        ui.sync(snapshot);
        assert_eq!(ui.browse.layout, BrowseLayout::Gallery);
        assert_eq!(ui.browse.kind, PetKind::Object);
    }

    #[test]
    fn the_pet_pane_shows_the_tiles_and_the_follow_switch_needs_gravity() {
        let ui = demo_state("settings-pets", ResolvedTheme::Light);
        let mut rt = Runtime::new(Demo { ui }, demo_view, SETTINGS_SIZE, Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("settings-pet-pip").is_some());
        assert!(rt.find("settings-pet-boba").is_some());
        assert!(
            rt.find("settings-pet-thumb-pip").is_some(),
            "Pip draws its sheet's first frame"
        );
        assert!(
            rt.find("settings-pet-paw-pip").is_none(),
            "the paw is only the fallback"
        );
        assert!(rt.find(ROW_FOLLOW).is_some());
        assert!(rt.find("settings-slider-size").is_some());
        assert!(rt.find("settings-slider-radius").is_some());
    }

    #[test]
    fn an_installed_pet_called_pip_does_not_share_the_built_in_tiles_key() {
        let built_in = PetTile {
            key: None,
            name: "Pip".to_owned(),
            source: PetSource::BuiltIn,
        };
        let installed = PetTile {
            key: Some("pip".to_owned()),
            name: "Pip".to_owned(),
            source: PetSource::Petdex,
        };
        assert_eq!(tile_name(&built_in), "pip");
        assert_eq!(tile_name(&installed), "pip-installed");
    }

    #[test]
    fn a_tile_without_a_thumbnail_keeps_the_paw() {
        let mut ui = demo_state("settings-pets", ResolvedTheme::Dark);
        ui.pet_thumbs.clear();
        let mut rt = Runtime::new(Demo { ui }, demo_view, SETTINGS_SIZE, Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("settings-pet-paw-pip").is_some());
        assert!(rt.find("settings-pet-paw-boba").is_some());
        assert!(rt.find("settings-pet-thumb-pip").is_none());
    }

    #[test]
    fn connection_status_labels_and_the_secure_field() {
        let labels = [
            (ConnectionStatus::NotPaired, "Not paired"),
            (ConnectionStatus::Connecting, "Connecting"),
            (ConnectionStatus::Connected, "Connected"),
            (ConnectionStatus::Failed, "Failed"),
        ];
        for (status, label) in labels {
            assert_eq!(status.label(), label);
            let mut ui = demo_state("settings-connection", ResolvedTheme::Dark);
            ui.connection.status = status;
            ui.connection.input.replace_text("secret-pairing-token");
            let mut rt = Runtime::new(Demo { ui }, demo_view, SETTINGS_SIZE, Env::new(true, 1.0));
            rt.frame(0.0);
            assert!(rt.find("settings-connection-status").is_some());
            let input_path = rt
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some("settings-connection-input"))
                .map(|element| element.path)
                .expect("the secure field");
            assert!(rt.element_is_secure(&input_path), "the field is secure");
            let listed = format!("{:?}", rt.elements());
            assert!(
                !listed.contains("secret-pairing-token"),
                "the secure field's text never reaches the element tree"
            );
            let chip = rt
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some("settings-connection-status"))
                .expect("the status chip");
            assert!(
                chip.label
                    .as_deref()
                    .is_some_and(|label| label.contains(status.label())),
                "{:?}",
                chip.label
            );
        }
    }

    #[test]
    fn the_unpaired_hint_names_the_bearer_session_command() {
        let ui = SettingsUi::new(Settings::default(), true);
        let hint = ui.connection.hint();
        assert!(hint.contains("t3 auth session issue --token-only"));
        assert!(hint.contains("--scope orchestration:read"));
        assert!(hint.contains("--scope orchestration:operate"));
        assert!(hint.contains("/pair"));
        assert!(!hint.contains("Sharing & access"));
        assert!(!hint.contains("pairing create"));
    }

    #[test]
    fn the_connection_events_are_app_state_only_and_never_saved() {
        let mut ui = SettingsUi::new(Settings::default(), true);
        let before = ui.settings.clone();
        ui.connection
            .input
            .replace_text("http://host:3773/pair#token=not-saved");
        assert!(!ui.apply(&SettingsEvent::PairToken(
            "http://host:3773/pair#token=not-saved".to_owned()
        )));
        assert!(ui.connection.busy);
        assert_eq!(ui.connection.status, ConnectionStatus::Connecting);
        assert_eq!(ui.settings, before, "pairing never touches settings");
        assert!(!ui.settings.to_json().to_string().contains("not-saved"));

        assert!(!ui.apply(&SettingsEvent::Retry));
        assert!(ui.connection.busy);
        assert!(!ui.apply(&SettingsEvent::Unpair));
        assert_eq!(ui.connection.status, ConnectionStatus::NotPaired);
        assert!(ui.connection.input.text.is_empty());
        assert_eq!(ui.settings, before);
    }

    #[test]
    fn the_connection_pane_replaces_or_unpairs_and_says_when_a_run_is_temporary() {
        let mut ui = demo_state("settings-connection", ResolvedTheme::Dark);
        ui.connection.status = ConnectionStatus::Connected;
        let mut rt = Runtime::new(Demo { ui }, demo_view, SETTINGS_SIZE, Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("settings-connection-pair").is_some());
        assert!(rt.find("settings-connection-unpair").is_some());
        assert!(
            rt.find("settings-connection-retry").is_none(),
            "a connected socket needs no retry"
        );

        let mut ui = demo_state("settings-connection", ResolvedTheme::Dark);
        ui.connection.status = ConnectionStatus::Failed;
        ui.connection.via_env = true;
        assert_eq!(
            ui.connection.hint(),
            "Paired for this run only. Nothing is saved."
        );
        let mut rt = Runtime::new(Demo { ui }, demo_view, SETTINGS_SIZE, Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("settings-connection-retry").is_some());
    }

    #[test]
    fn a_remove_request_finds_the_listed_tile_by_key() {
        // `list_pets` lists one pet per folder name, so the key finds the tile; the tile keeps its
        // source, which the app turns into the folder the delete lands in (#164, #165). A key that
        // is not listed opens no dialog.
        let mut ui = demo_state("settings-pets", ResolvedTheme::Dark);
        ui.pets = vec![
            PetTile {
                key: None,
                name: "Pip".to_owned(),
                source: PetSource::BuiltIn,
            },
            PetTile {
                key: Some("kumo".to_owned()),
                name: "Kumo".to_owned(),
                source: PetSource::Codex,
            },
        ];
        ui.apply(&SettingsEvent::RequestRemove("kumo".to_owned()));
        let asked = ui.confirm_remove.as_ref().expect("dialog opens");
        assert_eq!(asked.name, "Kumo");
        assert_eq!(
            asked.source,
            PetSource::Codex,
            "the dialog names Codex's folder"
        );

        ui.apply(&SettingsEvent::RequestRemove("gone".to_owned()));
        assert!(ui.confirm_remove.is_none(), "an unlisted key opens nothing");
    }

    #[test]
    fn both_petdex_and_codex_tiles_offer_remove_but_pip_does_not() {
        assert!(PetSource::Petdex.removable());
        assert!(PetSource::Codex.removable());
        assert!(!PetSource::BuiltIn.removable());

        // The cross is a sibling of each removable tile, never a child of it, so a press on the
        // cross cannot also choose the pet (#220).
        let ui = demo_state("settings-pets", ResolvedTheme::Dark);
        let mut rt = Runtime::new(Demo { ui }, demo_view, SETTINGS_SIZE, Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("settings-pet-remove-pip").is_none());
        assert!(rt.find("settings-pet-remove-boba").is_some());
        assert!(rt.find("settings-pet-remove-kumo").is_some());
        let labels: Vec<String> = rt
            .elements()
            .into_iter()
            .filter_map(|info| info.label)
            .collect();
        assert!(labels.contains(&"Use Pip".to_owned()));
        assert!(labels.contains(&"Use Boba, Petdex".to_owned()));
        assert!(labels.contains(&"Use Kumo, Codex".to_owned()));
        assert!(labels.contains(&"Remove Boba".to_owned()));
    }

    #[test]
    fn the_pet_picker_fits_more_tiles_as_the_window_widens() {
        assert_eq!(pet_columns(400.0), 1);
        assert_eq!(pet_columns(860.0), 4);
        assert_eq!(pet_columns(1920.0), 14);
    }
}
