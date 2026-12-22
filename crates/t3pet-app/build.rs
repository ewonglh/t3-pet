//! Writes the app icons from the dedicated Pip artwork.
//!
//! On Windows `build/icon.ico` (git-ignored) is what cargo-packager puts on the installer and shortcuts;
//! the same bytes compiled into the exe are what Explorer, the taskbar and Alt+Tab show. On
//! Linux the same sizes become hicolor PNGs under `build/icons/hicolor/<size>x<size>/apps/`, which
//! `scripts/release/make-linux-deb.sh` packages. The master is `assets/icons/pip.png`: the orange Pip face on a transparent canvas, independent of
//! the selected pet and of the animation sheet.

#[path = "src/icon.rs"]
mod icon;

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

/// The human display name in the exe's version resource; the binary and IDs stay `t3pet-app`.
const DISPLAY_NAME: &str = "T3 Pet";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=../../assets/icons/pip.png");
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("windows") => write_windows_icon(),
        Ok("linux") => write_linux_icons(),
        _ => {}
    }
}

fn write_windows_icon() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let artwork = manifest.join("../../assets/icons/pip.png");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets it"));
    let repo_ico = manifest.join("../../build/icon.ico");
    let ico_path = match write_icons(&artwork, &out_dir, &repo_ico) {
        Ok(path) => path,
        Err(error) => {
            println!("cargo:warning=no app icon written: {error}");
            return;
        }
    };

    // The exe's resource. A missing rc.exe (Windows SDK) is a warning, not a broken build: the
    // packager still brands the installer with build/icon.ico.
    let mut resource = winres::WindowsResource::new();
    resource.set_icon(&ico_path.to_string_lossy());
    resource.set("ProductName", DISPLAY_NAME);
    resource.set("FileDescription", DISPLAY_NAME);
    if let Err(error) = resource.compile() {
        println!("cargo:warning=the exe has no icon resource: {error}");
    }
}

/// Writes one PNG per size under `build/icons/hicolor/<size>x<size>/apps/t3-pet.png` for the
/// `.deb`. A failure is a warning, not a broken build.
fn write_linux_icons() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let artwork = manifest.join("../../assets/icons/pip.png");
    let hicolor = manifest.join("../../build/icons/hicolor");
    if let Err(error) = write_hicolor_icons(&artwork, &hicolor) {
        println!("cargo:warning=no Linux icons written: {error}");
    }
}

fn write_hicolor_icons(artwork: &Path, hicolor: &Path) -> Result<(), String> {
    for (size, png) in render_icons(artwork)? {
        let dir = hicolor.join(format!("{size}x{size}/apps"));
        fs::create_dir_all(&dir).map_err(|error| format!("creating {}: {error}", dir.display()))?;
        let path = dir.join("t3-pet.png");
        fs::write(&path, &png).map_err(|error| format!("writing {}: {error}", path.display()))?;
    }
    Ok(())
}

/// Resamples the dedicated artwork and encodes it as a PNG for every size in `icon::SIZES`.
fn render_icons(artwork: &Path) -> Result<Vec<(u32, Vec<u8>)>, String> {
    let bytes =
        fs::read(artwork).map_err(|error| format!("reading {}: {error}", artwork.display()))?;
    let image = image::load_from_memory(&bytes)
        .map_err(|error| format!("decoding {}: {error}", artwork.display()))?;
    let master = image.to_rgba8();
    let (width, height) = (master.width(), master.height());
    icon::check_canvas(width, height)?;

    let rgba = master.as_raw();
    let mut entries = Vec::with_capacity(icon::SIZES.len());
    for size in icon::SIZES {
        let px = icon::resize(rgba, width, size);
        let frame = image::RgbaImage::from_raw(size, size, px)
            .ok_or_else(|| format!("a {size} square did not fit its buffer"))?;
        let mut png = Vec::new();
        frame
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|error| format!("encoding the {size} icon: {error}"))?;
        entries.push((size, png));
    }
    Ok(entries)
}

/// Writes the resampled artwork to `OUT_DIR/icon.ico` and `build/icon.ico`, and returns the
/// first path (inside OUT_DIR, so a clean of the target keeps it).
fn write_icons(artwork: &Path, out_dir: &Path, repo_ico: &Path) -> Result<PathBuf, String> {
    let entries = render_icons(artwork)?;
    let ico = icon::ico(&entries);
    let in_out = out_dir.join("icon.ico");
    fs::write(&in_out, &ico).map_err(|error| format!("writing {}: {error}", in_out.display()))?;
    if let Some(dir) = repo_ico.parent() {
        let _ = fs::create_dir_all(dir);
    }
    // A failed copy into the repo only costs the packager its icon; the exe still gets one.
    if let Err(error) = fs::write(repo_ico, &ico) {
        println!(
            "cargo:warning={} was not written: {error} (OUT_DIR copy is used)",
            repo_ico.display()
        );
    }
    Ok(in_out)
}
