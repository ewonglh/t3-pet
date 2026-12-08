//! Browse thumbnails: frame 0 of a catalogue pet's spritesheet, cut to a small square and kept
//! next to the catalogue cache so scrolling back costs no network.

use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use t3pet_core::pet_model::{FRAME_H, FRAME_W};

use crate::catalogue::{self, CataloguePet};

/// The cached square: the Browse list draws it at 32 and the gallery at 96, so one download
/// serves both.
pub const THUMB: u32 = 128;

/// One decoded thumbnail, straight-alpha RGBA8, rows top first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The cached thumbnail for `pet`, or frame 0 of its sheet cut and then cached. Reads and writes
/// [`cache_path`]; a cache write failure is ignored, so the view still gets its image.
pub fn thumbnail(pet: &CataloguePet, cache_dir: &Path) -> Result<Thumbnail, String> {
    let slug = catalogue::safe_slug(&pet.slug).ok_or("that pet name is not allowed")?;
    let path = cache_path(cache_dir, slug);
    if let Ok(bytes) = std::fs::read(&path)
        && let Ok(thumb) = decode_rgba(&bytes)
    {
        return Ok(thumb);
    }
    let url = catalogue::asset_url(&pet.sheet).ok_or("bad pet address")?;
    let sheet = catalogue::get(&url, catalogue::SHEET_MAX)?;
    let thumb = decode_thumbnail(&sheet)?;
    if std::fs::create_dir_all(cache_dir).is_ok()
        && let Ok(png) = encode_png(&thumb)
    {
        let _ = std::fs::write(&path, png);
    }
    Ok(thumb)
}

/// Where one pet's thumbnail lives. The size is in the name so a smaller cached copy from an
/// older build is never drawn blurry in the gallery.
fn cache_path(cache_dir: &Path, slug: &str) -> PathBuf {
    cache_dir.join(format!("{slug}-{THUMB}.png"))
}

/// The first 192 by 208 frame of a sheet, resized to [`THUMB`] square as RGBA8. A sheet smaller
/// than one frame is rejected rather than cropped into a half-frame.
pub fn decode_thumbnail(bytes: &[u8]) -> Result<Thumbnail, String> {
    let image = image::load_from_memory(bytes).map_err(|_| "the spritesheet is not an image")?;
    if image.width() < FRAME_W || image.height() < FRAME_H {
        return Err("the spritesheet is too small".to_owned());
    }
    let frame = image.crop_imm(0, 0, FRAME_W, FRAME_H);
    let small = frame
        .resize_exact(THUMB, THUMB, FilterType::Triangle)
        .to_rgba8();
    Ok(Thumbnail {
        width: THUMB,
        height: THUMB,
        rgba: small.into_raw(),
    })
}

/// The sheet bytes of the installed pet `key`, found under one of `roots` by folder name. The
/// folder's own `pet.json` names the sheet, so a renamed file still resolves.
pub fn installed_sheet(roots: &[PathBuf], key: &str) -> Result<Vec<u8>, String> {
    let dir = roots
        .iter()
        .map(|root| root.join(key))
        .find(|dir| dir.is_dir())
        .ok_or_else(|| "the pet folder is gone".to_owned())?;
    let pet = crate::Pet::load(&dir).map_err(|error| error.to_string())?;
    std::fs::read(&pet.spritesheet).map_err(|error| error.to_string())
}

/// Any image as straight-alpha RGBA8, at its own size. Reads a cached thumbnail back.
fn decode_rgba(bytes: &[u8]) -> Result<Thumbnail, String> {
    let image = image::load_from_memory(bytes).map_err(|_| "the thumbnail is not an image")?;
    let rgba = image.to_rgba8();
    Ok(Thumbnail {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

fn encode_png(thumb: &Thumbnail) -> Result<Vec<u8>, String> {
    let image = image::RgbaImage::from_raw(thumb.width, thumb.height, thumb.rgba.clone())
        .ok_or("bad thumbnail")?;
    let mut bytes = Vec::new();
    image
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet_png() -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(FRAME_W, FRAME_H, image::Rgba([12, 34, 56, 255]));
        let mut bytes = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    }

    #[test]
    fn a_sheet_becomes_a_square_thumbnail() {
        let thumb = decode_thumbnail(&sheet_png()).unwrap();
        assert_eq!((thumb.width, thumb.height), (THUMB, THUMB));
        assert_eq!(thumb.rgba.len(), (THUMB * THUMB * 4) as usize);
        assert_eq!(&thumb.rgba[..4], &[12, 34, 56, 255]);
    }

    #[test]
    fn a_broken_or_small_sheet_fails_cleanly() {
        assert!(decode_thumbnail(b"not an image").is_err());
        let small = image::RgbaImage::from_pixel(16, 16, image::Rgba([1, 2, 3, 255]));
        let mut bytes = Vec::new();
        small
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        assert!(decode_thumbnail(&bytes).is_err());
    }

    #[test]
    fn an_installed_folder_gives_its_first_frame() {
        let root = std::env::temp_dir().join(format!("t3pet-installed-{}", std::process::id()));
        let dir = root.join("standin");
        std::fs::create_dir_all(&dir).unwrap();
        let image = image::RgbaImage::from_pixel(FRAME_W, FRAME_H, image::Rgba([7, 8, 9, 255]));
        let mut bytes = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        std::fs::write(dir.join("spritesheet.png"), bytes).unwrap();
        std::fs::write(
            dir.join("pet.json"),
            r#"{"id":"standin","displayName":"Stand-in","spritesheetPath":"spritesheet.png"}"#,
        )
        .unwrap();

        let sheet = installed_sheet(std::slice::from_ref(&root), "standin").unwrap();
        let thumb = decode_thumbnail(&sheet).unwrap();
        assert_eq!((thumb.width, thumb.height), (THUMB, THUMB));
        assert_eq!(&thumb.rgba[..4], &[7, 8, 9, 255]);
        assert!(installed_sheet(std::slice::from_ref(&root), "gone").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_cached_thumbnail_is_read_before_any_address_is_used() {
        let dir = std::env::temp_dir().join(format!("t3pet-thumb-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let thumb = decode_thumbnail(&sheet_png()).unwrap();
        std::fs::write(cache_path(&dir, "boba"), encode_png(&thumb).unwrap()).unwrap();
        let pet = CataloguePet {
            slug: "boba".to_owned(),
            name: "Boba".to_owned(),
            kind: "character".to_owned(),
            by: String::new(),
            sheet: "not an address".to_owned(),
            json: "not an address".to_owned(),
        };
        assert_eq!(thumbnail(&pet, &dir).unwrap(), thumb);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
