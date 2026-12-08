//! Preview mode: a guarded, isolated native run for checking the staged Rust port beside the
//! owner's shipped Electron pet.
//!
//! The launcher hands over a fresh temporary root in `T3PET_PREVIEW_ROOT` and points every path
//! the app uses at fixtures inside it. Nothing here trusts that. [`detect`] validates the profile
//! before `windowed` reads or creates any app data, and a refusal exits the process while the
//! owner's real pet keeps running untouched. With no `T3PET_PREVIEW_ROOT` the app is the normal
//! one, on exactly the paths and instance names every earlier release used.
//!
//! These are application guards, not an OS sandbox: they stop this binary's own side effects and
//! say so in the UI. They do not claim to contain a hostile process.
//!
//! The frozen launcher interface this validates:
//!
//! ```text
//! T3PET_PREVIEW_ROOT   <temp>\t3pet-native-preview-…   (absolute, prepared before launch)
//! <root>/preview-profile.json  {"version":1,"purpose":"t3-pet-native-preview"}
//! HOME, USERPROFILE    <root>/home
//! APPDATA              <root>/appdata
//! LOCALAPPDATA         <root>/localappdata
//! T3PET_PETDEX_DIR     <root>/pets
//! T3_STATE_DB          <root>/home/.t3/userdata/statev2.sqlite
//! T3_ENVIRONMENT_ID_FILE  <root>/home/.t3/userdata/environment-id
//! ```

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use t3pet_platform::InstanceNames;

/// The launcher's root variable. Absent means a normal, production run.
pub const ROOT_VAR: &str = "T3PET_PREVIEW_ROOT";
/// The marker the launcher writes inside the root, and the one JSON text it must hold.
pub const MARKER_FILE: &str = "preview-profile.json";
pub const MARKER_PURPOSE: &str = "t3-pet-native-preview";
pub const MARKER_VERSION: u32 = 1;
/// Every launcher root's leaf starts with this, so a stray variable cannot name a real folder.
pub const ROOT_PREFIX: &str = "t3pet-native-preview-";
/// The largest marker this will read: it is one short line.
const MARKER_MAX: u64 = 4096;

/// The separate identity a preview runs under, so Windows groups it apart from the real pet.
pub const APP_ID: &str = "dev.t3.pet.preview";
pub const APP_NAME: &str = "t3-pet-preview";
pub const SETTINGS_NAME: &str = "T3 Pet Preview settings";
/// The tray's second line: what the status is and where it came from.
pub const TRAY_SOURCE: &str = "Preview: sample data from a synthetic database";
/// The tray menu's own first row, so the two icons are never confused.
pub fn tray_label() -> String {
    format!("{APP_NAME} (preview, sample data)")
}

/// Exit code for a refused profile, distinct from a clean quit and from "already running".
pub const EXIT_INVALID_PROFILE: i32 = 3;

// What the UI says where a production action is unavailable in preview. Each names the limit, so
// a reader is never left guessing whether something was sent.
pub const UPDATES_OFF: &str = "Preview mode never checks for or installs updates.";
pub const PAIRING_OFF: &str = "Preview mode: sample data, so pairing and live commands are off.";
pub const CONNECTION_SAMPLE: &str =
    "Preview: sample status from a synthetic database. Nothing is paired.";
pub const CATALOGUE_OFF: &str = "Preview mode: the Petdex catalogue and pet downloads are off.";
pub const LOGIN_ITEM_OFF: &str = "Preview mode does not change startup apps.";
pub const OPEN_OFF: &str = "Preview mode does not open links or T3 Code.";
pub const REMOVE_OUTSIDE_OFF: &str = "Preview mode only removes pets from its own fixture folder.";

/// A profile that failed validation. The text is for the console: it names the path that failed
/// and never reads anything else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub reason: String,
}

impl Refusal {
    fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

/// What the environment says, and what the process would actually use. Tests build these
/// directly; [`Facts::from_process`] reads them once, before any app data is touched.
#[derive(Clone, Debug, Default)]
pub struct Vars {
    pub root: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub user_profile: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
    pub local_appdata: Option<PathBuf>,
    pub petdex_dir: Option<PathBuf>,
    pub state_db: Option<PathBuf>,
    pub environment_id_file: Option<PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub vars: Vars,
    /// `std::env::home_dir()` as it resolves here, which must stay inside the root too.
    pub effective_home: Option<PathBuf>,
    /// `t3pet_core::pet_model::pet_roots()` as it resolves here.
    pub effective_pet_roots: Vec<PathBuf>,
}

impl Facts {
    /// The live environment. Reads variables only: no directory is opened.
    pub fn from_process() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        Self {
            vars: Vars {
                root: var(ROOT_VAR),
                home: var("HOME"),
                user_profile: var("USERPROFILE"),
                appdata: var("APPDATA"),
                local_appdata: var("LOCALAPPDATA"),
                petdex_dir: var("T3PET_PETDEX_DIR"),
                state_db: var("T3_STATE_DB"),
                environment_id_file: var("T3_ENVIRONMENT_ID_FILE"),
            },
            effective_home: std::env::home_dir(),
            effective_pet_roots: t3pet_core::pet_model::pet_roots(),
        }
    }
}

/// The filesystem questions validation asks, kept behind a trait so the whole policy is testable
/// with injected facts and no temporary directories.
pub trait Fs {
    /// The real, existing form of `path`, or `None` when it is not there.
    fn canonical(&self, path: &Path) -> Option<PathBuf>;
    /// A small text file's contents, or `None` when it is missing, too big or not UTF-8.
    fn read_text(&self, path: &Path) -> Option<String>;
}

/// The real filesystem.
pub struct RealFs;

impl Fs for RealFs {
    fn canonical(&self, path: &Path) -> Option<PathBuf> {
        std::fs::canonicalize(path).ok()
    }

    fn read_text(&self, path: &Path) -> Option<String> {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() || meta.len() > MARKER_MAX {
            return None;
        }
        String::from_utf8(std::fs::read(path).ok()?).ok()
    }
}

/// A validated preview profile: every path is absolute, inside the root, and real.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub root: PathBuf,
    /// The remaining launcher paths, checked and kept whole so the accepted set can be printed
    /// or asserted on. Not every one is read by every path in the app.
    pub home: PathBuf,
    pub appdata: PathBuf,
    pub local_appdata: PathBuf,
    pub pets: PathBuf,
    pub state_db: PathBuf,
    pub environment_id_file: PathBuf,
    /// The pet folders the app will list and load from: every effective root, all inside.
    pub pet_roots: Vec<PathBuf>,
}

impl Profile {
    /// One line naming the whole accepted profile, for the console and the Windows checklist. It
    /// prints the fixture paths only: no thread, token or message text exists in a preview.
    pub fn describe(&self) -> String {
        format!(
            "root={} home={} appdata={} localappdata={} pets={} db={} env={} pet_roots={}",
            self.root.display(),
            self.home.display(),
            self.appdata.display(),
            self.local_appdata.display(),
            self.pets.display(),
            self.state_db.display(),
            self.environment_id_file.display(),
            self.pet_roots.len()
        )
    }

    /// Whether `path` is inside the preview root. Both sides go through the same normalisation,
    /// so separators and case do not matter.
    pub fn is_inside(&self, path: &Path) -> bool {
        let (Some(root), Some(child)) = (clean_parts(&self.root), clean_parts(path)) else {
            return false;
        };
        child.len() > root.len() && child.starts_with(root.as_slice())
    }
}

/// The result of looking at the environment.
pub enum Detection {
    /// No preview requested: the normal app, unchanged.
    Production,
    Preview(Box<Profile>),
}

/// The app's mode: production, or one validated preview profile.
#[derive(Clone)]
pub enum Mode {
    Production,
    Preview(Arc<Profile>),
}

impl Mode {
    pub fn is_preview(&self) -> bool {
        matches!(self, Mode::Preview(_))
    }

    pub fn profile(&self) -> Option<&Profile> {
        match self {
            Mode::Preview(profile) => Some(profile),
            Mode::Production => None,
        }
    }

    /// The AppUserModelID, window id and app name. Production keeps `dev.t3.pet` exactly.
    pub fn app_id(&self) -> &'static str {
        if self.is_preview() {
            APP_ID
        } else {
            "dev.t3.pet"
        }
    }

    pub fn app_name(&self) -> &'static str {
        if self.is_preview() {
            APP_NAME
        } else {
            "t3-pet"
        }
    }

    pub fn settings_name(&self) -> &'static str {
        if self.is_preview() {
            SETTINGS_NAME
        } else {
            "T3 Pet settings"
        }
    }

    /// This machine's T3 environment id, or `None`. Production reads the one file the status
    /// crate names; a preview reads only the path validation accepted, through the same reader,
    /// so the parsing rule stays in one crate and no user-data path is re-derived here.
    pub fn environment_id(&self) -> Option<String> {
        match self {
            Mode::Production => t3pet_status::read_environment_id(),
            Mode::Preview(profile) => {
                t3pet_status::read_environment_id_from(&profile.environment_id_file)
                    .map(|id| id.trim().to_owned())
                    .filter(|id| !id.is_empty())
            }
        }
    }

    /// The pet folders to list and load from. Production reads the environment each time, as it
    /// always has; a preview is pinned to the roots validation accepted.
    pub fn pet_roots(&self) -> Vec<PathBuf> {
        match self {
            Mode::Production => t3pet_core::pet_model::pet_roots(),
            Mode::Preview(profile) => profile.pet_roots.clone(),
        }
    }

    /// Settings, cards and the petdex cache. Preview stays under its own root even if a variable
    /// were changed after validation.
    pub fn data_dir(&self) -> PathBuf {
        match self {
            Mode::Production => crate::data_dir(),
            Mode::Preview(profile) => profile.appdata.join("t3-pet"),
        }
    }

    /// The single-instance names. Production keeps `Local\dev.t3.pet.*`; a preview gets its own
    /// namespace, so it can never wake, block or be woken by the owner's real pet.
    pub fn instance_names(&self) -> InstanceNames {
        match self {
            Mode::Production => InstanceNames::production(),
            Mode::Preview(profile) => InstanceNames::for_preview_root(&profile.root),
        }
    }
}

impl From<Detection> for Mode {
    fn from(detection: Detection) -> Self {
        match detection {
            Detection::Production => Mode::Production,
            Detection::Preview(profile) => Mode::Preview(Arc::new(*profile)),
        }
    }
}

/// Validates the preview profile, or says it is a production run. Fails closed: any doubt about a
/// path is a refusal, and nothing outside the root is read on the way to one.
pub fn detect(facts: &Facts, fs: &dyn Fs) -> Result<Detection, Refusal> {
    let Some(root) = facts.vars.root.as_deref() else {
        return Ok(Detection::Production);
    };
    let root_parts = clean_parts(root)
        .ok_or_else(|| Refusal::new(format!("{ROOT_VAR} is not an absolute, plain path")))?;
    if !is_preview_leaf(root) {
        return Err(Refusal::new(format!(
            "{ROOT_VAR} must end in a {ROOT_PREFIX}… folder"
        )));
    }

    // The marker first: a stray variable with no prepared profile is refused before any other
    // path is touched or read.
    let marker = fs
        .read_text(&root.join(MARKER_FILE))
        .ok_or_else(|| Refusal::new(format!("no readable {MARKER_FILE} in the preview root")))?;
    if !valid_marker(&marker) {
        return Err(Refusal::new(format!(
            "{MARKER_FILE} is not the marker this build expects"
        )));
    }

    // Every path the app will use: present, absolute, plain and lexically inside the root.
    let home = required(&facts.vars.home, "HOME", &root_parts)?;
    let user_profile = required(&facts.vars.user_profile, "USERPROFILE", &root_parts)?;
    if clean_parts(&home) != clean_parts(&user_profile) {
        return Err(Refusal::new("HOME and USERPROFILE are not the same folder"));
    }
    let appdata = required(&facts.vars.appdata, "APPDATA", &root_parts)?;
    let local_appdata = required(&facts.vars.local_appdata, "LOCALAPPDATA", &root_parts)?;
    let pets = required(&facts.vars.petdex_dir, "T3PET_PETDEX_DIR", &root_parts)?;
    let state_db = required(&facts.vars.state_db, "T3_STATE_DB", &root_parts)?;
    let environment_id_file = required(
        &facts.vars.environment_id_file,
        "T3_ENVIRONMENT_ID_FILE",
        &root_parts,
    )?;

    // What the process would really use must be inside as well: the effective home and every
    // pet folder. These are what the app reads, so a launcher that missed one is refused here.
    let effective_home = facts
        .effective_home
        .as_deref()
        .ok_or_else(|| Refusal::new("there is no effective home folder"))?;
    inside(effective_home, &root_parts, "the effective home folder")?;
    if facts.effective_pet_roots.is_empty() {
        return Err(Refusal::new("there is no effective pet folder"));
    }
    for pet_root in &facts.effective_pet_roots {
        inside(pet_root, &root_parts, "an effective pet folder")?;
    }

    // Real paths: resolve each, so a symlink or junction leading out of the root is refused. Only
    // paths that already passed the lexical check are resolved.
    let root_real = fs
        .canonical(root)
        .ok_or_else(|| Refusal::new("the preview root does not exist"))?;
    let root_real = clean_parts(&root_real)
        .ok_or_else(|| Refusal::new("the preview root has no plain real path"))?;
    let real = |path: &Path, name: &str| -> Result<PathBuf, Refusal> {
        let resolved = fs
            .canonical(path)
            .ok_or_else(|| Refusal::new(format!("{name} does not exist")))?;
        let resolved = plain(&resolved);
        inside(&resolved, &root_real, name)?;
        Ok(resolved)
    };
    real(&home, "HOME")?;
    real(&appdata, "APPDATA")?;
    real(&local_appdata, "LOCALAPPDATA")?;
    real(&pets, "T3PET_PETDEX_DIR")?;
    real(&state_db, "T3_STATE_DB")?;
    let environment_id_file = real(&environment_id_file, "T3_ENVIRONMENT_ID_FILE")?;
    real(effective_home, "the effective home folder")?;
    // A pet folder that a fixture set does not create is normal (Pip is compiled in), so it is
    // resolved only when it is there. Its lexical path was already proved to be inside the root,
    // and a symlink out of the root is still refused by `real`.
    let mut pet_roots = Vec::with_capacity(facts.effective_pet_roots.len());
    let pet_folder = "an effective pet folder";
    for pet_root in &facts.effective_pet_roots {
        if fs.canonical(pet_root).is_some() {
            pet_roots.push(real(pet_root, pet_folder)?);
        } else {
            pet_roots.push(plain(pet_root));
        }
    }

    Ok(Detection::Preview(Box::new(Profile {
        root: plain(root),
        home,
        appdata,
        local_appdata,
        pets,
        state_db,
        environment_id_file,
        pet_roots,
    })))
}

/// The marker's JSON, exactly as the launcher writes it. Only the tests need the exact text, so a
/// shipped build that never validates carries no copy of it.
#[cfg(test)]
pub fn marker_text() -> String {
    format!(r#"{{"version":{MARKER_VERSION},"purpose":"{MARKER_PURPOSE}"}}"#)
}

fn valid_marker(text: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text.trim()) else {
        return false;
    };
    value.get("version").and_then(serde_json::Value::as_u64) == Some(u64::from(MARKER_VERSION))
        && value.get("purpose").and_then(serde_json::Value::as_str) == Some(MARKER_PURPOSE)
}

fn is_preview_leaf(root: &Path) -> bool {
    root.file_name().is_some_and(|name| {
        name.to_string_lossy()
            .to_lowercase()
            .starts_with(ROOT_PREFIX)
    })
}

/// One path the launcher must have set, checked lexically against the root before it is resolved.
fn required(
    value: &Option<PathBuf>,
    name: &str,
    root_parts: &[String],
) -> Result<PathBuf, Refusal> {
    let path = value
        .as_deref()
        .ok_or_else(|| Refusal::new(format!("{name} is not set")))?;
    inside(path, root_parts, name)?;
    Ok(plain(path))
}

fn inside(path: &Path, root_parts: &[String], name: &str) -> Result<(), Refusal> {
    let parts = clean_parts(path)
        .ok_or_else(|| Refusal::new(format!("{name} is not an absolute, plain path")))?;
    if parts.len() <= root_parts.len() || !parts.starts_with(root_parts) {
        return Err(Refusal::new(format!("{name} is outside the preview root")));
    }
    Ok(())
}

/// Lower-cased path components, refusing anything with `..` in it rather than normalising it
/// away: a launcher has no reason to write one, and a real folder that does is not trusted.
fn clean_parts(path: &Path) -> Option<Vec<String>> {
    let path = plain(path);
    if !path.is_absolute() {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => parts.push(
                prefix
                    .as_os_str()
                    .to_string_lossy()
                    .replace('/', "\\")
                    .to_lowercase(),
            ),
            Component::RootDir | Component::CurDir => {}
            Component::Normal(name) => parts.push(name.to_string_lossy().to_lowercase()),
            Component::ParentDir => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts)
}

/// Drops the `\\?\` a canonical Windows path carries, so it compares and displays like the one
/// the launcher wrote.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = r"C:\Temp\t3pet-native-preview-abc123";

    /// A filesystem answer set: which paths exist, and what each resolves to.
    struct MapFs {
        canon: Vec<(String, String)>,
        files: Vec<(String, String)>,
    }

    fn key(path: &Path) -> String {
        path.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    }

    fn real(path: &str) -> String {
        format!(r"\\?\{path}")
    }

    impl MapFs {
        fn prepared(root: &str) -> Self {
            let mut canon = vec![(key(Path::new(root)), real(root))];
            for leaf in [
                "home",
                "appdata",
                "localappdata",
                "pets",
                r"home\.t3\userdata",
                r"home\.t3\userdata\statev2.sqlite",
                r"home\.t3\userdata\environment-id",
                r"home\.codex\pets",
            ] {
                let path = format!(r"{root}\{leaf}");
                canon.push((key(Path::new(&path)), real(&path)));
            }
            Self {
                canon,
                files: vec![(key(&Path::new(root).join(MARKER_FILE)), marker_text())],
            }
        }

        fn bare() -> Self {
            Self {
                canon: Vec::new(),
                files: Vec::new(),
            }
        }

        /// Makes `path` resolve to `target`, as a symlink or junction would.
        fn resolving(&mut self, path: &str, target: &str) {
            let path = key(Path::new(path));
            self.canon.retain(|(known, _)| *known != path);
            self.canon.push((path, real(target)));
        }
    }

    impl Fs for MapFs {
        fn canonical(&self, path: &Path) -> Option<PathBuf> {
            let path = key(path);
            self.canon
                .iter()
                .find(|(known, _)| *known == path)
                .map(|(_, target)| PathBuf::from(target))
        }

        fn read_text(&self, path: &Path) -> Option<String> {
            let path = key(path);
            self.files
                .iter()
                .find(|(known, _)| *known == path)
                .map(|(_, text)| text.clone())
        }
    }

    fn facts_at(root: &str) -> Facts {
        let at = |leaf: &str| PathBuf::from(format!(r"{root}\{leaf}"));
        Facts {
            vars: Vars {
                root: Some(PathBuf::from(root)),
                home: Some(at("home")),
                user_profile: Some(at("home")),
                appdata: Some(at("appdata")),
                local_appdata: Some(at("localappdata")),
                petdex_dir: Some(at("pets")),
                state_db: Some(at(r"home\.t3\userdata\statev2.sqlite")),
                environment_id_file: Some(at(r"home\.t3\userdata\environment-id")),
            },
            effective_home: Some(at("home")),
            effective_pet_roots: vec![at("pets"), at(r"home\.codex\pets")],
        }
    }

    fn expect_preview(facts: &Facts, fs: &MapFs) -> Profile {
        match detect(facts, fs) {
            Ok(Detection::Preview(profile)) => *profile,
            Ok(Detection::Production) => panic!("a preview root was set"),
            Err(refusal) => panic!("refused a prepared profile: {}", refusal.reason),
        }
    }

    fn expect_refusal(facts: &Facts, fs: &MapFs) -> String {
        match detect(facts, fs) {
            Err(refusal) => refusal.reason,
            Ok(_) => panic!("a bad profile was accepted"),
        }
    }

    #[test]
    fn a_prepared_profile_is_accepted() {
        let profile = expect_preview(&facts_at(ROOT), &MapFs::prepared(ROOT));
        assert_eq!(profile.root, PathBuf::from(ROOT));
        assert_eq!(profile.pets, PathBuf::from(format!(r"{ROOT}\pets")));
        assert_eq!(profile.pet_roots.len(), 2);
        assert_eq!(
            profile.state_db,
            PathBuf::from(format!(r"{ROOT}\home\.t3\userdata\statev2.sqlite"))
        );
    }

    #[test]
    fn no_root_variable_is_the_production_app() {
        let mut facts = facts_at(ROOT);
        facts.vars.root = None;
        assert!(matches!(
            detect(&facts, &MapFs::bare()),
            Ok(Detection::Production)
        ));
    }

    #[test]
    fn a_missing_or_wrong_marker_is_refused() {
        let mut fs = MapFs::prepared(ROOT);
        fs.files.clear();
        assert!(expect_refusal(&facts_at(ROOT), &fs).contains(MARKER_FILE));

        let mut fs = MapFs::prepared(ROOT);
        fs.files = vec![(
            key(&Path::new(ROOT).join(MARKER_FILE)),
            r#"{"version":2,"purpose":"t3-pet-native-preview"}"#.to_owned(),
        )];
        assert!(expect_refusal(&facts_at(ROOT), &fs).contains("marker"));

        let mut fs = MapFs::prepared(ROOT);
        fs.files = vec![(
            key(&Path::new(ROOT).join(MARKER_FILE)),
            r#"{"version":1,"purpose":"something-else"}"#.to_owned(),
        )];
        assert!(expect_refusal(&facts_at(ROOT), &fs).contains("marker"));

        let mut fs = MapFs::prepared(ROOT);
        fs.files = vec![(
            key(&Path::new(ROOT).join(MARKER_FILE)),
            "not json".to_owned(),
        )];
        assert!(expect_refusal(&facts_at(ROOT), &fs).contains("marker"));
    }

    #[test]
    fn a_relative_or_unprepared_root_is_refused() {
        let mut relative = facts_at(ROOT);
        relative.vars.root = Some(PathBuf::from(r"Temp\t3pet-native-preview-abc"));
        // Its leaf is right, so the shape check is what refuses it.
        assert!(expect_refusal(&relative, &MapFs::prepared(ROOT)).contains("absolute"));

        let mut wrong_leaf = facts_at(ROOT);
        wrong_leaf.vars.root = Some(PathBuf::from(r"C:\Temp\AppData"));
        assert!(expect_refusal(&wrong_leaf, &MapFs::prepared(ROOT)).contains(ROOT_PREFIX));

        // A root that was never prepared has no marker, so it fails closed before any other path
        // is even looked at.
        let mut absent = facts_at(ROOT);
        absent.vars.root = Some(PathBuf::from(r"C:\Temp\t3pet-native-preview-absent"));
        assert!(expect_refusal(&absent, &MapFs::prepared(ROOT)).contains(MARKER_FILE));
    }

    #[test]
    fn a_path_that_steps_out_of_the_root_is_refused() {
        let mut facts = facts_at(ROOT);
        facts.vars.appdata = Some(PathBuf::from(format!(
            r"{ROOT}\..\..\Users\owner\AppData\Roaming"
        )));
        assert!(expect_refusal(&facts, &MapFs::prepared(ROOT)).contains("plain path"));

        let mut facts = facts_at(ROOT);
        facts.vars.home = Some(PathBuf::from(r"C:\Users\owner"));
        facts.vars.user_profile = facts.vars.home.clone();
        assert!(expect_refusal(&facts, &MapFs::prepared(ROOT)).contains("outside"));

        let mut facts = facts_at(ROOT);
        facts.vars.state_db = Some(PathBuf::from(r"C:\Users\owner\.t3\userdata\statev2.sqlite"));
        assert!(expect_refusal(&facts, &MapFs::prepared(ROOT)).contains("outside"));
    }

    #[test]
    fn a_symlinked_path_that_leaves_the_root_is_refused() {
        let mut fs = MapFs::prepared(ROOT);
        fs.resolving(&format!(r"{ROOT}\home"), r"C:\Users\owner");
        assert!(expect_refusal(&facts_at(ROOT), &fs).contains("outside"));

        // The effective home the process would use is checked the same way.
        let mut fs = MapFs::prepared(ROOT);
        fs.resolving(&format!(r"{ROOT}\pets"), r"C:\Users\owner\.petdex\pets");
        assert!(expect_refusal(&facts_at(ROOT), &fs).contains("outside"));
    }

    #[test]
    fn an_effective_home_or_pet_folder_outside_the_root_is_refused() {
        let mut facts = facts_at(ROOT);
        facts.effective_home = Some(PathBuf::from(r"C:\Users\owner"));
        assert!(expect_refusal(&facts, &MapFs::prepared(ROOT)).contains("effective home"));

        let mut facts = facts_at(ROOT);
        facts.effective_pet_roots = vec![PathBuf::from(r"C:\Users\owner\.codex\pets")];
        assert!(expect_refusal(&facts, &MapFs::prepared(ROOT)).contains("pet folder"));

        let mut facts = facts_at(ROOT);
        facts.effective_pet_roots.clear();
        assert!(expect_refusal(&facts, &MapFs::prepared(ROOT)).contains("pet folder"));
    }

    #[test]
    fn a_pet_folder_the_fixture_set_did_not_create_is_still_accepted() {
        let mut facts = facts_at(ROOT);
        // The Codex root exists for `pet_roots()` but has no folder on disk: that is normal,
        // because Pip is compiled in.
        facts.effective_pet_roots = vec![PathBuf::from(format!(r"{ROOT}\pets\absent"))];
        let profile = expect_preview(&facts, &MapFs::prepared(ROOT));
        assert_eq!(profile.pet_roots, facts.effective_pet_roots);
    }

    #[test]
    fn every_launcher_variable_is_required() {
        let clears: [fn(&mut Vars); 7] = [
            |v: &mut Vars| v.home = None,
            |v: &mut Vars| v.user_profile = None,
            |v: &mut Vars| v.appdata = None,
            |v: &mut Vars| v.local_appdata = None,
            |v: &mut Vars| v.petdex_dir = None,
            |v: &mut Vars| v.state_db = None,
            |v: &mut Vars| v.environment_id_file = None,
        ];
        for clear in clears {
            let mut facts = facts_at(ROOT);
            clear(&mut facts.vars);
            expect_refusal(&facts, &MapFs::prepared(ROOT));
        }

        // HOME and USERPROFILE must agree, because `home_dir` reads whichever it finds.
        let mut facts = facts_at(ROOT);
        facts.vars.user_profile = Some(PathBuf::from(format!(r"{ROOT}\appdata")));
        assert!(expect_refusal(&facts, &MapFs::prepared(ROOT)).contains("same folder"));
    }

    #[test]
    fn preview_identity_and_instance_names_are_separate() {
        let mode: Mode = detect(&facts_at(ROOT), &MapFs::prepared(ROOT))
            .unwrap()
            .into();
        assert!(mode.is_preview());
        assert_eq!(mode.app_id(), APP_ID);
        assert_ne!(mode.app_id(), "dev.t3.pet");
        let names = mode.instance_names();
        assert!(names.mutex.starts_with(r"Local\dev.t3.pet.preview."));
        assert_ne!(names.mutex, InstanceNames::production().mutex);
        assert_ne!(names.wake, InstanceNames::production().wake);
        assert!(mode.data_dir().starts_with(ROOT));

        // Production keeps every name and path it has always had.
        let production = Mode::Production;
        assert!(!production.is_preview());
        assert_eq!(production.app_id(), "dev.t3.pet");
        assert_eq!(production.app_name(), "t3-pet");
        assert_eq!(production.settings_name(), "T3 Pet settings");
        assert_eq!(production.instance_names(), InstanceNames::production());
        assert!(production.data_dir().ends_with("t3-pet"));
    }

    #[test]
    fn containment_matches_a_prefix_and_nothing_else() {
        let profile = expect_preview(&facts_at(ROOT), &MapFs::prepared(ROOT));
        assert!(profile.is_inside(Path::new(&format!(r"{ROOT}\pets"))));
        assert!(profile.is_inside(Path::new(&format!(r"{ROOT}\pets\pip"))));
        assert!(
            !profile.is_inside(Path::new(ROOT)),
            "the root itself is not a pet"
        );
        assert!(!profile.is_inside(Path::new(r"C:\Users\owner")));
        assert!(!profile.is_inside(Path::new(&format!(r"{ROOT}-sibling\pets"))));
        assert!(!profile.is_inside(Path::new(r"pets")));
    }

    /// The real filesystem: a root this test prepares is accepted, and one without a marker is
    /// not. Nothing outside the temporary folder is touched.
    #[test]
    fn a_real_prepared_root_is_accepted() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root =
            std::env::temp_dir().join(format!("{ROOT_PREFIX}test-{}-{nanos}", std::process::id()));
        let at = |leaf: &str| root.join(leaf);
        for dir in [
            at("home"),
            at("appdata"),
            at("localappdata"),
            at("pets"),
            at(r"home\.t3\userdata"),
            at(r"home\.codex\pets"),
        ] {
            std::fs::create_dir_all(&dir).expect("to prepare the preview fixture");
        }
        std::fs::write(at(MARKER_FILE), marker_text()).unwrap();
        std::fs::write(at(r"home\.t3\userdata\statev2.sqlite"), b"").unwrap();
        std::fs::write(
            at(r"home\.t3\userdata\environment-id"),
            b"  preview-env  \r\nsecond line\n",
        )
        .unwrap();

        let facts = Facts {
            vars: Vars {
                root: Some(root.clone()),
                home: Some(at("home")),
                user_profile: Some(at("home")),
                appdata: Some(at("appdata")),
                local_appdata: Some(at("localappdata")),
                petdex_dir: Some(at("pets")),
                state_db: Some(at(r"home\.t3\userdata\statev2.sqlite")),
                environment_id_file: Some(at(r"home\.t3\userdata\environment-id")),
            },
            effective_home: Some(at("home")),
            effective_pet_roots: vec![at("pets"), at(r"home\.codex\pets")],
        };
        let profile = match detect(&facts, &RealFs) {
            Ok(Detection::Preview(profile)) => *profile,
            Ok(Detection::Production) => panic!("a preview root was set"),
            Err(refusal) => panic!("refused a prepared root: {}", refusal.reason),
        };
        assert_eq!(profile.root, root);
        assert!(profile.is_inside(&at("pets")));
        // Only the first line, trimmed, is the id; the status crate owns that rule.
        assert_eq!(
            t3pet_status::read_environment_id_from(&profile.environment_id_file).as_deref(),
            Some("preview-env")
        );
        // A preview never derives its id from the environment: only this file is read.
        let preview_id = Mode::Preview(std::sync::Arc::new(profile)).environment_id();
        assert_eq!(preview_id.as_deref(), Some("preview-env"));

        // Without the marker the same root is refused, and nothing else is read.
        std::fs::remove_file(at(MARKER_FILE)).unwrap();
        assert!(detect(&facts, &RealFs).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }
}
