//! Petdex Browse: the catalogue, the safe download, and the install (a port of
//! `src/main/petdex.js`). Everything here is Windows-only like the rest of the rewrite, so the
//! TLS stack is the system's (via reqwest's `native-tls`).
//!
//! Rules that never bend (owner decision, #163):
//! - fetch only https on assets.petdex.dev / petdex.dev, re-checking every redirect target;
//! - cap every download; never keep or run anything we cannot read back with the normal pet
//!   checks;
//! - write to a temporary folder, check it with [`crate::Pet::load`], then rename it into place.

use std::collections::HashSet;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::Pet;

/// The only two hosts anything here may ever talk to.
pub const ASSETS_HOST: &str = "assets.petdex.dev";
pub const SITE_HOST: &str = "petdex.dev";
pub const CATALOGUE_URL: &str = "https://assets.petdex.dev/manifests/petdex-v1.json";

pub const CATALOGUE_MAX: usize = 8 * 1024 * 1024;
pub const JSON_MAX: usize = 64 * 1024;
pub const SHEET_MAX: usize = 16 * 1024 * 1024;
const CATALOGUE_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const REDIRECT_MAX: usize = 5;
const NAME_MAX: usize = 120;
const BY_MAX: usize = 80;
const KINDS: [&str; 3] = ["character", "creature", "object"];

/// One usable entry in the Petdex catalogue. `sheet` and `json` are asset paths, not URLs; the
/// UI never sees a URL it can choose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CataloguePet {
    pub slug: String,
    pub name: String,
    pub kind: String,
    pub by: String,
    pub sheet: String,
    pub json: String,
}

/// A freshly fetched catalogue, with the raw text so the caller can cache it.
pub struct Catalogue {
    pub pets: Vec<CataloguePet>,
    pub json: String,
}

/// A pet installed from the catalogue, validated by the normal loader.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledPet {
    pub key: String,
    pub name: String,
}

/// A slug becomes a folder name under `~/.petdex/pets`, so it must hold no path separators and
/// no `..` walk. Letters, digits, dot, dash and underscore, starting with a letter or digit.
pub fn safe_slug(value: &str) -> Option<&str> {
    if value.len() > 80 || value.contains("..") {
        return None;
    }
    let mut chars = value.chars();
    if !chars.next()?.is_ascii_alphanumeric() {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return None;
    }
    Some(value)
}

/// A file name a `pet.json` asks us to save its sheet under: a plain name, no folder, and a
/// `.png`/`.webp` extension the loader can draw.
pub fn safe_file_name(value: &str) -> Option<&str> {
    if value.len() > 80 || value.contains("..") || !value.is_ascii() {
        return None;
    }
    let mut chars = value.chars();
    if !chars.next()?.is_ascii_alphanumeric() {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return None;
    }
    let dot = value.rfind('.')?;
    let ext = value[dot..].to_ascii_lowercase();
    (ext == ".png" || ext == ".webp").then_some(value)
}

/// An https address on one of the two hosts, with no port and no userinfo. Returns the host and
/// the path.
fn allowed_url(value: &str) -> Option<(&str, &str)> {
    let rest = value.strip_prefix("https://")?;
    if rest.contains(['@', '?', '#', '\\']) {
        return None;
    }
    let (host, _) = rest.split_once('/')?;
    if host.contains(':') || !matches!(host, ASSETS_HOST | SITE_HOST) {
        return None;
    }
    let path = &rest[host.len()..];
    (!path.contains("..")).then_some((host, path))
}

/// The path of a catalogue asset URL, only when it sits on the asset host.
fn asset_path(value: &str) -> Option<String> {
    let (host, path) = allowed_url(value)?;
    (host == ASSETS_HOST).then(|| path.to_owned())
}

/// A catalogue asset path turned back into a CDN URL.
pub fn asset_url(path: &str) -> Option<String> {
    if !path.starts_with('/') || path.contains('\\') || path.contains('?') || path.contains("..") {
        return None;
    }
    if !path
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._~-".contains(c))
    {
        return None;
    }
    Some(format!("https://{ASSETS_HOST}{path}"))
}

/// A pet's page on Petdex, for the credit link.
pub fn pet_page_url(slug: &str) -> Option<String> {
    safe_slug(slug).map(|slug| format!("https://{SITE_HOST}/pets/{slug}"))
}

/// The image type from the bytes themselves, not the name they came with.
fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 24
        && bytes.starts_with(&[0x89, b'P', b'N', b'G'])
        && &bytes[12..16] == b"IHDR"
    {
        return Some(".png");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some(".webp");
    }
    None
}

fn text(value: Option<&Value>, max: usize) -> String {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .chars()
        .take(max)
        .collect()
}

/// The raw catalogue (`{generatedAt, total, pets[]}`) parsed into the compact list the view
/// draws. Entries missing a safe slug or a usable asset URL are dropped, duplicates keep the
/// first, and the order stays Petdex's own.
pub fn parse_catalogue(json: &str) -> Result<Vec<CataloguePet>, String> {
    let raw: Value =
        serde_json::from_str(json).map_err(|_| "the catalogue is not a Petdex manifest")?;
    let entries = raw
        .get("pets")
        .and_then(Value::as_array)
        .ok_or("the catalogue is not a Petdex manifest")?;
    let mut pets = Vec::new();
    let mut seen = HashSet::new();
    for entry in entries {
        let Some(slug) = entry
            .get("slug")
            .and_then(Value::as_str)
            .and_then(safe_slug)
        else {
            continue;
        };
        if !seen.insert(slug.to_owned()) {
            continue;
        }
        let Some(sheet) = entry
            .get("spritesheetUrl")
            .and_then(Value::as_str)
            .and_then(asset_path)
        else {
            continue;
        };
        let Some(json) = entry
            .get("petJsonUrl")
            .and_then(Value::as_str)
            .and_then(asset_path)
        else {
            continue;
        };
        let kind = entry
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let name = text(entry.get("displayName"), NAME_MAX);
        pets.push(CataloguePet {
            slug: slug.to_owned(),
            name: if name.is_empty() {
                slug.to_owned()
            } else {
                name
            },
            kind: KINDS
                .iter()
                .find(|known| **known == kind)
                .map_or_else(|| "other".to_owned(), |known| (*known).to_owned()),
            by: text(entry.get("submittedBy"), BY_MAX),
            sheet,
            json,
        });
    }
    if pets.is_empty() {
        Err("the catalogue holds no usable pets".to_owned())
    } else {
        Ok(pets)
    }
}

/// Search and kind filter, as the Electron version: every word of the query must appear in the
/// name or the submitter, and the kind must match. Returns indices into `pets`, in order.
pub fn filter(pets: &[CataloguePet], query: &str, kind: Option<&str>) -> Vec<usize> {
    let words = query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    pets.iter()
        .enumerate()
        .filter(|(_, pet)| kind.is_none_or(|kind| pet.kind == kind))
        .filter(|(_, pet)| {
            if words.is_empty() {
                return true;
            }
            let hay = format!("{} {}", pet.name, pet.by).to_lowercase();
            words.iter().all(|word| hay.contains(word))
        })
        .map(|(index, _)| index)
        .collect()
}

/// A cached catalogue no older than a day, or `None`.
pub fn read_cache(path: &Path, max_age: Duration) -> Option<Vec<CataloguePet>> {
    let age = std::fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .elapsed()
        .ok()?;
    if age > max_age {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    parse_catalogue(&text).ok()
}

/// A cached catalogue whatever its age, for when the network is down.
pub fn read_cache_any_age(path: &Path) -> Option<Vec<CataloguePet>> {
    let text = std::fs::read_to_string(path).ok()?;
    parse_catalogue(&text).ok()
}

/// Writes the raw catalogue next to the settings, replacing the previous copy.
pub fn write_cache(path: &Path, json: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    }
    std::fs::write(path, json).map_err(|error| error.to_string())
}

/// The catalogue's lifetime as the UI's Refresh button overrides it.
pub const CACHE_TTL: Duration = CATALOGUE_TTL;

/// Fetches and parses the catalogue.
pub fn fetch_catalogue() -> Result<Catalogue, String> {
    let bytes = get(CATALOGUE_URL, CATALOGUE_MAX)?;
    let json = String::from_utf8(bytes).map_err(|_| "the catalogue is not UTF-8".to_owned())?;
    let pets = parse_catalogue(&json)?;
    Ok(Catalogue { pets, json })
}

/// Downloads a pet's `pet.json` and sheet, checks them the way the loader will, then moves the
/// folder into `pets_dir/<slug>`. A failure at any step removes the temporary folder, so
/// nothing half-written is ever visible.
pub fn install(pet: &CataloguePet, pets_dir: &Path) -> Result<InstalledPet, String> {
    install_with(pet, pets_dir, get)
}

/// [`install`] with the fetch passed in, so a native preview can install sample pets from bytes it
/// carries, with no network (#222). `fetch` gets the full URL and the size cap.
pub fn install_with<F>(
    pet: &CataloguePet,
    pets_dir: &Path,
    fetch: F,
) -> Result<InstalledPet, String>
where
    F: Fn(&str, usize) -> Result<Vec<u8>, String>,
{
    let slug = safe_slug(&pet.slug).ok_or("that pet name is not allowed")?;
    let json_url = asset_url(&pet.json).ok_or("bad pet address")?;
    let sheet_url = asset_url(&pet.sheet).ok_or("bad pet address")?;

    let mut json = fetch(&json_url, JSON_MAX)?;
    let mut manifest: Value =
        serde_json::from_slice(&json).map_err(|_| "pet.json is not valid JSON".to_owned())?;
    let sheet_name = manifest
        .get("spritesheetPath")
        .and_then(Value::as_str)
        .and_then(safe_file_name)
        .ok_or("pet.json has no usable spritesheet name")?;
    let sheet = fetch(&sheet_url, SHEET_MAX)?;
    let ext = sniff_image(&sheet).ok_or("the spritesheet is not a PNG or WebP image")?;
    let dot = sheet_name.rfind('.').unwrap_or(sheet_name.len());
    let saved_name = format!("{}{ext}", &sheet_name[..dot]);
    if saved_name != sheet_name {
        manifest["spritesheetPath"] = Value::String(saved_name.clone());
        json = serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?;
        if json.len() > JSON_MAX {
            return Err("pet.json is too large".to_owned());
        }
    }

    let target = pets_dir.join(slug);
    let tmp = pets_dir.join(format!(
        ".tmp-{slug}-{}-{}",
        std::process::id(),
        now_nanos()
    ));
    let cleanup = || {
        let _ = std::fs::remove_dir_all(&tmp);
    };
    if let Err(error) = std::fs::create_dir_all(&tmp) {
        return Err(format!("could not install the pet: {error}"));
    }
    let written = std::fs::write(tmp.join("pet.json"), &json)
        .and_then(|()| std::fs::write(tmp.join(&saved_name), &sheet));
    if let Err(error) = written {
        cleanup();
        return Err(format!("could not install the pet: {error}"));
    }
    let checked = match Pet::load(&tmp) {
        Ok(pet) => pet,
        Err(error) => {
            cleanup();
            return Err(format!("that pet did not pass the checks: {error}"));
        }
    };

    // Replace any existing folder only after the new one is verified, and undo the move if the
    // second rename fails, so the reader never loses the pet they already had.
    let backup = pets_dir.join(format!(".old-{slug}-{}", now_nanos()));
    let had_old = target.exists();
    if had_old && let Err(error) = std::fs::rename(&target, &backup) {
        cleanup();
        return Err(format!("could not replace the pet: {error}"));
    }
    if let Err(error) = std::fs::rename(&tmp, &target) {
        if had_old {
            let _ = std::fs::rename(&backup, &target);
        }
        cleanup();
        return Err(format!("could not install the pet: {error}"));
    }
    if had_old {
        let _ = std::fs::remove_dir_all(&backup);
    }
    Ok(InstalledPet {
        key: slug.to_owned(),
        name: checked.manifest.display_name,
    })
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos())
}

/// A capped GET. Every hop, including redirects, is checked against the two Petdex hosts.
pub(crate) fn get(url: &str, cap: usize) -> Result<Vec<u8>, String> {
    let mut current = url.to_owned();
    for _ in 0..=REDIRECT_MAX {
        allowed_url(&current).ok_or("url not allowed")?;
        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|error| error.to_string())?;
        let response = client
            .get(&current)
            .send()
            .map_err(|error| request_error(&error))?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or("bad redirect")?;
            let next = reqwest::Url::parse(&current)
                .and_then(|base| base.join(location))
                .map_err(|_| "bad redirect".to_owned())?;
            let next = next.to_string();
            allowed_url(&next).ok_or("redirect not allowed")?;
            current = next;
            continue;
        }
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status()));
        }
        if let Some(length) = response.content_length()
            && length > cap as u64
        {
            return Err("too large".to_owned());
        }
        let mut bytes = Vec::new();
        response
            .take(cap as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() > cap {
            return Err("too large".to_owned());
        }
        return Ok(bytes);
    }
    Err("too many redirects".to_owned())
}

fn request_error(error: &reqwest::Error) -> String {
    if error.is_connect() || error.is_timeout() {
        "offline".to_owned()
    } else {
        error.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"{
        "generatedAt": "2026-12-01",
        "total": 2,
        "pets": [
            {"slug": "boba", "displayName": "Boba", "kind": "character",
             "submittedBy": "ann",
             "spritesheetUrl": "https://assets.petdex.dev/pets/boba/spritesheet.webp",
             "petJsonUrl": "https://assets.petdex.dev/pets/boba/pet.json"},
            {"slug": "../evil", "displayName": "Evil",
             "spritesheetUrl": "https://assets.petdex.dev/x.png",
             "petJsonUrl": "https://assets.petdex.dev/x.json"}
        ]
    }"#;

    #[test]
    fn slugs_and_file_names_stay_plain() {
        assert_eq!(safe_slug("boba-2"), Some("boba-2"));
        assert_eq!(safe_slug("../boba"), None);
        assert_eq!(safe_slug(".hidden"), None);
        assert_eq!(safe_slug("a/b"), None);
        assert_eq!(safe_file_name("sheet.webp"), Some("sheet.webp"));
        assert_eq!(safe_file_name("sheet.webp.exe"), None);
        assert_eq!(safe_file_name("dir/sheet.png"), None);
    }

    #[test]
    fn catalogue_keeps_only_pets_on_the_asset_host() {
        let pets = parse_catalogue(MANIFEST).unwrap();
        assert_eq!(pets.len(), 1);
        assert_eq!(pets[0].slug, "boba");
        assert_eq!(pets[0].name, "Boba");
        assert_eq!(pets[0].kind, "character");
        assert_eq!(pets[0].sheet, "/pets/boba/spritesheet.webp");
        assert_eq!(
            asset_url(&pets[0].sheet).as_deref(),
            Some("https://assets.petdex.dev/pets/boba/spritesheet.webp")
        );
    }

    #[test]
    fn search_matches_every_word_in_name_or_submitter_and_filters_kind() {
        let pets = parse_catalogue(MANIFEST).unwrap();
        assert_eq!(filter(&pets, "bob ann", None), vec![0]);
        assert!(filter(&pets, "bob zed", None).is_empty());
        assert_eq!(filter(&pets, "", Some("character")), vec![0]);
        assert!(filter(&pets, "", Some("object")).is_empty());
    }

    #[test]
    fn petdex_links_are_slugs_only() {
        assert_eq!(
            pet_page_url("boba").as_deref(),
            Some("https://petdex.dev/pets/boba")
        );
        assert!(pet_page_url("../x").is_none());
    }

    #[test]
    fn install_checks_and_places_a_pet_atomically() {
        let root = std::env::temp_dir().join(format!("t3pet-install-{}", now_nanos()));
        let pet = CataloguePet {
            slug: "boba".to_owned(),
            name: "Boba".to_owned(),
            kind: "character".to_owned(),
            by: String::new(),
            sheet: "/pets/boba/spritesheet.png".to_owned(),
            json: "/pets/boba/pet.json".to_owned(),
        };
        let manifest =
            br#"{"id":"boba","displayName":"Boba","spritesheetPath":"spritesheet.webp"}"#;
        let sheet = png(192 * 8, 208 * 9);
        let fetch = |url: &str, _: usize| {
            Ok(if url.ends_with("pet.json") {
                manifest.to_vec()
            } else {
                sheet.clone()
            })
        };
        let installed = install_with(&pet, &root, fetch).unwrap();
        assert_eq!(installed.key, "boba");
        assert_eq!(installed.name, "Boba");
        let folder = root.join("boba");
        assert!(folder.join("pet.json").is_file());
        assert!(folder.join("spritesheet.png").is_file());
        let saved = std::fs::read_to_string(folder.join("pet.json")).unwrap();
        assert!(
            saved.contains("spritesheet.png"),
            "the extension is corrected"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_bad_sheet_leaves_no_folder_behind() {
        let root = std::env::temp_dir().join(format!("t3pet-install-bad-{}", now_nanos()));
        let pet = CataloguePet {
            slug: "boba".to_owned(),
            name: "Boba".to_owned(),
            kind: "character".to_owned(),
            by: String::new(),
            sheet: "/pets/boba/spritesheet.png".to_owned(),
            json: "/pets/boba/pet.json".to_owned(),
        };
        let fetch = |url: &str, _: usize| {
            Ok(if url.ends_with("pet.json") {
                br#"{"id":"boba","displayName":"Boba","spritesheetPath":"spritesheet.png"}"#
                    .to_vec()
            } else {
                b"not an image".to_vec()
            })
        };
        assert!(install_with(&pet, &root, fetch).is_err());
        assert!(!root.join("boba").exists());
        assert_eq!(
            std::fs::read_dir(&root).map_or(0, |entries| entries.count()),
            0,
            "the temp folder is cleaned up"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes
    }
}
