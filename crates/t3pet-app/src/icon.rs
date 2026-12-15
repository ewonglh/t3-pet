//! The app icon's pure helpers: resample the dedicated square artwork (`assets/icons/pip.png`)
//! and wrap the PNGs in an ICO container.
//!
//! `build.rs` compiles this file too (as `mod icon`) to write `build/icon.ico` and the exe's
//! resource; the app crate compiles it under `cfg(test)` so the helpers have tests. Keep it free
//! of crate imports: the build script has none of the app's dependencies.

/// The sizes Windows asks an .ico for: taskbar, Alt+Tab, Explorer, shortcuts, large icons.
pub const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
/// The smallest canvas the artwork may have: the largest entry is 256, so a smaller master would
/// have to be upsampled.
pub const MIN_CANVAS: u32 = 256;

/// Fails unless the artwork is a square, non-empty canvas at least [`MIN_CANVAS`] pixels wide.
pub fn check_canvas(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err(format!("the icon artwork is empty ({width}x{height})"));
    }
    if width != height {
        return Err(format!(
            "the icon artwork must be square, got {width}x{height}"
        ));
    }
    if width < MIN_CANVAS {
        return Err(format!(
            "the icon artwork is {width}x{height}, smaller than the {MIN_CANVAS}px master"
        ));
    }
    Ok(())
}

/// A box-filter resample of the whole `width`×`width` RGBA canvas to `size`×`size`. The canvas is
/// kept as drawn, transparent margins included: nothing is cropped or re-centred, so the icon
/// keeps the same framing at every size.
pub fn resize(rgba: &[u8], width: u32, size: u32) -> Vec<u8> {
    let mut out = vec![0u8; (size * size * 4) as usize];
    if width == 0 || size == 0 {
        return out;
    }
    for y in 0..size {
        let y0 = (y as u64 * width as u64 / size as u64) as u32;
        let y1 = (((y + 1) as u64 * width as u64 / size as u64) as u32)
            .max(y0 + 1)
            .min(width);
        for x in 0..size {
            let x0 = (x as u64 * width as u64 / size as u64) as u32;
            let x1 = (((x + 1) as u64 * width as u64 / size as u64) as u32)
                .max(x0 + 1)
                .min(width);
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let at = ((sy * width + sx) * 4) as usize;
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
            out[at] = ((r + n / 2) / n) as u8;
            out[at + 1] = ((g + n / 2) / n) as u8;
            out[at + 2] = ((b + n / 2) / n) as u8;
            out[at + 3] = ((a + n / 2) / n) as u8;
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
    use std::path::Path;

    /// A 2×2 canvas (stride 2): transparent top-left, painted elsewhere, so margins are visible.
    fn canvas() -> Vec<u8> {
        vec![0, 0, 0, 0, 255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255]
    }

    #[test]
    fn every_size_windows_asks_for_is_written() {
        assert_eq!(SIZES, [16, 24, 32, 48, 64, 128, 256]);
    }

    #[test]
    fn the_canvas_check_rejects_empty_non_square_and_tiny_artwork() {
        assert!(check_canvas(0, 0).unwrap_err().contains("empty"));
        assert!(check_canvas(512, 0).unwrap_err().contains("empty"));
        assert!(check_canvas(512, 256).unwrap_err().contains("square"));
        assert!(check_canvas(256, 512).unwrap_err().contains("square"));
        let tiny = check_canvas(128, 128).unwrap_err();
        assert!(tiny.contains("smaller"), "{tiny}");
        assert!(check_canvas(256, 256).is_ok());
        assert!(check_canvas(512, 512).is_ok());
    }

    #[test]
    fn resizing_averages_the_whole_canvas_into_a_square_of_the_size_asked_for() {
        let rgba = canvas();
        // 2 -> 1: the average of all four pixels, transparency included.
        assert_eq!(resize(&rgba, 2, 1), vec![64, 64, 64, 191]);
        // 2 -> 2 keeps the canvas exactly.
        assert_eq!(resize(&rgba, 2, 2), rgba);
        // 2 -> 4 replicates each pixel into a 2×2 block, so the transparent corner stays put.
        let up = resize(&rgba, 2, 4);
        assert_eq!(up.len(), 4 * 4 * 4);
        assert_eq!(&up[0..4], &[0, 0, 0, 0]);
        assert_eq!(&up[(3 * 4 + 3) * 4..], &[0, 0, 255, 255]);
        assert_eq!(&up[3 * 4 * 4..3 * 4 * 4 + 4], &[0, 255, 0, 255]);
        // Downsampling the upsampled canvas returns to the original.
        assert_eq!(resize(&up, 4, 2), rgba);
    }

    #[test]
    fn the_committed_artwork_is_a_512_square_rgba_canvas() {
        let artwork = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons/pip.png");
        let bytes = std::fs::read(&artwork).expect("the dedicated Pip icon is part of the repo");
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
        assert_eq!((width, height), (512, 512));
        // 8-bit RGBA (colour type 6), not interlaced: the canvas the icon is resampled from.
        assert_eq!(bytes[24], 8);
        assert_eq!(bytes[25], 6);
        assert_eq!(bytes[28], 0);
        check_canvas(width, height).unwrap();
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

    #[test]
    fn the_ico_directory_lists_every_size_at_increasing_offsets() {
        let entries: Vec<(u32, Vec<u8>)> = SIZES
            .iter()
            .map(|&size| (size, vec![size as u8; 4]))
            .collect();
        let bytes = ico(&entries);
        assert_eq!(&bytes[0..6], &[0, 0, 1, 0, 7, 0]);
        let mut expected = 6 + SIZES.len() * 16;
        for (index, size) in SIZES.iter().enumerate() {
            let entry = &bytes[6 + index * 16..6 + (index + 1) * 16];
            let side = if *size >= 256 { 0 } else { *size as u8 };
            assert_eq!(entry[0], side);
            assert_eq!(entry[1], side);
            assert_eq!(u16::from_le_bytes([entry[4], entry[5]]), 1);
            assert_eq!(u16::from_le_bytes([entry[6], entry[7]]), 32);
            assert_eq!(u32::from_le_bytes(entry[8..12].try_into().unwrap()), 4);
            assert_eq!(
                u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize,
                expected
            );
            expected += 4;
        }
        assert_eq!(bytes.len(), expected);
    }
}
