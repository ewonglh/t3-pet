//! Loads Petdex/Codex-format pets: a folder holding `pet.json` plus a spritesheet, and an
//! optional gaze sheet.
//!
//! The format is not ours, so parsing stays here and unknown fields are ignored: a pet made for
//! another app should load rather than fail validation. See `docs/pets.md` for where to get pets
//! and what may be committed (never third-party art).

#![forbid(unsafe_code)]

pub mod catalogue;
pub mod thumbnails;

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// `pet.json`, as Petdex and Codex write it. Fields are camelCase on disk; unknown ones are
/// ignored so a newer pet still loads.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PetManifest {
    /// The folder name other settings refer to, for example `pip`.
    pub id: String,
    /// The name shown in the tray's Pet submenu.
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    /// Relative to the pet's folder.
    pub spritesheet_path: String,
    /// Optional second sheet holding the gaze frames.
    #[serde(default)]
    pub gaze_path: Option<String>,
    /// Frames per second per animation row. A row with no entry plays at
    /// [`DEFAULT_FPS`].
    #[serde(default)]
    pub fps: BTreeMap<String, f32>,
}

/// The frame rate an animation plays at when `pet.json` gives none.
pub const DEFAULT_FPS: f32 = 8.0;

impl PetManifest {
    /// The frame rate for one animation row, falling back to [`DEFAULT_FPS`] and rejecting
    /// nonsense (zero, negative or non-finite values).
    pub fn fps_for(&self, animation: &str) -> f32 {
        self.fps
            .get(animation)
            .copied()
            .filter(|fps| fps.is_finite() && *fps > 0.0)
            .unwrap_or(DEFAULT_FPS)
    }
}

/// A pet folder that passed validation, with the paths already resolved.
#[derive(Clone, Debug)]
pub struct Pet {
    pub dir: PathBuf,
    pub manifest: PetManifest,
    pub spritesheet: PathBuf,
    pub gaze: Option<PathBuf>,
}

/// Why a pet could not be loaded. The message names the file, so the tray can say what is wrong
/// instead of silently falling back to Pip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PetError {
    /// `pet.json` is missing or unreadable.
    Manifest { path: PathBuf, reason: String },
    /// A field is missing or empty: `(field, value)`.
    Invalid { field: &'static str, reason: String },
    /// A file the manifest names does not exist.
    MissingFile { path: PathBuf },
}

impl fmt::Display for PetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PetError::Manifest { path, reason } => {
                write!(f, "{}: {reason}", path.display())
            }
            PetError::Invalid { field, reason } => write!(f, "{field}: {reason}"),
            PetError::MissingFile { path } => write!(f, "missing {}", path.display()),
        }
    }
}

impl std::error::Error for PetError {}

impl Pet {
    /// Reads and validates a pet folder. Reads `pet.json` and checks the files it names; it does
    /// not decode any image, so opening the pet menu stays fast.
    pub fn load(dir: impl AsRef<Path>) -> Result<Pet, PetError> {
        let dir = dir.as_ref().to_path_buf();
        let manifest_path = dir.join("pet.json");
        let text = std::fs::read_to_string(&manifest_path).map_err(|error| PetError::Manifest {
            path: manifest_path.clone(),
            reason: error.to_string(),
        })?;
        let manifest: PetManifest =
            serde_json::from_str(&text).map_err(|error| PetError::Manifest {
                path: manifest_path,
                reason: error.to_string(),
            })?;

        validate(&manifest)?;

        let spritesheet = dir.join(&manifest.spritesheet_path);
        if !spritesheet.is_file() {
            return Err(PetError::MissingFile { path: spritesheet });
        }
        let gaze = manifest.gaze_path.as_ref().map(|name| dir.join(name));
        if let Some(path) = &gaze
            && !path.is_file()
        {
            return Err(PetError::MissingFile { path: path.clone() });
        }

        Ok(Pet {
            dir,
            manifest,
            spritesheet,
            gaze,
        })
    }

    /// Decodes the spritesheet. Phase 0 has no caller; the sprite renderer takes this path.
    pub fn spritesheet_image(&self) -> Result<image::RgbaImage, image::ImageError> {
        image::open(&self.spritesheet).map(|image| image.to_rgba8())
    }

    /// The folder name, which is what settings store.
    pub fn id(&self) -> &str {
        &self.manifest.id
    }
}

/// True when a manifest path is absolute on any platform, not just this one. A pet folder must
/// never point outside itself, and a manifest written on one OS is read on another, so
/// `Path::is_absolute` alone is not enough: it misses `C:/x` on Unix and `/x` on Windows.
fn is_absolute_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive_prefixed = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\');
    Path::new(path).is_absolute()
        || path.starts_with('/')
        || path.starts_with('\\')
        || drive_prefixed
}

fn validate(manifest: &PetManifest) -> Result<(), PetError> {
    let invalid = |field: &'static str, reason: &str| PetError::Invalid {
        field,
        reason: reason.to_owned(),
    };
    if manifest.id.trim().is_empty() {
        return Err(invalid("id", "must not be empty"));
    }
    if manifest.id.contains(['/', '\\']) || manifest.id.starts_with('.') {
        return Err(invalid("id", "must be a plain folder name"));
    }
    if manifest.display_name.trim().is_empty() {
        return Err(invalid("displayName", "must not be empty"));
    }
    if manifest.spritesheet_path.trim().is_empty() {
        return Err(invalid("spritesheetPath", "must not be empty"));
    }
    if is_absolute_path(&manifest.spritesheet_path) {
        return Err(invalid(
            "spritesheetPath",
            "must be relative to the pet folder",
        ));
    }
    if let Some(gaze) = &manifest.gaze_path
        && is_absolute_path(gaze)
    {
        return Err(invalid("gazePath", "must be relative to the pet folder"));
    }
    Ok(())
}

/// The animations a pet's sheet is known to hold, in row order. A pet with fewer rows plays the
/// closest one it has. This is the vocabulary the status source maps a [`PetState`] onto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Animation {
    Idle,
    RunningRight,
    RunningLeft,
    Waving,
    Jumping,
    Failed,
    Waiting,
    Running,
    Review,
}

impl Animation {
    /// The row name `pet.json`'s `fps` map uses.
    pub fn row(self) -> &'static str {
        match self {
            Animation::Idle => "idle",
            Animation::RunningRight => "running-right",
            Animation::RunningLeft => "running-left",
            Animation::Waving => "waving",
            Animation::Jumping => "jumping",
            Animation::Failed => "failed",
            Animation::Waiting => "waiting",
            Animation::Running => "running",
            Animation::Review => "review",
        }
    }

    /// The animation a pet state settles into, so state to sheet row has one home.
    pub fn for_state(state: t3pet_core::PetState) -> Animation {
        use t3pet_core::PetState;
        match state {
            PetState::Live | PetState::Working => Animation::Running,
            PetState::Idle => Animation::Idle,
            PetState::Waiting => Animation::Waiting,
            PetState::Done => Animation::Waving,
            PetState::Error => Animation::Failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn every_pet_state_maps_to_an_animation_row() {
        for state in t3pet_core::PetState::ALL {
            assert!(!Animation::for_state(state).row().is_empty());
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "t3pet-petdex-{name}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_manifest(dir: &Path, json: &str) {
        std::fs::write(dir.join("pet.json"), json).unwrap();
    }

    fn write_png(path: &Path, width: u32, height: u32) {
        let image = image::RgbaImage::from_pixel(width, height, image::Rgba([10, 20, 30, 255]));
        image.save(path).unwrap();
    }

    const PIP: &str = r#"{
        "id": "pip",
        "displayName": "Pip",
        "description": "A small, cheerful screen-faced robot.",
        "spritesheetPath": "spritesheet.png",
        "gazePath": "gaze.png",
        "fps": { "idle": 5, "running": 10 }
    }"#;

    #[test]
    fn loads_the_built_in_pip() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/pets/pip");
        let pet = Pet::load(&dir).unwrap();
        assert_eq!(pet.id(), "pip");
        assert_eq!(pet.manifest.display_name, "Pip");
        assert_eq!(pet.manifest.fps_for("idle"), 5.0);
        assert_eq!(pet.manifest.fps_for("unknown-row"), DEFAULT_FPS);
        assert!(pet.gaze.is_some(), "Pip ships a gaze sheet");
        let image = pet.spritesheet_image().unwrap();
        assert!(image.width() > 0 && image.height() > 0);
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let dir = temp_dir("unknown");
        write_png(&dir.join("spritesheet.png"), 1, 1);
        write_manifest(
            &dir,
            r#"{"id":"pip","displayName":"Pip","spritesheetPath":"spritesheet.png","futureField":true}"#,
        );
        let pet = Pet::load(&dir).unwrap();
        assert_eq!(pet.id(), "pip");
        assert!(pet.gaze.is_none());
        assert_eq!(pet.manifest.fps_for("idle"), DEFAULT_FPS);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_spritesheet_is_reported_with_its_path() {
        let dir = temp_dir("missing");
        write_manifest(&dir, PIP);
        write_png(&dir.join("gaze.png"), 1, 1);
        let error = Pet::load(&dir).unwrap_err();
        assert!(matches!(error, PetError::MissingFile { .. }), "{error}");
        assert!(error.to_string().contains("spritesheet.png"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_id_is_rejected() {
        let dir = temp_dir("empty-id");
        write_png(&dir.join("spritesheet.png"), 1, 1);
        write_manifest(
            &dir,
            r#"{"id":" ","displayName":"Pip","spritesheetPath":"spritesheet.png"}"#,
        );
        assert_eq!(
            Pet::load(&dir).unwrap_err(),
            PetError::Invalid {
                field: "id",
                reason: "must not be empty".into()
            }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_absolute_spritesheet_path_is_rejected() {
        let dir = temp_dir("absolute");
        write_manifest(
            &dir,
            r#"{"id":"pip","displayName":"Pip","spritesheetPath":"C:/elsewhere/spritesheet.png"}"#,
        );
        assert!(matches!(
            Pet::load(&dir).unwrap_err(),
            PetError::Invalid {
                field: "spritesheetPath",
                ..
            }
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_unix_absolute_spritesheet_path_is_rejected() {
        let dir = temp_dir("absolute-unix");
        write_manifest(
            &dir,
            r#"{"id":"pip","displayName":"Pip","spritesheetPath":"/etc/passwd"}"#,
        );
        assert!(matches!(
            Pet::load(&dir).unwrap_err(),
            PetError::Invalid {
                field: "spritesheetPath",
                ..
            }
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_backslash_drive_spritesheet_path_is_rejected() {
        let dir = temp_dir("absolute-backslash");
        write_manifest(
            &dir,
            r#"{"id":"pip","displayName":"Pip","spritesheetPath":"C:\\x"}"#,
        );
        assert!(matches!(
            Pet::load(&dir).unwrap_err(),
            PetError::Invalid {
                field: "spritesheetPath",
                ..
            }
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_json_names_the_manifest() {
        let dir = temp_dir("broken");
        write_manifest(&dir, "{ not json");
        let error = Pet::load(&dir).unwrap_err();
        assert!(matches!(error, PetError::Manifest { .. }));
        assert!(error.to_string().contains("pet.json"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
