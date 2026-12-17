//! Writes the app icons from Pip's spritesheet.
//!
//! On Windows `build/icon.ico` (git-ignored) is what cargo-packager puts on the installer and
//! shortcuts; the same bytes compiled into the exe are what Explorer, the taskbar and Alt+Tab
//! show. On Linux the same frames become hicolor PNGs under `build/icons/hicolor/<size>x<size>/apps/`,
//! which `scripts/release/make-linux-deb.sh` packages. The crop is Pip's first frame, as
//! `scripts/make-ico.mjs` in the Electron build did.

#[path = "src/icon.rs"]
mod icon;

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=../../assets/pets/pip/spritesheet.png");
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("windows") => write_windows_icon(),
        Ok("linux") => write_linux_icons(),
        _ => {}
    }
}

fn write_windows_icon() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let sheet = manifest.join("../../assets/pets/pip/spritesheet.png");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets it"));
    let repo_ico = manifest.join("../../build/icon.ico");
    let ico_path = match write_icons(&sheet, &out_dir, &repo_ico) {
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
    if let Err(error) = resource.compile() {
        println!("cargo:warning=the exe has no icon resource: {error}");
    }
}

/// Writes one PNG per size under `build/icons/hicolor/<size>x<size>/apps/t3-pet.png` for the
/// `.deb`. A failure is a warning, not a broken build.
fn write_linux_icons() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let sheet = manifest.join("../../assets/pets/pip/spritesheet.png");
    let hicolor = manifest.join("../../build/icons/hicolor");
    if let Err(error) = write_hicolor_icons(&sheet, &hicolor) {
        println!("cargo:warning=no Linux icons written: {error}");
    }
}

fn write_hicolor_icons(sheet: &Path, hicolor: &Path) -> Result<(), String> {
    for (size, png) in render_icons(sheet)? {
        let dir = hicolor.join(format!("{size}x{size}/apps"));
        fs::create_dir_all(&dir).map_err(|error| format!("creating {}: {error}", dir.display()))?;
        let path = dir.join("t3-pet.png");
        fs::write(&path, &png).map_err(|error| format!("writing {}: {error}", path.display()))?;
    }
    Ok(())
}

/// Crops Pip's first frame and encodes it as a PNG for every size in `icon::SIZES`.
fn render_icons(sheet: &Path) -> Result<Vec<(u32, Vec<u8>)>, String> {
    let bytes = fs::read(sheet).map_err(|error| format!("reading {}: {error}", sheet.display()))?;
    let image =
        image::load_from_memory(&bytes).map_err(|error| format!("decoding the sheet: {error}"))?;
    let sheet = image.to_rgba8();
    let (stride, height) = (sheet.width(), sheet.height());
    if stride < icon::FRAME_W || height < icon::FRAME_H {
        return Err(format!(
            "the sheet is {stride}x{height}, smaller than one {}x{} frame",
            icon::FRAME_W,
            icon::FRAME_H
        ));
    }

    let rgba = sheet.as_raw();
    let painted = icon::painted_box(rgba, stride, icon::FRAME_W, icon::FRAME_H);
    let square = icon::icon_square(painted, icon::FRAME_W, icon::FRAME_H);
    let mut entries = Vec::with_capacity(icon::SIZES.len());
    for size in icon::SIZES {
        let px = icon::resize(&square, rgba, stride, size);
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

/// Crops Pip's first frame, writes `OUT_DIR/icon.ico` and `build/icon.ico`, and returns the
/// first path (inside OUT_DIR, so a clean of the target keeps it).
fn write_icons(sheet: &Path, out_dir: &Path, repo_ico: &Path) -> Result<PathBuf, String> {
    let entries = render_icons(sheet)?;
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
