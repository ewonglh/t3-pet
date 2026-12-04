//! The settings window's app side: its state, the changes it applies to the pet, and the two
//! things only the app can do (deleting a pet folder, registering a login item).

use std::path::PathBuf;

use rune::{AppHandle, Cx, El, Key, KeyEvent, OverlayHandle, Tx};
use t3pet_core::pet_model::{self, ListedPet};
use t3pet_core::settings::{self, Settings};
use t3pet_ui::settings::{
    self as ui, PetSource, PetTile, SEARCH_KEY, SettingsEvent, SettingsSnapshot, SettingsUi,
};

use crate::pet::Pet;

pub struct SettingsWindow {
    pub ui: SettingsUi,
    overlay: OverlayHandle<Pet>,
    settings_path: PathBuf,
    me: AppHandle<SettingsWindow>,
}

impl SettingsWindow {
    pub fn new(
        settings: Settings,
        system_dark: bool,
        overlay: OverlayHandle<Pet>,
        settings_path: PathBuf,
        me: AppHandle<SettingsWindow>,
    ) -> Self {
        Self {
            ui: SettingsUi::new(settings, system_dark),
            overlay,
            settings_path,
            me,
        }
    }

    /// The app's copy of the settings and folders, pushed when the window opens and after every
    /// change the tray or the menu makes.
    pub fn sync(&mut self, snapshot: SettingsSnapshot) {
        self.ui.sync(snapshot);
    }

    pub fn on_event(&mut self, event: SettingsEvent) {
        match &event {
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

    /// Writes the settings file here as well, so a removal survives even if no mounted pet ever
    /// reads the change. `Pet` writes it too; the last write is the same settings.
    fn write(&self) {
        if !settings::write_settings(&self.settings_path, &self.ui.settings) {
            eprintln!("t3-pet: could not save settings; the change lasts until quit");
        }
    }
}

pub fn view(s: &SettingsWindow, _: &mut Cx<SettingsWindow>) -> El {
    ui::view(
        &s.ui,
        SettingsWindow::on_event,
        |window: &mut SettingsWindow| &mut window.ui.query_edit,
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
