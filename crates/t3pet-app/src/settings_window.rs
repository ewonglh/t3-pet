//! The settings window's app side: its state, the changes it applies to the pet, and the two
//! things only the app can do (deleting a pet folder, registering a login item).

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use rune::{AppHandle, Cx, El, Key, KeyEvent, OverlayHandle, Pixels, Tx};
use t3pet_core::pet_model::{self, ListedPet};
use t3pet_core::settings::{self, Settings};
use t3pet_core::shell::UpdateState;
use t3pet_petdex::catalogue::{self as petdex, CataloguePet};
use t3pet_petdex::thumbnails::{self, Thumbnail};
use t3pet_platform::open_url;
use t3pet_status::{HttpExchanger, Pairing, PairingError, PairingStore, pair_with};
use t3pet_ui::settings::{
    self as ui, ConnectionStatus, ConnectionView, PetSource, PetTab, PetTile, SEARCH_KEY,
    SettingsEvent, SettingsSnapshot, SettingsUi,
};

use crate::backend::BackendIn;
use crate::cipher::pairing_cipher;
use crate::pet::Pet;
use crate::preview::{self, Mode};
use crate::update;

/// How many thumbnails download at once, so scrolling a page does not flood the network.
const THUMB_ACTIVE: usize = 3;

/// Pip's sheet, compiled into the exe. The tray icon and the pet tile both cut frame 0 from it.
pub const PIP_SHEET: &[u8] = include_bytes!("../../../assets/pets/pip/spritesheet.png");

pub struct SettingsWindow {
    pub ui: SettingsUi,
    /// Production, or the validated preview profile every guarded action checks.
    mode: Mode,
    overlay: OverlayHandle<Pet>,
    settings_path: PathBuf,
    me: AppHandle<SettingsWindow>,
    /// Where pairing commands go: the backend thread owns the live source and rebuilds it.
    backend: Sender<BackendIn>,
    /// T3 Code's HTTP base for a bare token.
    base_url: String,
    /// Slugs waiting for a thumbnail, and how many downloads are in flight.
    thumb_queue: VecDeque<String>,
    thumb_active: usize,
    /// Slugs already queued this session, successful or not.
    thumb_tried: HashSet<String>,
    thumbs_dir: PathBuf,
    /// Pet previews already attempted this session, keyed as the tiles are, so a sync does not
    /// re-decode a sheet and a folder that cannot be read is not retried on every refresh.
    pet_thumbs_tried: HashSet<String>,
}

impl SettingsWindow {
    #[allow(clippy::too_many_arguments)] // one window's fixed collaborators
    pub fn new(
        settings: Settings,
        system_dark: bool,
        overlay: OverlayHandle<Pet>,
        settings_path: PathBuf,
        me: AppHandle<SettingsWindow>,
        connection: ConnectionView,
        backend: Sender<BackendIn>,
        base_url: String,
        mode: Mode,
    ) -> Self {
        let thumbs_dir = settings_path.parent().map_or_else(
            || PathBuf::from("petdex-thumbs"),
            |dir| dir.join("petdex-thumbs"),
        );
        let mut ui = SettingsUi::new(settings, system_dark);
        ui.connection.set_view(connection);
        if mode.is_preview() {
            // About shows the preview limit in place of the update controls. No check is ever
            // started from a preview.
            ui.update_enabled = false;
            ui.update_off = preview::UPDATES_OFF.to_owned();
        }
        Self {
            ui,
            mode,
            overlay,
            settings_path,
            me,
            backend,
            base_url,
            thumb_queue: VecDeque::new(),
            thumb_active: 0,
            thumb_tried: HashSet::new(),
            thumbs_dir,
            pet_thumbs_tried: HashSet::new(),
        }
    }

    /// The backend's view of the pairing: the chip, the run-only note and a failure message.
    pub fn set_connection(&mut self, view: ConnectionView) {
        self.ui.connection.busy = view.status == ConnectionStatus::Connecting;
        self.ui.connection.set_view(view);
    }

    /// Preview only: whether a removal names a pet inside the fixture pet folder this profile
    /// validated. Production keeps the existing root-relative rule in `pet_model::remove_pet`.
    fn may_remove(&self, key: &str) -> bool {
        let Some(profile) = self.mode.profile() else {
            return true;
        };
        self.mode
            .pet_roots()
            .iter()
            .filter(|root| profile.is_inside(root))
            .any(|root| root.join(key).exists())
    }

    fn data_dir(&self) -> PathBuf {
        self.settings_path
            .parent()
            .map_or_else(|| PathBuf::from("t3-pet"), Path::to_path_buf)
    }

    /// Exchanges what was pasted off the UI thread, saves the access token encrypted, then hands
    /// the pairing to the backend, which rebuilds the live source. The pasted value never reaches
    /// the element tree: the field is secure.
    fn pair(&mut self, raw: String) {
        if self.mode.is_preview() {
            // No exchange, no saved token, no socket: only the reason is shown.
            self.ui.connection.message = Some(preview::PAIRING_OFF.to_owned());
            return;
        }
        if self.ui.connection.busy {
            return;
        }
        self.ui.apply(&SettingsEvent::PairToken(raw.clone()));
        let dir = self.data_dir();
        let base = self.base_url.clone();
        let backend = self.backend.clone();
        let me = self.me.clone();
        let spawned = rune::task::spawn("t3pet pair", move || {
            let store = PairingStore::in_dir(&dir, pairing_cipher(), &base);
            let result = pair_with(&HttpExchanger, &base, &raw).and_then(|pairing| {
                if store.save(&pairing) {
                    Ok(pairing)
                } else {
                    Err(PairingError::save())
                }
            });
            match &result {
                Ok(pairing) => {
                    let _ = backend.send(BackendIn::Pairing(Ok(pairing.clone())));
                }
                Err(error) => {
                    let _ = backend.send(BackendIn::Pairing(Err(error.message.clone())));
                }
            }
            me.update(move |window, _| window.finish_pair(result));
        });
        if spawned.is_err() {
            self.ui.connection.busy = false;
            self.ui.connection.message = Some("Could not start the pairing.".to_owned());
        }
    }

    fn finish_pair(&mut self, result: Result<Pairing, PairingError>) {
        match result {
            Ok(_) => {
                self.ui.connection.input.replace_text(String::new());
                self.ui.connection.message = None;
            }
            Err(error) => {
                self.ui.connection.busy = false;
                self.ui.connection.message = Some(error.message);
            }
        }
    }

    /// Forgets the pairing and goes back to the database poller alone. A test run's in-memory
    /// pairing is dropped without touching any saved file.
    fn unpair(&mut self) {
        if self.mode.is_preview() {
            self.ui.connection.message = Some(preview::PAIRING_OFF.to_owned());
            return;
        }
        if self.ui.connection.via_env {
            let _ = self.backend.send(BackendIn::Unpair);
            self.ui.apply(&SettingsEvent::Unpair);
            return;
        }
        // The Secret Service can block or prompt, so forget the stored token off the UI thread
        // just like `pair` saves it.
        let dir = self.data_dir();
        let base = self.base_url.clone();
        let backend = self.backend.clone();
        let me = self.me.clone();
        let spawned = rune::task::spawn("t3pet unpair", move || {
            let store = PairingStore::in_dir(&dir, pairing_cipher(), &base);
            if !store.remove() {
                eprintln!("t3-pet: could not remove the saved pairing");
            }
            let _ = backend.send(BackendIn::Unpair);
            me.update(move |window, _| window.finish_unpair());
        });
        if spawned.is_err() {
            self.ui.connection.message = Some("Could not start unpairing.".to_owned());
        }
    }

    fn finish_unpair(&mut self) {
        self.ui.apply(&SettingsEvent::Unpair);
    }

    fn retry(&mut self) {
        if self.mode.is_preview() {
            self.ui.connection.message = Some(preview::PAIRING_OFF.to_owned());
            return;
        }
        let _ = self.backend.send(BackendIn::Retry);
        self.ui.apply(&SettingsEvent::Retry);
    }

    /// The app's copy of the settings and folders, pushed when the window opens and after every
    /// change the tray or the menu makes. Also starts any pet preview the tiles are missing.
    pub fn sync(&mut self, snapshot: SettingsSnapshot) {
        self.ui.sync(snapshot);
        self.ensure_pet_thumbs();
    }

    /// Loads frame 0 of each installed pet's sheet off the UI thread, once per key, and drops the
    /// previews of folders that are gone. A sheet that cannot be read keeps its paw.
    fn ensure_pet_thumbs(&mut self) {
        let live: Vec<String> = self
            .ui
            .pets
            .iter()
            .map(|pet| {
                pet.key
                    .clone()
                    .unwrap_or_else(|| ui::PIP_THUMB_KEY.to_owned())
            })
            .collect();
        self.ui.pet_thumbs.retain(|key, _| live.contains(key));
        self.pet_thumbs_tried.retain(|key| live.contains(key));
        for key in live {
            if self.pet_thumbs_tried.contains(&key) {
                continue;
            }
            self.pet_thumbs_tried.insert(key.clone());
            let folder = if key == ui::PIP_THUMB_KEY {
                None
            } else {
                Some(key.clone())
            };
            let finished = key.clone();
            let me = self.me.clone();
            let roots = self.mode.pet_roots();
            let spawned = rune::task::spawn("t3pet pet thumbnail", move || {
                let result = load_pet_thumb_in(&roots, folder.as_deref());
                me.update(move |window, _| window.finish_pet_thumb(finished, result));
            });
            if spawned.is_err() {
                self.pet_thumbs_tried.remove(&key);
                eprintln!("t3-pet: could not start a pet preview");
            }
        }
    }

    fn finish_pet_thumb(&mut self, key: String, result: Result<Thumbnail, String>) {
        if let Ok(thumb) = result {
            self.ui.pet_thumbs.insert(
                key,
                Pixels::from_rgba(thumb.width, thumb.height, thumb.rgba),
            );
        }
    }

    /// Turns the About pane's update controls on, or off with the reason this copy may not check.
    pub fn set_update(&mut self, enabled: bool, off: String) {
        self.ui.update_enabled = enabled;
        self.ui.update_off = off;
        self.set_update_state(UpdateState::initial());
    }

    /// Records an updater state, both for About and for the tray's row, which the pet redraws.
    fn set_update_state(&mut self, state: UpdateState) {
        if self.ui.update == state {
            return;
        }
        self.ui.update = state.clone();
        self.overlay.update(move |pet, _| pet.set_update(state));
    }

    pub fn on_event(&mut self, event: SettingsEvent) {
        match &event {
            SettingsEvent::CheckUpdate => self.check_update(),
            SettingsEvent::DownloadUpdate => self.download_update(),
            SettingsEvent::RestartUpdate => {
                if self.mode.is_preview() {
                    return;
                }
                // The new exe starts after this app quits (see `update::spawn_self`).
                self.overlay.update(|pet, _| pet.restart_for_update());
            }
            SettingsEvent::ConfirmRemove => {
                let Some(tile) = self.ui.confirm_remove.clone() else {
                    self.ui.apply(&event);
                    return;
                };
                let Some(key) = tile.key.clone() else {
                    self.ui.apply(&event);
                    return;
                };
                self.ui.apply(&event);
                self.remove(&key, tile);
            }
            SettingsEvent::SetLaunchAtLogin(on) => {
                let target = *on;
                if self.ui.apply(&event) {
                    self.push();
                    self.set_login_item(target);
                }
            }
            SettingsEvent::SetPetTab(PetTab::Browse) => {
                self.ui.apply(&event);
                self.ensure_catalogue(false);
            }
            SettingsEvent::RefreshCatalogue => {
                self.ui.browse.notice = None;
                self.ensure_catalogue(true);
            }
            SettingsEvent::InstallPet(slug) => self.install(slug),
            SettingsEvent::ThumbsVisible(slugs) => self.thumbs_visible(slugs),
            SettingsEvent::PairToken(raw) => self.pair(raw.clone()),
            SettingsEvent::Unpair => self.unpair(),
            SettingsEvent::Retry => self.retry(),
            SettingsEvent::OpenPetdex(slug) => {
                if self.mode.is_preview() {
                    // No shell hand-off: a preview opens no URL at all.
                    self.ui.browse.notice = None;
                    self.ui.browse.error = Some(preview::OPEN_OFF.to_owned());
                    return;
                }
                if let Some(url) = petdex::pet_page_url(slug)
                    && let Err(error) = open_url(&url)
                {
                    eprintln!("t3-pet: could not open the pet's page: {error}");
                }
            }
            _ => {
                if self.ui.apply(&event) {
                    self.push();
                }
            }
        }
    }

    /// `/` focuses the search field; Escape closes the remove dialog first.
    pub fn on_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.ui.confirm_remove.is_some() && event.key == Key::Escape {
            self.ui.apply(&SettingsEvent::CancelRemove);
            tx.instant();
            return true;
        }
        if !self.ui.query_edit.focused && matches!(&event.key, Key::Text(text) if text == "/") {
            self.ui.query_edit.focused = true;
            tx.focus(SEARCH_KEY, true);
            tx.instant();
            return true;
        }
        false
    }

    fn push(&self) {
        let settings = self.ui.settings.clone();
        self.overlay
            .update(move |pet, _| pet.apply_settings(settings));
    }

    fn set_login_item(&mut self, target: bool) {
        if self.mode.is_preview() {
            // A preview never registers, removes or edits a startup item: the switch goes back
            // and the reason is shown where Task Manager's approval note would be.
            self.ui.settings.launch_at_login = !target;
            self.ui.login_note = Some(preview::LOGIN_ITEM_OFF.to_owned());
            self.push();
            return;
        }
        let me = self.me.clone();
        let spawned = rune::task::spawn("t3pet login item", move || {
            let result = rune::set_login_item(target);
            me.update(move |window, _| {
                match result {
                    Ok(status) => {
                        window.ui.settings.launch_at_login = status.is_enabled();
                        window.ui.login_note = match status {
                            rune::LoginItemStatus::RequiresApproval => Some(
                                "Waiting for approval in Task Manager, Startup apps.".to_owned(),
                            ),
                            rune::LoginItemStatus::Unsupported => {
                                Some("This system does not support launch at login.".to_owned())
                            }
                            _ => None,
                        };
                    }
                    Err(error) => {
                        window.ui.settings.launch_at_login = !target;
                        window.ui.login_note = Some(format!("Could not change it: {error}"));
                    }
                }
                window.push();
            });
        });
        if spawned.is_err() {
            self.ui.login_note = Some("Could not change it.".to_owned());
        }
    }

    /// Checks GitHub off the UI thread and pushes the new state into About.
    fn check_update(&mut self) {
        if self.mode.is_preview()
            || !self.ui.update.about(true, "").can_check
            || !self.ui.update_enabled
        {
            return;
        }
        self.set_update_state(UpdateState::checking());
        let me = self.me.clone();
        let spawned = rune::task::spawn("t3pet update check", move || {
            let state = update::check();
            me.update(move |window, _| window.set_update_state(state));
        });
        if spawned.is_err() {
            self.set_update_state(UpdateState::failed(
                &UpdateState::checking(),
                "Could not start the update check.",
            ));
        }
    }

    /// Downloads the offered release and replaces this exe, off the UI thread. The About pane
    /// shows an indeterminate state meanwhile: self_update has no byte progress to report.
    fn download_update(&mut self) {
        let previous = self.ui.update.clone();
        if self.mode.is_preview()
            || !self.ui.update_enabled
            || !matches!(previous, UpdateState::Available { .. })
        {
            return;
        }
        self.set_update_state(UpdateState::downloading(&previous));
        let me = self.me.clone();
        let spawned = rune::task::spawn("t3pet update download", move || {
            let state = update::download(&previous);
            me.update(move |window, _| window.set_update_state(state));
        });
        if spawned.is_err() {
            self.set_update_state(UpdateState::failed(
                &self.ui.update,
                "Could not start the update download.",
            ));
        }
    }

    fn remove(&mut self, key: &str, tile: PetTile) {
        if self.mode.is_preview() && !self.may_remove(key) {
            self.ui.remove_error = Some(preview::REMOVE_OUTSIDE_OFF.to_owned());
            self.ui.confirm_remove = Some(tile);
            return;
        }
        // The tile's source is the folder the pet was listed from (#164, #165). The picker shows one
        // pet per folder name (a Petdex pet hides a Codex one with the same name), so the source is
        // what sends the delete to the right root: a Codex-only pet is not in Petdex's folder.
        let source = match tile.source {
            PetSource::Petdex => pet_model::PetSource::Petdex,
            PetSource::Codex => pet_model::PetSource::Codex,
            PetSource::BuiltIn => {
                // Pip is compiled in and has no folder; the picker never offers Remove on it.
                self.ui.remove_error = Some("Pip is built in and cannot be removed.".to_owned());
                self.ui.confirm_remove = Some(tile);
                return;
            }
        };
        let roots = self.mode.pet_roots();
        match pet_model::remove_pet(key, &roots, source) {
            Ok(removed) => {
                if self.ui.settings.pet.as_deref() == Some(key) {
                    self.ui.settings.pet = None;
                }
                self.ui
                    .settings
                    .pet_fps
                    .remove(&settings::fps_key_for(Some(&removed.name)));
                // Drop the removed tile, matched by key and source, so exactly the pet whose folder
                // went leaves the picker and nothing else is touched.
                self.ui
                    .pets
                    .retain(|pet| !(pet.key.as_deref() == Some(key) && pet.source == tile.source));
                if self.ui.chosen.as_deref() == Some(key) {
                    self.ui.chosen = None;
                }
                self.overlay.update(|pet, _| pet.pets_changed());
                self.push();
                self.write();
            }
            Err(error) => {
                // Keep the dialog up with the reason, so the reader can cancel or try again.
                self.ui.remove_error = Some(error.to_string());
                self.ui.confirm_remove = Some(tile);
            }
        }
    }

    /// Loads the catalogue the first time Browse is opened, and again on Refresh. The disk cache
    /// keeps a day's copy, so opening the tab twice in a row costs nothing.
    fn ensure_catalogue(&mut self, force: bool) {
        if self.mode.is_preview() {
            // A preview lists the sample pets it carries, so Browse works with no network (#222).
            self.ui.browse.loading = false;
            self.ui.browse.error = None;
            self.ui.browse.set_pets(preview::sample_catalogue());
            return;
        }
        if self.ui.browse.loading {
            return;
        }
        if !force && !self.ui.browse.pets.is_empty() {
            return;
        }
        self.ui.browse.loading = true;
        self.ui.browse.error = None;
        let cache = self
            .settings_path
            .parent()
            .map(|dir| dir.join("petdex-catalogue.json"));
        let me = self.me.clone();
        let spawned = rune::task::spawn("t3pet catalogue", move || {
            let result = load_catalogue(force, cache.as_deref());
            me.update(move |window, _| window.finish_catalogue(result));
        });
        if spawned.is_err() {
            self.ui.browse.loading = false;
            self.ui.browse.error = Some("Could not start the download.".to_owned());
        }
    }

    fn finish_catalogue(&mut self, result: Result<Vec<CataloguePet>, String>) {
        self.ui.browse.loading = false;
        match result {
            Ok(pets) => {
                self.ui.browse.error = None;
                self.ui.browse.set_pets(pets);
            }
            Err(error) => {
                self.ui.browse.error = Some(format!(
                    "Could not load the catalogue: {}",
                    friendly(&error)
                ));
            }
        }
    }

    /// Downloads one pet off the UI thread, then rescans the folders so the new tile appears.
    /// A preview installs from the sample bytes it carries instead of the network (#222).
    fn install(&mut self, slug: &str) {
        if self.ui.browse.installing.is_some() {
            return;
        }
        let Some(pet) = self.ui.browse.pet(slug).cloned() else {
            return;
        };
        let Some(pets_dir) = pet_model::pet_roots().into_iter().next() else {
            self.ui.browse.error = Some("There is no Petdex folder to install into.".to_owned());
            return;
        };
        self.ui.browse.installing = Some(slug.to_owned());
        self.ui.browse.error = None;
        self.ui.browse.notice = None;
        let sample = self.mode.is_preview();
        let me = self.me.clone();
        let spawned = rune::task::spawn("t3pet install pet", move || {
            let result = if sample {
                petdex::install_with(&pet, &pets_dir, preview::sample_fetch)
            } else {
                petdex::install(&pet, &pets_dir)
            };
            me.update(move |window, _| window.finish_install(result));
        });
        if spawned.is_err() {
            self.ui.browse.installing = None;
            self.ui.browse.error = Some("Could not start the download.".to_owned());
        }
    }

    fn finish_install(&mut self, result: Result<petdex::InstalledPet, String>) {
        self.ui.browse.installing = None;
        match result {
            Ok(pet) => {
                self.ui.browse.notice = Some(format!("Installed {}.", pet.name));
                self.ui.browse.error = None;
                self.overlay.update(|pet, _| pet.pets_changed());
            }
            Err(error) => {
                self.ui.browse.error =
                    Some(format!("Could not install that pet: {}", friendly(&error)));
            }
        }
    }

    /// Queues thumbnails for the rows that just scrolled into view. A slug is attempted once per
    /// session, so a broken sheet is not retried on every scroll.
    fn thumbs_visible(&mut self, slugs: &[String]) {
        if self.mode.is_preview() {
            // A preview decodes its one sample thumbnail; there is no network and no queue (#222).
            let fresh: Vec<&String> = slugs
                .iter()
                .filter(|slug| !self.ui.browse.thumbs.contains_key(*slug))
                .collect();
            if fresh.is_empty() {
                return;
            }
            let Ok(thumb) = preview::sample_thumbnail() else {
                return;
            };
            for slug in fresh {
                let pixels = Pixels::from_rgba(thumb.width, thumb.height, thumb.rgba.clone());
                self.ui.browse.thumbs.insert(slug.clone(), pixels);
            }
            return;
        }
        for slug in slugs {
            if self.ui.browse.thumbs.contains_key(slug) || self.thumb_tried.contains(slug) {
                continue;
            }
            self.thumb_tried.insert(slug.clone());
            self.thumb_queue.push_back(slug.clone());
        }
        self.pump_thumbs();
    }

    /// Starts up to [`THUMB_ACTIVE`] thumbnail jobs; only the fetch and decode leave the UI thread.
    fn pump_thumbs(&mut self) {
        while self.thumb_active < THUMB_ACTIVE {
            let Some(slug) = self.thumb_queue.pop_front() else {
                break;
            };
            let Some(pet) = self.ui.browse.pet(&slug).cloned() else {
                continue;
            };
            let dir = self.thumbs_dir.clone();
            let me = self.me.clone();
            let finished = slug.clone();
            self.thumb_active += 1;
            let spawned = rune::task::spawn("t3pet thumb", move || {
                let result = thumbnails::thumbnail(&pet, &dir);
                me.update(move |window, _| window.finish_thumb(finished, result));
            });
            if spawned.is_err() {
                self.thumb_active -= 1;
                eprintln!("t3-pet: could not start a thumbnail download");
            }
        }
    }

    fn finish_thumb(&mut self, slug: String, result: Result<Thumbnail, String>) {
        self.thumb_active = self.thumb_active.saturating_sub(1);
        if let Ok(thumb) = result {
            self.ui.browse.thumbs.insert(
                slug,
                Pixels::from_rgba(thumb.width, thumb.height, thumb.rgba),
            );
        }
        // A failed one keeps its placeholder and is not retried this session.
        self.pump_thumbs();
    }

    /// Writes the settings file here as well, so a removal survives even if no mounted pet ever
    /// reads the change. `Pet` writes it too; the last write is the same settings.
    fn write(&self) {
        if !settings::write_settings(&self.settings_path, &self.ui.settings) {
            eprintln!("t3-pet: could not save settings; the change lasts until quit");
        }
    }
}

pub fn view(s: &SettingsWindow, cx: &mut Cx<SettingsWindow>) -> El {
    let reduced = cx.system_reduced_motion() || s.ui.settings.reduce_motion;
    cx.reduced_motion(reduced);
    let (width, height) = cx.window_size();
    ui::view(
        &s.ui,
        width,
        height,
        SettingsWindow::on_event,
        |window: &mut SettingsWindow| &mut window.ui.query_edit,
        |window: &mut SettingsWindow| &mut window.ui.browse.query_edit,
        |window: &mut SettingsWindow| &mut window.ui.connection.input,
    )
}

pub fn on_key(s: &mut SettingsWindow, event: &KeyEvent, tx: &mut Tx) -> bool {
    s.on_key(event, tx)
}

/// The pet picker's list: Pip first, then each installed folder.
pub fn tiles(installed: &[ListedPet]) -> Vec<PetTile> {
    let mut pets = vec![PetTile {
        key: None,
        name: "Pip".to_owned(),
        source: PetSource::BuiltIn,
    }];
    pets.extend(installed.iter().map(|pet| PetTile {
        key: Some(pet.key.clone()),
        name: pet.name.clone(),
        source: match pet.source {
            pet_model::PetSource::Petdex => PetSource::Petdex,
            pet_model::PetSource::Codex => PetSource::Codex,
        },
    }));
    pets
}

/// Frame 0 of one pet's sheet: Pip's embedded one, or the installed folder's, read from the
/// roots the picker listed. Callers run this off the UI thread.
fn load_pet_thumb_in(roots: &[PathBuf], folder: Option<&str>) -> Result<Thumbnail, String> {
    let sheet: std::borrow::Cow<[u8]> = match folder {
        None => PIP_SHEET.into(),
        Some(folder) => thumbnails::installed_sheet(roots, folder)?.into(),
    };
    thumbnails::decode_thumbnail(&sheet)
}

/// The catalogue from the day cache, else the network, else the stale cache when offline.
fn load_catalogue(force: bool, cache: Option<&Path>) -> Result<Vec<CataloguePet>, String> {
    if !force
        && let Some(cache) = cache
        && let Some(pets) = petdex::read_cache(cache, petdex::CACHE_TTL)
    {
        return Ok(pets);
    }
    match petdex::fetch_catalogue() {
        Ok(catalogue) => {
            if let Some(path) = cache {
                let _ = petdex::write_cache(path, &catalogue.json);
            }
            Ok(catalogue.pets)
        }
        Err(error) => match cache.and_then(petdex::read_cache_any_age) {
            Some(pets) => Ok(pets),
            None => Err(error),
        },
    }
}

fn friendly(error: &str) -> &str {
    if error == "offline" {
        "check your connection and press Refresh."
    } else {
        error
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pip_decodes_a_preview_from_the_embedded_sheet() {
        let thumb = load_pet_thumb_in(&[], None).unwrap();
        assert_eq!(
            (thumb.width, thumb.height),
            (thumbnails::THUMB, thumbnails::THUMB)
        );
        assert_eq!(thumb.rgba.len(), (thumb.width * thumb.height * 4) as usize);
    }
}
