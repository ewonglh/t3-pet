//! The tray icon pixels every platform's tray shares, from the dedicated square artwork
//! (`assets/icons/pip.png`).

/// The tray icon's size in physical pixels (32 covers the 2x representation of a 16 pt icon).
const ICON_PX: u32 = 32;

/// The 32×32 RGBA tray icon from a square artwork PNG, kept separate from `Icon` so it can be
/// checked without a desktop. Empty, corrupt and non-square inputs are rejected.
pub fn tray_icon_rgba(png: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    if png.is_empty() {
        return Err("the icon artwork is empty".to_owned());
    }
    let image = image::load_from_memory(png)
        .map_err(|err| format!("could not read the icon artwork: {err}"))?
        .to_rgba8();
    let (width, height) = (image.width(), image.height());
    if width == 0 || height == 0 {
        return Err(format!("the icon artwork is empty ({width}x{height})"));
    }
    if width != height {
        return Err(format!(
            "the icon artwork must be square, got {width}x{height}"
        ));
    }
    let icon = image::imageops::resize(
        &image,
        ICON_PX,
        ICON_PX,
        image::imageops::FilterType::Lanczos3,
    );
    Ok((icon.into_raw(), ICON_PX, ICON_PX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};
    use std::path::Path;

    /// A pixel this opaque counts as painted artwork.
    const ALPHA_MIN: u8 = 16;

    fn png(width: u32, height: u32, fill: [u8; 4]) -> Vec<u8> {
        let image = RgbaImage::from_pixel(width, height, Rgba(fill));
        let mut bytes = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .expect("a test PNG encodes");
        bytes
    }

    #[test]
    fn the_dedicated_artwork_becomes_a_32_pixel_tray_icon_with_alpha() {
        let artwork = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons/pip.png");
        let bytes = std::fs::read(&artwork).expect("the dedicated Pip icon is part of the repo");
        let decoded = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!((decoded.width(), decoded.height()), (512, 512));
        let (rgba, width, height) = tray_icon_rgba(&bytes).expect("the artwork decodes");
        assert_eq!((width, height), (ICON_PX, ICON_PX));
        assert_eq!(rgba.len(), (ICON_PX * ICON_PX * 4) as usize);
        let alpha = |px: u32| rgba[(px * 4 + 3) as usize];
        // Pip's face is solid somewhere, and the transparent canvas around it is kept.
        assert!((0..ICON_PX * ICON_PX).any(|px| alpha(px) >= 248));
        assert_eq!(alpha(0), 0, "the top-left corner stays transparent");
        assert_eq!(
            alpha(ICON_PX * ICON_PX - 1),
            0,
            "the bottom-right corner stays transparent"
        );
    }

    #[test]
    fn a_square_icon_keeps_its_canvas_instead_of_cropping_to_a_subject() {
        // A 32×32 canvas with one painted corner pixel: no crop or re-centring may move it.
        let mut image = RgbaImage::from_pixel(ICON_PX, ICON_PX, Rgba([0, 0, 0, 0]));
        image.put_pixel(0, 0, Rgba([255, 128, 0, 255]));
        let mut bytes = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        let (rgba, width, height) = tray_icon_rgba(&bytes).unwrap();
        assert_eq!((width, height), (ICON_PX, ICON_PX));
        assert_eq!(&rgba[0..4], &[255, 128, 0, 255]);
        assert_eq!(rgba[rgba.len() - 1], 0);
    }

    #[test]
    fn a_small_square_icon_is_scaled_up_to_32_pixels() {
        let (rgba, width, height) = tray_icon_rgba(&png(8, 8, [255, 128, 0, 255])).unwrap();
        assert_eq!((width, height), (ICON_PX, ICON_PX));
        assert_eq!(rgba.len(), (ICON_PX * ICON_PX * 4) as usize);
        assert!(rgba.iter().skip(3).step_by(4).all(|&a| a >= ALPHA_MIN));
    }

    #[test]
    fn non_square_corrupt_and_empty_icons_are_rejected() {
        let wide = png(8, 4, [255, 128, 0, 255]);
        let error = tray_icon_rgba(&wide).unwrap_err();
        assert!(error.contains("square"), "{error}");
        let tall = png(4, 8, [255, 128, 0, 255]);
        assert!(tray_icon_rgba(&tall).unwrap_err().contains("square"));
        let corrupt = tray_icon_rgba(b"not a png").unwrap_err();
        assert!(corrupt.contains("could not read"), "{corrupt}");
        let empty = tray_icon_rgba(&[]).unwrap_err();
        assert!(empty.contains("empty"), "{empty}");
    }
}
