//! The app icon's pure maths: find Pip's painted pixels in the first frame, take the square
//! around them with a small even margin, resample it and wrap the PNGs in an ICO container.
//!
//! `build.rs` compiles this file too (as `mod icon`) to write `build/icon.ico` and the exe's
//! resource; the app crate compiles it under `cfg(test)` so the helpers have tests. Keep it free
//! of crate imports: the build script has none of the app's dependencies.

/// One frame of a Petdex sheet, as in `t3pet_core::pet_model`.
pub const FRAME_W: u32 = 192;
pub const FRAME_H: u32 = 208;
/// The sizes Windows asks an .ico for: taskbar, Alt+Tab, Explorer, shortcuts, large icons.
pub const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
/// A pixel this transparent or fainter is not painted (`icon-crop.js`).
const ALPHA_MIN: u8 = 16;
/// Of the icon's width, on every side: 5% keeps a little air, 95% is Pip.
const MARGIN: f32 = 0.05;

/// The painted pixels of a frame: `right` and `bottom` are exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Box {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

/// The square to crop from the sheet, in source pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Square {
    pub x: u32,
    pub y: u32,
    pub size: u32,
}

/// The box around the painted pixels of the frame at the image's top-left. The sheet is wider
/// than one frame, so `stride` is the sheet's width. `None` when nothing in it is painted.
pub fn painted_box(rgba: &[u8], stride: u32, w: u32, h: u32) -> Option<Box> {
    let (mut left, mut right, mut top, mut bottom) = (w, 0, h, 0);
    for y in 0..h {
        for x in 0..w {
            let at = ((y * stride + x) * 4 + 3) as usize;
            if rgba.get(at).copied().unwrap_or(0) < ALPHA_MIN {
                continue;
            }
            left = left.min(x);
            right = right.max(x + 1);
            top = top.min(y);
            bottom = bottom.max(y + 1);
        }
    }
    (right > left && bottom > top).then_some(Box {
        left,
        top,
        right,
        bottom,
    })
}

/// The square to crop: centred on the painted box, big enough that the box leaves [`MARGIN`] of
/// the square's width on every side, and never larger than the frame.
pub fn icon_square(painted: Option<Box>, w: u32, h: u32) -> Square {
    let Some(painted) = painted else {
        return Square {
            x: 0,
            y: 0,
            size: w.min(h),
        };
    };
    let bw = painted.right - painted.left;
    let bh = painted.bottom - painted.top;
    let size = ((bw.max(bh) as f32 / (1.0 - 2.0 * MARGIN)).ceil() as u32)
        .max(1)
        .min(w.min(h));
    let cx = (painted.left + painted.right) as f32 / 2.0;
    let cy = (painted.top + painted.bottom) as f32 / 2.0;
    let x = (cx - size as f32 / 2.0).round().max(0.0) as u32;
    let y = (cy - size as f32 / 2.0).round().max(0.0) as u32;
    Square {
        x: x.min(w - size),
        y: y.min(h - size),
        size,
    }
}

/// A box-filter resample of `square` to `size` by `size` RGBA. At these sizes the pixel art is
/// either near 1:1 or heavily downsampled, where a plain average reads fine.
pub fn resize(square: &Square, rgba: &[u8], stride: u32, size: u32) -> Vec<u8> {
    let mut out = vec![0u8; (size * size * 4) as usize];
    let step = square.size as f32 / size as f32;
    for y in 0..size {
        for x in 0..size {
            let x0 = square.x + (x as f32 * step) as u32;
            let x1 = square.x + ((x + 1) as f32 * step) as u32;
            let y0 = square.y + (y as f32 * step) as u32;
            let y1 = square.y + ((y + 1) as f32 * step) as u32;
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for sy in y0..(y0 + 1).max(y1) {
                for sx in x0..(x0 + 1).max(x1) {
                    let at = ((sy * stride + sx) * 4) as usize;
                    let Some(px) = rgba.get(at..at + 4) else {
                        continue;
                    };
                    r += px[0] as u32;
                    g += px[1] as u32;
                    b += px[2] as u32;
                    a += px[3] as u32;
                    n += 1;
                }
            }
            let n = n.max(1);
            let at = ((y * size + x) * 4) as usize;
            out[at] = (r / n) as u8;
            out[at + 1] = (g / n) as u8;
            out[at + 2] = (b / n) as u8;
            out[at + 3] = (a / n) as u8;
        }
    }
    out
}

/// A multi-image ICO: the 6-byte header, one 16-byte directory entry per size, then the PNG
/// payloads. PNG entries are read on Windows Vista and later.
pub fn ico(entries: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(
        6 + entries.len() * 16 + entries.iter().map(|e| e.1.len()).sum::<usize>(),
    );
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    let mut offset = 6 + entries.len() * 16;
    for (size, png) in entries {
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.push(side); // width; 256 is written as 0
        out.push(side); // height, same encoding
        out.push(0); // palette colours
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += png.len();
    }
    for (_, png) in entries {
        out.extend_from_slice(png);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4x4 frame in a 8-wide sheet: a painted 2x2 square below and right of the origin.
    fn sheet() -> Vec<u8> {
        let stride = 8u32;
        let mut rgba = vec![0u8; (stride * 4 * 4) as usize];
        for y in 1..3 {
            for x in 2..4 {
                let at = ((y * stride + x) * 4) as usize;
                rgba[at..at + 4].copy_from_slice(&[200, 100, 50, 255]);
            }
        }
        rgba
    }

    #[test]
    fn every_size_windows_asks_for_is_written() {
        assert_eq!(SIZES, [16, 24, 32, 48, 64, 128, 256]);
    }

    #[test]
    fn the_painted_box_reads_the_first_frame_with_the_sheets_stride() {
        let rgba = sheet();
        assert_eq!(
            painted_box(&rgba, 8, 4, 4),
            Some(Box {
                left: 2,
                top: 1,
                right: 4,
                bottom: 3
            })
        );
        // Nothing painted, and a faint pixel does not count.
        assert_eq!(painted_box(&[0; 8 * 4 * 4], 8, 4, 4), None);
        let mut faint = vec![0u8; 8 * 4 * 4];
        faint[0] = 255;
        faint[3] = ALPHA_MIN - 1;
        assert_eq!(painted_box(&faint, 8, 4, 4), None);
    }

    #[test]
    fn the_square_centres_on_pip_with_a_small_even_margin_and_stays_in_the_frame() {
        let painted = Some(Box {
            left: 60,
            top: 40,
            right: 140,
            bottom: 160,
        });
        let square = icon_square(painted, FRAME_W, FRAME_H);
        // 120 tall / 0.9 = 133.3, rounded up.
        assert_eq!(square.size, 134);
        let (cx, cy) = ((60.0 + 140.0) / 2.0, (40.0 + 160.0) / 2.0);
        assert!((square.x as f32 + square.size as f32 / 2.0 - cx).abs() <= 0.5);
        assert!((square.y as f32 + square.size as f32 / 2.0 - cy).abs() <= 0.5);
        // A frame painted edge to edge clamps to the frame's shorter side, centred vertically.
        let full = icon_square(
            Some(Box {
                left: 0,
                top: 0,
                right: FRAME_W,
                bottom: FRAME_H,
            }),
            FRAME_W,
            FRAME_H,
        );
        assert_eq!((full.x, full.y, full.size), (0, 8, FRAME_W));
        // Nothing painted falls back to the whole frame.
        assert_eq!(
            icon_square(None, FRAME_W, FRAME_H),
            Square {
                x: 0,
                y: 0,
                size: FRAME_W
            }
        );
    }

    #[test]
    fn resizing_averages_the_crop_into_a_square_of_the_size_asked_for() {
        let square = Square {
            x: 2,
            y: 1,
            size: 2,
        };
        let rgba = sheet();
        let px = resize(&square, &rgba, 8, 1);
        assert_eq!(px, vec![200, 100, 50, 255]);
        let px = resize(&square, &rgba, 8, 4);
        assert_eq!(px.len(), 4 * 4 * 4);
        assert_eq!(&px[0..4], &[200, 100, 50, 255]);
        // Outside the painted crop the average is nothing at all.
        let empty = Square {
            x: 0,
            y: 0,
            size: 1,
        };
        assert_eq!(resize(&empty, &rgba, 8, 1), vec![0, 0, 0, 0]);
    }

    #[test]
    fn the_ico_header_points_every_entry_at_its_png() {
        let a = vec![1u8, 2, 3];
        let b = vec![4u8, 5];
        let bytes = ico(&[(16, a.clone()), (256, b.clone())]);
        assert_eq!(bytes.len(), 6 + 32 + 3 + 2);
        assert_eq!(&bytes[0..6], &[0, 0, 1, 0, 2, 0]);
        // 16: 16 wide, 16 tall, 1 plane, 32 bpp, 3 bytes at 38.
        assert_eq!(
            &bytes[6..22],
            &[16, 16, 0, 0, 1, 0, 32, 0, 3, 0, 0, 0, 38, 0, 0, 0]
        );
        // 256 is written as 0, and follows the first entry's payload.
        assert_eq!(
            &bytes[22..38],
            &[0, 0, 0, 0, 1, 0, 32, 0, 2, 0, 0, 0, 41, 0, 0, 0]
        );
        assert_eq!(&bytes[38..], &[1, 2, 3, 4, 5]);
    }
}
