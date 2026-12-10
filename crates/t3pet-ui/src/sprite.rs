//! The pet's pixels: the built-in Pip sheet and its gaze frames, decoded once, with only the
//! active 192x208 frame copied into a reusable [`Pixels`] handle when it changes.
//!
//! Rune uploads a `Pixels` handle when its contents change, so a frame copy is one 160 KB upload
//! and no view rebuild; the sprite element keeps pointing at the same handle.

use std::fmt;

use rune::Pixels;
use t3pet_core::pet_model::{
    FRAME_H, FRAME_W, GAZE_H, GAZE_W, ROW_NAMES, has_look_rows, row_fps, rows_for_size, scan_sheet,
};
use t3pet_core::{GazeFrame, GazeKind, SheetMetrics};

const PIP_MANIFEST: &[u8] = include_bytes!("../../../assets/pets/pip/pet.json");
const PIP_SHEET: &[u8] = include_bytes!("../../../assets/pets/pip/spritesheet.png");
const PIP_GAZE: &[u8] = include_bytes!("../../../assets/pets/pip/gaze.png");

/// The largest sheet we decode: 8 columns by 11 rows of 192x208 frames, with slack.
const MAX_SHEET_WIDTH: u32 = 4096;
const MAX_SHEET_HEIGHT: u32 = 4096;
const MAX_SHEET_ALLOC: u64 = 64 * 1024 * 1024;

/// Below this alpha a pixel counts as unpainted when scanning the sheet (`sheet-grid.js`).
const ALPHA_MIN: u8 = 8;
/// The ground shadow the JS draws (`SHADOW_GONE` and the 44x8 art canvas in pet.js).
const SHADOW_W: u32 = 44;
const SHADOW_H: u32 = 8;
const SHADOW_GONE: f32 = 96.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpriteError(pub String);

impl fmt::Display for SpriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SpriteError {}

/// What was last copied into a pixels handle, so an unchanged frame costs nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameKey {
    Sheet(usize, usize),
    Gaze(usize, usize),
}

pub struct LoadedSprite {
    sheet: Vec<u8>,
    sheet_w: u32,
    rows: usize,
    gaze: Option<Vec<u8>>,
    /// Frames per row, frame rates and the idle box, handed to [`t3pet_core::PetSimulation`].
    pub metrics: SheetMetrics,
    /// The active 192x208 frame.
    pub pet_pixels: Pixels,
    /// The 44x8 ground shadow.
    pub shadow_pixels: Pixels,
    frame_scratch: Vec<u8>,
    shadow_scratch: Vec<u8>,
    frame_key: Option<FrameKey>,
    shadow_key: Option<(u32, u32)>,
    uploads: u32,
}

impl LoadedSprite {
    /// The built-in pet: embedded bytes, so the binary needs no files beside it.
    pub fn pip() -> Self {
        Self::load(PIP_SHEET, Some(PIP_GAZE), PIP_MANIFEST)
            .expect("the built-in Pip sheet is a build asset and must decode")
    }

    /// Decodes a Petdex/Codex sheet plus an optional gaze sheet and reads `manifest`'s `fps`.
    pub fn load(sheet: &[u8], gaze: Option<&[u8]>, manifest: &[u8]) -> Result<Self, SpriteError> {
        let (width, height, rgba) =
            decode(sheet).ok_or_else(|| SpriteError("the spritesheet did not decode".into()))?;
        let rows = rows_for_size(width, height) as usize;
        if rows == 0 {
            return Err(SpriteError(format!(
                "the spritesheet is {width}x{height}, not 8 frames of 192x208"
            )));
        }
        let scan = scan_sheet(&rgba, width as usize, height as usize, rows, ALPHA_MIN);
        let manifest: serde_json::Value =
            serde_json::from_slice(manifest).unwrap_or(serde_json::Value::Null);
        let named = &ROW_NAMES[..rows.min(ROW_NAMES.len())];
        let fps = row_fps(manifest.get("fps"), named, rows).fps;
        // A gaze image wins; a v2 sheet's two look rows are the gaze when it has none.
        let gaze_rgba = gaze.and_then(|bytes| {
            let (w, h, rgba) = decode(bytes)?;
            (w == GAZE_W && h == GAZE_H).then_some(rgba)
        });
        let kind = if gaze_rgba.is_some() {
            GazeKind::Grid
        } else if has_look_rows(&rgba, width as usize, rows, &scan.frames_per_row) {
            GazeKind::Ring
        } else {
            GazeKind::None
        };
        Ok(Self {
            sheet: rgba,
            sheet_w: width,
            rows,
            gaze: gaze_rgba,
            metrics: SheetMetrics {
                frames: scan.frames_per_row,
                fps,
                bounds: scan.idle_box,
                gaze: kind,
            },
            pet_pixels: Pixels::new(),
            shadow_pixels: Pixels::new(),
            frame_scratch: Vec::new(),
            shadow_scratch: Vec::new(),
            frame_key: None,
            shadow_key: None,
            uploads: 0,
        })
    }

    /// Copies the frame the simulation picked, unless it is already showing. A gaze frame wins
    /// over the animation's own frame, as `drawGaze` does.
    pub fn sync(&mut self, row: usize, col: usize, gaze: Option<GazeFrame>) {
        match gaze {
            Some(GazeFrame::Grid(i)) if self.gaze.is_some() => {
                self.blit_gaze(i % 3, i / 3);
            }
            Some(GazeFrame::Ring(i)) => self.blit_ring(i),
            _ => self.blit_frame(row, col),
        }
    }

    /// Copies one sheet frame into `pet_pixels`.
    pub fn blit_frame(&mut self, row: usize, col: usize) {
        if row >= self.rows || col >= 8 {
            return;
        }
        let key = FrameKey::Sheet(row, col);
        if self.frame_key == Some(key) {
            return;
        }
        if Self::copy(
            &self.pet_pixels,
            &mut self.frame_scratch,
            &self.sheet,
            self.sheet_w,
            col as u32 * FRAME_W,
            row as u32 * FRAME_H,
        ) {
            self.frame_key = Some(key);
            self.uploads += 1;
        }
    }

    /// Copies one 3x3 gaze frame into `pet_pixels`.
    pub fn blit_gaze(&mut self, gx: usize, gy: usize) {
        if gx >= 3 || gy >= 3 {
            return;
        }
        let Some(gaze) = self.gaze.as_deref() else {
            return;
        };
        let key = FrameKey::Gaze(gx, gy);
        if self.frame_key == Some(key) {
            return;
        }
        if Self::copy(
            &self.pet_pixels,
            &mut self.frame_scratch,
            gaze,
            GAZE_W,
            gx as u32 * FRAME_W,
            gy as u32 * FRAME_H,
        ) {
            self.frame_key = Some(key);
            self.uploads += 1;
        }
    }

    /// A v2 pet's look direction: 16 directions in rows 9 and 10, or the idle frame for the
    /// centre (`RING_CENTRE` in `src/shared/gaze.js`).
    fn blit_ring(&mut self, i: usize) {
        if i >= 16 {
            self.blit_frame(0, 0);
        } else {
            self.blit_frame(9 + i / 8, i % 8);
        }
    }

    /// Copies one frame out of a sheet into `dst`; false when the source is too short.
    fn copy(dst: &Pixels, scratch: &mut Vec<u8>, src: &[u8], src_w: u32, sx: u32, sy: u32) -> bool {
        let stride = FRAME_W as usize * 4;
        let needed = stride * FRAME_H as usize;
        scratch.resize(needed, 0);
        let src_stride = src_w as usize * 4;
        for y in 0..FRAME_H as usize {
            let from = (sy as usize + y) * src_stride + sx as usize * 4;
            let to = y * stride;
            let Some(pixels) = src.get(from..from + stride) else {
                return false;
            };
            scratch[to..to + stride].copy_from_slice(pixels);
        }
        let old = dst.replace(FRAME_W, FRAME_H, std::mem::take(scratch));
        *scratch = old;
        true
    }

    /// Redraws the ground shadow for this width and height (both in art pixels) and returns how
    /// opaque it is, the way `drawShadow()` does.
    pub fn shadow(&mut self, width: f32, alt: f32) -> f32 {
        let up = alt.max(0.0);
        let fade = (1.0 - up / SHADOW_GONE).max(0.0);
        let key = (
            (width.max(1.0) * 4.0).round() as u32,
            (up * 4.0).round() as u32,
        );
        if self.shadow_key != Some(key) {
            self.shadow_key = Some(key);
            self.draw_shadow(width, up, fade);
        }
        fade
    }

    fn draw_shadow(&mut self, width: f32, up: f32, fade: f32) {
        let k = 1.0 / (1.0 + up / 30.0);
        let rx = (width / 2.0) * (0.5 + 0.5 * k);
        let ry = 2.6 * (0.6 + 0.4 * k);
        let tone = [
            (70.0 * k * k + 10.0),
            (46.0 * k * k + 8.0),
            (24.0 * k * k + 6.0),
        ];
        let (cx, cy) = (SHADOW_W as f32 / 2.0, SHADOW_H as f32 / 2.0);
        let needed = SHADOW_W as usize * SHADOW_H as usize * 4;
        self.shadow_scratch.resize(needed, 0);
        self.shadow_scratch.fill(0);
        if fade > 0.0 {
            let y0 = (cy - ry).floor() as i32;
            let y1 = (cy + ry).ceil() as i32;
            let x0 = (cx - rx).floor() as i32;
            let x1 = (cx + rx).ceil() as i32;
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let dx = (x as f32 + 0.5 - cx) / rx;
                    let dy = (y as f32 + 0.5 - cy) / ry;
                    let d = dx * dx + dy * dy;
                    if d > 1.0 || x < 0 || y < 0 || x >= SHADOW_W as i32 || y >= SHADOW_H as i32 {
                        continue;
                    }
                    let a = if d < 0.35 {
                        tone[0]
                    } else if d < 0.7 {
                        tone[1]
                    } else {
                        tone[2]
                    };
                    let alpha = (a * fade).round().clamp(0.0, 255.0) as u8;
                    let at = (y as usize * SHADOW_W as usize + x as usize) * 4;
                    self.shadow_scratch[at + 3] = alpha;
                }
            }
        }
        let old = self.shadow_pixels.replace(
            SHADOW_W,
            SHADOW_H,
            std::mem::take(&mut self.shadow_scratch),
        );
        self.shadow_scratch = old;
    }
}

fn decode(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let image = decode_limited(bytes).ok()?.to_rgba8();
    Some((image.width(), image.height(), image.into_raw()))
}

/// Decodes a sheet or gaze image with size limits, so a tiny file that declares huge dimensions
/// is rejected before the decoder allocates them.
fn decode_limited(bytes: &[u8]) -> Result<image::DynamicImage, image::ImageError> {
    // Set field by field: `image::Limits` is non-exhaustive, so it cannot be built with a literal.
    let mut limits = image::Limits::no_limits();
    limits.max_image_width = Some(MAX_SHEET_WIDTH);
    limits.max_image_height = Some(MAX_SHEET_HEIGHT);
    limits.max_alloc = Some(MAX_SHEET_ALLOC);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes));
    reader.limits(limits);
    reader.with_guessed_format()?.decode()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        !crc
    }

    /// A valid PNG whose IHDR declares `width` by `height`, whatever the pixel data says.
    fn over_limit_png(width: u32, height: u32) -> Vec<u8> {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 255]))
            .write_to(
                &mut std::io::Cursor::new(&mut png),
                image::ImageFormat::Png,
            )
            .unwrap();
        // The IHDR data sits between its type tag and its CRC: width, height, then the bytes
        // for bit depth, colour type and methods.
        png[16..20].copy_from_slice(&width.to_be_bytes());
        png[20..24].copy_from_slice(&height.to_be_bytes());
        let crc = crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        png
    }

    #[test]
    fn pip_loads_with_its_rows_gaze_and_idle_box() {
        let sprite = LoadedSprite::pip();
        assert_eq!(sprite.rows, 9);
        assert_eq!(sprite.metrics.frames.len(), 9);
        assert!(sprite.metrics.frames[0] > 0);
        assert!(sprite.metrics.bounds.right < FRAME_W);
        assert!(sprite.metrics.bounds.bottom < FRAME_H);
        assert_eq!(sprite.metrics.gaze, GazeKind::Grid);
        assert_eq!(sprite.metrics.fps[0], 5.0, "Pip's idle row is 5 fps");
    }

    #[test]
    fn only_a_changed_frame_is_uploaded() {
        let mut sprite = LoadedSprite::pip();
        sprite.blit_frame(0, 0);
        assert_eq!(sprite.uploads, 1);
        let first = sprite.pet_pixels.to_rgba().unwrap().2;
        assert!(first.chunks(4).any(|p| p[3] > 0), "the frame has pixels");
        sprite.blit_frame(0, 0);
        assert_eq!(sprite.uploads, 1, "the same frame is not copied twice");
        sprite.blit_frame(7, 0);
        assert_eq!(sprite.uploads, 2);
        let second = sprite.pet_pixels.to_rgba().unwrap().2;
        assert_ne!(first, second, "a different frame reaches the handle");
    }

    #[test]
    fn a_gaze_frame_copies_from_the_gaze_sheet() {
        let mut sprite = LoadedSprite::pip();
        sprite.sync(0, 0, Some(GazeFrame::Grid(0)));
        assert_eq!(sprite.uploads, 1);
        let gaze = sprite.pet_pixels.to_rgba().unwrap().2;
        sprite.sync(0, 0, None);
        let idle = sprite.pet_pixels.to_rgba().unwrap().2;
        assert_ne!(gaze, idle);
    }

    #[test]
    fn the_shadow_fades_out_with_height() {
        let mut sprite = LoadedSprite::pip();
        assert_eq!(sprite.shadow(30.0, 0.0), 1.0);
        let ground = sprite.shadow_pixels.to_rgba().unwrap().2;
        assert!(ground.chunks(4).any(|p| p[3] > 0));
        let half = sprite.shadow(30.0, SHADOW_GONE / 2.0);
        assert!((half - 0.5).abs() < 1e-6);
        let high = sprite.shadow(30.0, SHADOW_GONE);
        assert_eq!(high, 0.0);
        let gone = sprite.shadow_pixels.to_rgba().unwrap().2;
        assert!(gone.chunks(4).all(|p| p[3] == 0), "nothing left to draw");
    }

    #[test]
    fn a_frame_outside_the_sheet_is_ignored() {
        let mut sprite = LoadedSprite::pip();
        sprite.blit_frame(99, 0);
        sprite.blit_gaze(9, 9);
        assert_eq!(sprite.uploads, 0);
    }

    #[test]
    fn an_image_over_the_size_limit_does_not_decode() {
        assert!(decode(&over_limit_png(60_000, 60_000)).is_none());
    }

    #[test]
    fn a_normal_image_still_decodes() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(FRAME_W, FRAME_H, image::Rgba([1, 2, 3, 255]))
            .write_to(
                &mut std::io::Cursor::new(&mut png),
                image::ImageFormat::Png,
            )
            .unwrap();
        let (width, height, rgba) = decode(&png).unwrap();
        assert_eq!((width, height), (FRAME_W, FRAME_H));
        assert_eq!(rgba.len(), (FRAME_W * FRAME_H * 4) as usize);
    }
}
