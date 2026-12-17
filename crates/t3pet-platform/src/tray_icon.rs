//! The tray icon crop shared by the macOS and Linux trays: frame (0, 0) of a pet sheet,
//! cut to the painted pixels with a small margin and scaled to 32×32.

use image::RgbaImage;

/// The frame the tray icon is cut from: frame (0, 0) of a Petdex sheet, which is the idle row.
const FRAME_W: u32 = 192;
const FRAME_H: u32 = 208;
/// A pixel this faint is not painted, as in `src/shared/icon-crop.js`.
const ALPHA_MIN: u8 = 16;
/// The air left around the character, as a fraction of the icon's width.
const MARGIN: f32 = 0.05;
/// The tray icon's size in physical pixels (32 covers the 2x representation of a 16 pt icon).
const ICON_PX: u32 = 32;

/// The 32×32 RGBA tray icon for a pet sheet: frame (0, 0), cropped to the painted pixels with
/// a small margin and scaled to 32×32, the same crop the Windows tray makes in
/// `tray_icon_from_sheet`.
pub fn tray_icon_rgba(sheet: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let sheet = image::load_from_memory(sheet)
        .map_err(|err| format!("could not read the pet sheet: {err}"))?
        .to_rgba8();
    Ok(icon_rgba(&sheet))
}

/// The 32×32 RGBA icon from the sheet's first frame, kept separate from Rune's `TrayIcon` so it
/// can be checked without a desktop.
fn icon_rgba(sheet: &RgbaImage) -> (Vec<u8>, u32, u32) {
    let frame = image::imageops::crop_imm(
        sheet,
        0,
        0,
        FRAME_W.min(sheet.width()),
        FRAME_H.min(sheet.height()),
    )
    .to_image();
    let (x, y, size) = icon_square(frame.as_raw(), frame.width(), frame.height());
    let square = image::imageops::crop_imm(&frame, x, y, size, size).to_image();
    let icon = image::imageops::resize(
        &square,
        ICON_PX,
        ICON_PX,
        image::imageops::FilterType::Lanczos3,
    );
    (icon.into_raw(), ICON_PX, ICON_PX)
}

/// The square to cut: centred on the painted pixels, big enough that they leave `MARGIN` on every
/// side, and never larger than the frame.
fn icon_square(rgba: &[u8], width: u32, height: u32) -> (u32, u32, u32) {
    let mut left = width;
    let mut right = 0;
    let mut top = height;
    let mut bottom = 0;
    for y in 0..height {
        for x in 0..width {
            let alpha = rgba[((y * width + x) * 4 + 3) as usize];
            if alpha < ALPHA_MIN {
                continue;
            }
            left = left.min(x);
            right = right.max(x + 1);
            top = top.min(y);
            bottom = bottom.max(y + 1);
        }
    }
    if right <= left || bottom <= top {
        // Nothing painted: the whole frame, so the icon is still something.
        let size = width.min(height);
        return (0, 0, size);
    }
    let painted = (right - left).max(bottom - top) as f32;
    let size = (painted / (1.0 - 2.0 * MARGIN))
        .ceil()
        .max(1.0)
        .min(width.min(height) as f32) as u32;
    let centre_x = (left + right) as f32 / 2.0;
    let centre_y = (top + bottom) as f32 / 2.0;
    let x = (centre_x - size as f32 / 2.0)
        .round()
        .clamp(0.0, (width - size) as f32);
    let y = (centre_y - size as f32 / 2.0)
        .round()
        .clamp(0.0, (height - size) as f32);
    (x as u32, y as u32, size)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use image::Rgba;

    use super::*;

    #[test]
    fn a_pet_sheet_becomes_a_32_pixel_square_icon() {
        let sheet =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/pets/pip/spritesheet.png");
        let bytes = std::fs::read(&sheet).expect("Pip's spritesheet is part of the repo");
        let (rgba, width, height) =
            tray_icon_rgba(&bytes).expect("Pip's spritesheet makes an icon");
        assert_eq!((width, height), (ICON_PX, ICON_PX));
        assert_eq!(rgba.len(), (ICON_PX * ICON_PX * 4) as usize);
        // Pip is drawn: some pixel in the icon is painted. Alpha is every fourth byte.
        assert!(
            rgba.iter()
                .skip(3)
                .step_by(4)
                .any(|alpha| *alpha >= ALPHA_MIN)
        );
    }

    #[test]
    fn a_blank_frame_falls_back_to_the_whole_frame() {
        let blank = RgbaImage::from_pixel(FRAME_W, FRAME_H, Rgba([0, 0, 0, 0]));
        assert_eq!(
            icon_square(blank.as_raw(), FRAME_W, FRAME_H),
            (0, 0, FRAME_W.min(FRAME_H))
        );
    }

    #[test]
    fn a_small_painted_subject_is_centred_with_a_margin() {
        let mut frame = RgbaImage::from_pixel(FRAME_W, FRAME_H, Rgba([0, 0, 0, 0]));
        for y in 100..110 {
            for x in 90..100 {
                frame.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            }
        }
        let (x, y, size) = icon_square(frame.as_raw(), FRAME_W, FRAME_H);
        // 10 painted pixels need 10 / 0.9 = 12, and the square is centred on them.
        assert_eq!(size, 12);
        assert!(x <= 90 && x + size >= 100);
        assert!(y <= 100 && y + size >= 110);
    }
}
