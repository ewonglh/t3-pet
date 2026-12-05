//! The settings window's app side: its state, the changes it applies to the pet, and the two
//! things only the app can do (deleting a pet folder, registering a login item).

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use rune::{AppHandle, Cx, El, Key, KeyEvent, OverlayHandle, Pixels, Tx};
use t3pet_core::pet_model::{self, ListedPet};
use t3pet_core::settings::{self, Settings};
use t3pet_core::shell::UpdateState;
use t3pet_petdex::catalogue::{self as petdex, CataloguePet};
use t3pet_petdex::thumbnails::{self, Thumbnail};
use t3pet_platform::open_url;
use t3pet_ui::settings::{
    self as ui, PetSource, PetTab, PetTile, SEARCH_KEY, SettingsEvent, SettingsSnapshot, SettingsUi,
};

use crate::pet::Pet;
use crate::update;

/// How many thumbnails download at once, so scrolling a page does not flood the network.
const THUMB_ACTIVE: usize = 3;

pub struct SettingsWindow {
    pub ui: SettingsUi,
    overlay: OverlayHandle<Pet>,
    settings_path: PathBuf,
    me: AppHandle<SettingsWindow>,
    /// Slugs waiting for a thumbnail, and how many downloads are in flight.
    thumb_queue: VecDeque<String>,
    thumb_active: usize,
    /// Slugs already queued this session, successful or not.
    thumb_tried: HashSet<String>,
    thumbs_dir: PathBuf,
}

impl SettingsWindow {
    pub fn new(
        settings: Settings,
        system_dark: bool,
        overlay: OverlayHandle<Pet>,
        settings_path: PathBuf,
        me: AppHandle<SettingsWindow>,
    ) -> Self {
        let thumbs_dir = settings_path.parent().map_or_else(
            || PathBuf::from("petdex-thumbs"),
            |dir| dir.join("petdex-thumbs"),
        );
        Self {
            ui: SettingsUi::new(settings, system_dark),
            overlay,
            settings_path,
            me,
            thumb_queue: VecDeque::new(),
            thumb_active: 0,
            thumb_tried: HashSet::new(),
            thumbs_dir,
        }
    }

    /// The app's copy of the settings and folders, pushed when the window opens and after every
    /// change the tray or the menu makes.
    pub fn sync(&mut self, snapshot: SettingsSnapshot) {
        self.ui.sync(snapshot);
    }

    /// Turns the About pane's update controls on, or off with the reason this copy may not check.
    pub fn set_update(&mut self, enabled: bool, off: String) {
        self.ui.update_enabled = enabled;
        self.ui.update_off = off;
        self.ui.update = UpdateState::initial();
    }

    pub fn on_event(&mut self, event: SettingsEvent) {
        match &event {
            SettingsEvent::CheckUpdate => self.check_update(),
            SettingsEvent::DownloadUpdate => self.download_update(),
            SettingsEvent::RestartUpdate => {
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
            SettingsEvent::OpenPetdex(slug) => {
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
        if !self.ui.update.about(true, "").can_check || !self.ui.update_enabled {
            return;
        }
        self.ui.update = UpdateState::checking();
        let me = self.me.clone();
        let spawned = rune::task::spawn("t3pet update check", move || {
            let state = update::check();
            me.update(move |window, _| window.ui.update = state);
        });
        if spawned.is_err() {
            self.ui.update = UpdateState::failed(
                &UpdateState::checking(),
                "Could not start the update check.",
            );
        }
    }

    /// Downloads the offered release and replaces this exe, off the UI thread. The About pane
    /// shows an indeterminate state meanwhile: self_update has no byte progress to report.
    fn download_update(&mut self) {
        let previous = self.ui.update.clone();
        if !self.ui.update_enabled || !matches!(previous, UpdateState::Available { .. }) {
            return;
        }
        self.ui.update = UpdateState::downloading(&previous);
        let me = self.me.clone();
        let spawned = rune::task::spawn("t3pet update download", move || {
            let state = update::download(&previous);
            me.update(move |window, _| window.ui.update = state);
        });
        if spawned.is_err() {
            self.ui.update =
                UpdateState::failed(&self.ui.update, "Could not start the update download.");
        }
    }

    fn remove(&mut self, key: &str, tile: PetTile) {
        match pet_model::remove_pet(key, &pet_model::pet_roots()) {
            Ok(removed) => {
                if self.ui.settings.pet.as_deref() == Some(key) {
                    self.ui.settings.pet = None;
                }
                self.ui
                    .settings
                    .pet_fps
                    .remove(&settings::fps_key_for(Some(&removed.name)));
                self.ui.pets.retain(|pet| pet.key.as_deref() != Some(key));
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
        let me = self.me.clone();
        let spawned = rune::task::spawn("t3pet install pet", move || {
            let result = petdex::install(&pet, &pets_dir);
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
