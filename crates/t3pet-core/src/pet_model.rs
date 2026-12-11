//! Loads Petdex/Codex pet folders and the sheet layout their art follows.
//!
//! The format is not ours, so parsing stays tolerant: a pet made for another app should load
//! rather than fail validation. No third-party art lives here; only the built-in Pip is read from
//! the repository, and only tests build stand-in folders in a temp directory.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// Columns in every Petdex sheet.
pub const COLS: usize = 8;
pub const FRAME_W: u32 = 192;
pub const FRAME_H: u32 = 208;
/// The standard sheet's rows.
pub const V1_ROWS: u8 = 9;
/// The v2 sheet's rows: two extra look-direction rows.
pub const V2_ROWS: u8 = 11;
pub const SHEET_W: u32 = FRAME_W * COLS as u32;
/// Row order of the standard sheet.
pub const ROW_NAMES: [&str; 9] = [
    "idle",
    "running-right",
    "running-left",
    "waving",
    "jumping",
    "failed",
    "waiting",
    "running",
    "review",
];

/// The optional gaze image: a 3x3 grid of 192x208 frames.
pub const GAZE_W: u32 = FRAME_W * 3;
pub const GAZE_H: u32 = FRAME_H * 3;

/// Rows for a sheet of this pixel size, or 0 when it is not a supported sheet.
pub fn rows_for_size(width: u32, height: u32) -> u8 {
    if width != SHEET_W {
        return 0;
    }
    if height == FRAME_H * V1_ROWS as u32 {
        V1_ROWS
    } else if height == FRAME_H * V2_ROWS as u32 {
        V2_ROWS
    } else {
        0
    }
}

/// The box around the painted pixels of the idle row, in frame pixels (inclusive).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameBox {
    pub left: u32,
    pub right: u32,
    pub top: u32,
    pub bottom: u32,
}

/// Frames actually drawn on each row, plus the idle row's painted box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetScan {
    pub frames_per_row: Vec<usize>,
    pub idle_box: FrameBox,
}

/// Frames drawn on each row (the last non-empty frame plus one), and the idle row's box.
pub fn scan_sheet(
    rgba: &[u8],
    width: usize,
    height: usize,
    rows: usize,
    alpha_min: u8,
) -> SheetScan {
    let mut frames_per_row = Vec::with_capacity(rows);
    let mut left = FRAME_W;
    let mut right: i64 = -1;
    let mut top = FRAME_H;
    let mut bottom: i64 = -1;
    if rgba.len() < width.saturating_mul(height).saturating_mul(4) {
        return SheetScan {
            frames_per_row: vec![0; rows],
            idle_box: FrameBox {
                left: 0,
                right: FRAME_W - 1,
                top: 0,
                bottom: FRAME_H - 1,
            },
        };
    }
    for row in 0..rows {
        let mut last: i64 = -1;
        for col in 0..COLS {
            let x0 = col as u32 * FRAME_W;
            let y0 = row as u32 * FRAME_H;
            let mut painted = false;
            'rows: for y in 0..FRAME_H {
                let mut i = (((y0 + y) as usize * width) + x0 as usize) * 4 + 3;
                for x in 0..FRAME_W {
                    if rgba[i] > alpha_min {
                        painted = true;
                        if row == 0 {
                            left = left.min(x);
                            right = right.max(x as i64);
                            top = top.min(y);
                            bottom = bottom.max(y as i64);
                        } else {
                            break 'rows;
                        }
                    }
                    i += 4;
                }
            }
            if painted {
                last = col as i64;
            }
        }
        frames_per_row.push((last + 1) as usize);
    }
    let idle_box = if right < 0 {
        FrameBox {
            left: 0,
            right: FRAME_W - 1,
            top: 0,
            bottom: FRAME_H - 1,
        }
    } else {
        FrameBox {
            left,
            right: right as u32,
            top,
            bottom: bottom as u32,
        }
    };
    SheetScan {
        frames_per_row,
        idle_box,
    }
}

/// Whether a v2 sheet really holds the 16 look directions in rows 9 and 10 (8 painted frames each),
/// and the two rows are not the same art on both.
pub fn has_look_rows(rgba: &[u8], width: usize, rows: usize, frames_per_row: &[usize]) -> bool {
    if rows != V2_ROWS as usize || width != SHEET_W as usize {
        return false;
    }
    if frames_per_row.get(9) != Some(&COLS) || frames_per_row.get(10) != Some(&COLS) {
        return false;
    }
    let row_bytes = width * 4;
    let a = 9 * FRAME_H as usize * row_bytes;
    let b = 10 * FRAME_H as usize * row_bytes;
    let n = FRAME_H as usize * row_bytes;
    if rgba.len() < b + n {
        return false;
    }
    rgba[a..a + n] != rgba[b..b + n]
}

/// Width and height from an image header, or `None`. Supports PNG and WebP (lossy, lossless and
/// extended).
pub fn read_image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be32 = |at: usize| -> Option<u32> {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let le16 = |at: usize| -> Option<u16> {
        bytes
            .get(at..at + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    let le24 = |at: usize| -> Option<u32> {
        bytes
            .get(at..at + 3)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], 0]))
    };
    let le32 = |at: usize| -> Option<u32> {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    if bytes.len() >= 24 && be32(0) == Some(0x8950_4e47) && bytes.get(12..16) == Some(b"IHDR") {
        return Some((be32(16)?, be32(20)?));
    }
    if bytes.len() >= 30 && bytes.get(0..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        let kind = bytes.get(12..16)?;
        if kind == b"VP8X" {
            return Some((1 + le24(24)?, 1 + le24(27)?));
        }
        if kind == b"VP8L" {
            let v = le32(21)?;
            return Some(((v & 0x3fff) + 1, ((v >> 14) & 0x3fff) + 1));
        }
        if kind == b"VP8 " {
            return Some(((le16(26)? & 0x3fff) as u32, (le16(28)? & 0x3fff) as u32));
        }
    }
    None
}

/// A pet animation, named as the controller picks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PetAnim {
    Idle,
    Sleep,
    Land,
    Working,
    Waiting,
    Error,
    Done,
    Petted,
    Wake,
    Walk,
    Run,
    Picked,
    Fall,
    Hurt,
    Dizzy,
    Ouch,
}

impl PetAnim {
    pub const ALL: [PetAnim; 16] = [
        PetAnim::Idle,
        PetAnim::Sleep,
        PetAnim::Land,
        PetAnim::Working,
        PetAnim::Waiting,
        PetAnim::Error,
        PetAnim::Done,
        PetAnim::Petted,
        PetAnim::Wake,
        PetAnim::Walk,
        PetAnim::Run,
        PetAnim::Picked,
        PetAnim::Fall,
        PetAnim::Hurt,
        PetAnim::Dizzy,
        PetAnim::Ouch,
    ];

    pub fn name(self) -> &'static str {
        match self {
            PetAnim::Idle => "idle",
            PetAnim::Sleep => "sleep",
            PetAnim::Land => "land",
            PetAnim::Working => "working",
            PetAnim::Waiting => "waiting",
            PetAnim::Error => "error",
            PetAnim::Done => "done",
            PetAnim::Petted => "petted",
            PetAnim::Wake => "wake",
            PetAnim::Walk => "walk",
            PetAnim::Run => "run",
            PetAnim::Picked => "picked",
            PetAnim::Fall => "fall",
            PetAnim::Hurt => "hurt",
            PetAnim::Dizzy => "dizzy",
            PetAnim::Ouch => "ouch",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|anim| anim.name() == name)
    }

    /// What the animation does with the pet's body: a stationary loop, movement, or a bounded
    /// reaction.
    pub fn kind(self) -> AnimKind {
        match self {
            PetAnim::Idle
            | PetAnim::Sleep
            | PetAnim::Working
            | PetAnim::Waiting
            | PetAnim::Error => AnimKind::Idle,
            PetAnim::Walk | PetAnim::Run | PetAnim::Picked | PetAnim::Fall => AnimKind::Move,
            PetAnim::Land
            | PetAnim::Petted
            | PetAnim::Wake
            | PetAnim::Hurt
            | PetAnim::Dizzy
            | PetAnim::Ouch
            | PetAnim::Done => AnimKind::Oneshot,
        }
    }

    /// Stationary loops pause between plays. Unknown names are not idle.
    pub fn is_idle_anim(self) -> bool {
        self.kind() == AnimKind::Idle
    }

    /// The sheet row this animation plays. `facing` is negative to run left.
    pub fn row_for(self, facing: Option<i32>) -> usize {
        let row = match self {
            PetAnim::Idle | PetAnim::Sleep | PetAnim::Land => "idle",
            PetAnim::Working => "running",
            PetAnim::Waiting => "waiting",
            PetAnim::Error => "failed",
            PetAnim::Done | PetAnim::Petted | PetAnim::Wake => "waving",
            PetAnim::Walk | PetAnim::Run => "running-right",
            PetAnim::Picked | PetAnim::Fall => "jumping",
            PetAnim::Hurt | PetAnim::Dizzy | PetAnim::Ouch => "failed",
        };
        let row = if row == "running-right" && facing.is_some_and(|f| f < 0) {
            "running-left"
        } else {
            row
        };
        ROW_NAMES.iter().position(|name| *name == row).unwrap_or(0)
    }
}

/// The three kinds of animation playback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimKind {
    /// A stationary loop that rests between plays.
    Idle,
    /// Continuous movement or being carried; loops with no pause.
    Move,
    /// A bounded reaction: plays its row once.
    Oneshot,
}

/// The unknown animation fallback: idle's row, never a pause.
pub fn row_for(name: &str, facing: Option<i32>) -> usize {
    PetAnim::from_name(name)
        .unwrap_or(PetAnim::Idle)
        .row_for(facing)
}

// ---- playback timing -------------------------------------------------------------------

pub const DEFAULT_FPS: f32 = 8.0;
pub const MIN_FPS: f32 = 1.0;
pub const MAX_FPS: f32 = 60.0;
pub const FPS_SETTING_MIN: i64 = 1;
pub const FPS_SETTING_MAX: i64 = 30;

fn valid_fps(fps: f32) -> bool {
    fps.is_finite() && (MIN_FPS..=MAX_FPS).contains(&fps)
}

/// Per-row frame rates, one per sheet row, plus any warnings about the manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct RowFps {
    pub fps: Vec<f32>,
    pub warnings: Vec<String>,
}

/// `raw` is the `fps` value from `pet.json`; `row_names` the sheet's row names in order.
pub fn row_fps(raw: Option<&Value>, row_names: &[&str], row_count: usize) -> RowFps {
    let mut fps = vec![DEFAULT_FPS; row_count];
    let mut warnings = Vec::new();
    let Some(raw) = raw else {
        return RowFps { fps, warnings };
    };
    if let Some(number) = raw.as_f64() {
        let number = number as f32;
        if valid_fps(number) {
            fps.fill(number);
        } else {
            warnings.push(format!(
                "fps {number} is outside {} to {}; using {}",
                MIN_FPS, MAX_FPS, DEFAULT_FPS
            ));
        }
        return RowFps { fps, warnings };
    }
    if let Value::Object(map) = raw {
        for (name, value) in map {
            match row_names.iter().position(|row| row == name) {
                Some(i) if i < row_count => match value.as_f64() {
                    Some(v) if valid_fps(v as f32) => fps[i] = v as f32,
                    _ => warnings.push(format!(
                        "fps for \"{name}\" is not a number from {} to {}; using {}",
                        MIN_FPS, MAX_FPS, DEFAULT_FPS
                    )),
                },
                _ => warnings.push(format!("fps names an unknown row \"{name}\"")),
            }
        }
        return RowFps { fps, warnings };
    }
    warnings.push(format!(
        "fps must be a number or an object of row name to number; using {DEFAULT_FPS}"
    ));
    RowFps { fps, warnings }
}

/// A user-configured frame rate overrides every row when it is an integer in 1..=30.
pub fn override_fps(base_fps: Option<&[f32]>, rows: usize, override_fps: Option<i64>) -> Vec<f32> {
    if let Some(override_fps) = override_fps
        && (FPS_SETTING_MIN..=FPS_SETTING_MAX).contains(&override_fps)
    {
        return vec![override_fps as f32; rows];
    }
    match base_fps {
        Some(base) => base.to_vec(),
        None => vec![DEFAULT_FPS; rows],
    }
}

/// Seconds to play every frame of a row once.
pub fn one_shot_seconds(frames: usize, fps: f32) -> f64 {
    frames.max(1) as f64
        / if valid_fps(fps) {
            fps as f64
        } else {
            DEFAULT_FPS as f64
        }
}

/// Where a stationary loop is at `t` seconds into its clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IdleCycle {
    pub col: usize,
    pub resting: bool,
    pub wait_ms: f64,
}

/// Plays frames 0..frames once at `fps`, rests on frame 0 for `delay_ms`, then repeats.
pub fn idle_cycle(t: f64, frames: usize, fps: f32, delay_ms: f64) -> IdleCycle {
    let n = frames.max(1);
    let rate = if valid_fps(fps) {
        fps as f64
    } else {
        DEFAULT_FPS as f64
    };
    let delay = if delay_ms.is_finite() {
        delay_ms.max(0.0) / 1000.0
    } else {
        0.0
    };
    let play = n as f64 / rate;
    let clock = if t.is_finite() { t.max(0.0) } else { 0.0 };
    let at = clock % (play + delay);
    if at < play {
        let col = n.min(1 + (at * rate).floor() as usize) - 1;
        return IdleCycle {
            col,
            resting: false,
            wait_ms: ((col + 1) as f64 / rate - at) * 1000.0,
        };
    }
    IdleCycle {
        col: 0,
        resting: true,
        wait_ms: (play + delay - at) * 1000.0,
    }
}

// ---- gaze -------------------------------------------------------------------------------

pub const GAZE_COLS: usize = 3;
pub const GAZE_ROWS: usize = 3;
/// The frame order, row by row.
pub const GAZE_NAMES: [&str; 9] = [
    "up-left",
    "up",
    "up-right",
    "left",
    "centre",
    "right",
    "down-left",
    "down",
    "down-right",
];
pub const GAZE_CENTRE: usize = 4;
/// Each frame's direction as degrees clockwise from +x (screen coordinates, so up is -90);
/// `None` for the centre frame.
pub const GAZE_DEGREES: [Option<f64>; 9] = [
    Some(-135.0),
    Some(-90.0),
    Some(-45.0),
    Some(180.0),
    None,
    Some(0.0),
    Some(135.0),
    Some(90.0),
    Some(45.0),
];

pub fn is_gaze_sheet(width: u32, height: u32) -> bool {
    width == GAZE_W && height == GAZE_H
}

/// The smallest difference between two angles, always in 0..=PI.
pub fn angle_gap(a: f64, b: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let mut d = (a - b) % tau;
    if d > std::f64::consts::PI {
        d -= tau;
    }
    if d < -std::f64::consts::PI {
        d += tau;
    }
    d.abs()
}

/// The nearest of the eight directions to an angle in radians. Never the centre frame.
pub fn frame_for_angle(rad: f64) -> usize {
    let mut best = 0;
    let mut best_gap = f64::INFINITY;
    for (i, degrees) in GAZE_DEGREES.iter().enumerate() {
        let Some(degrees) = degrees else {
            continue;
        };
        let gap = angle_gap(rad, degrees.to_radians());
        if gap < best_gap {
            best_gap = gap;
            best = i;
        }
    }
    best
}

/// Which gaze frame to show for a cursor at `(cx, cy)` relative to the sprite centre.
pub fn frame_for_cursor(sx: f64, sy: f64, cx: f64, cy: f64, near: f64) -> usize {
    let dx = cx - sx;
    let dy = cy - sy;
    if dx * dx + dy * dy <= near * near {
        GAZE_CENTRE
    } else {
        frame_for_angle(dy.atan2(dx))
    }
}

pub const RING_STEPS: usize = 16;
pub const RING_FIRST_ROW: usize = 9;
pub const RING_COLS: usize = 8;
pub const RING_STEP_DEG: f64 = 360.0 / RING_STEPS as f64;
/// The frame to show when the cursor is too close: the idle frame, not one of the 16.
pub const RING_CENTRE: usize = RING_STEPS;

/// The direction frame `i` faces, in degrees clockwise from +x (up is -90).
pub fn ring_degrees(i: usize) -> f64 {
    let d = -90.0 + i as f64 * RING_STEP_DEG;
    if d > 180.0 { d - 360.0 } else { d }
}

/// Row and column of direction frame `i` on the sheet.
pub fn ring_cell(i: usize) -> (usize, usize) {
    (RING_FIRST_ROW + i / RING_COLS, i % RING_COLS)
}

/// The nearest of the 16 directions to an angle in radians.
pub fn ring_frame_for_angle(rad: f64) -> usize {
    let from_up = ((rad.to_degrees() + 90.0) % 360.0 + 360.0) % 360.0;
    ((from_up / RING_STEP_DEG).round() as usize) % RING_STEPS
}

/// A look frame for a cursor around the sprite: one of 0..=15, or [`RING_CENTRE`].
pub fn ring_frame_for_cursor(sx: f64, sy: f64, cx: f64, cy: f64, near: f64) -> usize {
    let dx = cx - sx;
    let dy = cy - sy;
    if dx * dx + dy * dy <= near * near {
        RING_CENTRE
    } else {
        ring_frame_for_angle(dy.atan2(dx))
    }
}

// ---- pet folders ------------------------------------------------------------------------

pub const MAX_JSON_BYTES: u64 = 64 * 1024;
pub const MAX_SHEET_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_LISTED: usize = 100;
/// The pet key rule: letters, digits, dot, dash and underscore.
pub const PET_KEY: &str = r"^[\w.-]+$";
pub const DEFAULT_PET_RELATIVE: &str = "assets/pets/pip";

/// The image kind a pet file may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mime {
    Png,
    Webp,
}

impl Mime {
    pub fn as_str(self) -> &'static str {
        match self {
            Mime::Png => "image/png",
            Mime::Webp => "image/webp",
        }
    }
}

/// One image a pet names: its kind, and the bytes when the caller asked for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetImage {
    pub mime: Mime,
    pub bytes: Option<Vec<u8>>,
}

/// A validated pet folder.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedPet {
    pub dir: PathBuf,
    pub id: String,
    pub name: String,
    pub rows: u8,
    pub size: (u32, u32),
    pub mime: Mime,
    pub bytes: Option<Vec<u8>>,
    pub gaze: Option<PetImage>,
    pub fps: Vec<f32>,
    pub warnings: Vec<String>,
}

/// Why a pet could not be used. The message is what the caller falls back from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetError(pub String);

impl std::fmt::Display for PetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PetError {}

fn fail(reason: impl Into<String>) -> PetError {
    PetError(reason.into())
}

/// True for the pet key rule: letters, digits, dot, dash and underscore, but never `.` or `..`.
pub fn valid_pet_key(key: &str) -> bool {
    !key.is_empty()
        && key != "."
        && key != ".."
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn read_pet_image(
    dir: &Path,
    rel: Option<&Value>,
    field: &str,
    header_only: bool,
) -> Result<(Mime, Vec<u8>), PetError> {
    let label = match field {
        "spritesheetPath" => "spritesheet",
        "gazePath" => "gaze image",
        other => other,
    };
    let Some(rel) = rel.and_then(Value::as_str).filter(|rel| !rel.is_empty()) else {
        return Err(fail(format!("pet.json has no {field}")));
    };
    let rel_path = Path::new(rel);
    let outside = rel_path.is_absolute()
        || rel_path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir));
    if outside {
        return Err(fail(format!("{field} points outside the pet folder")));
    }
    let mime = match rel_path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("webp") => Mime::Webp,
        Some("png") => Mime::Png,
        _ => return Err(fail(format!("{field} must be .webp or .png"))),
    };
    let file = dir.join(rel_path);
    let Ok(metadata) = std::fs::metadata(&file) else {
        return Err(fail(format!("cannot read {label} (not found)")));
    };
    if metadata.len() > MAX_SHEET_BYTES {
        return Err(fail(format!("{label} is too large")));
    }
    let bytes = if header_only {
        let mut buf = Vec::new();
        match std::fs::File::open(&file).and_then(|f| f.take(64).read_to_end(&mut buf)) {
            Ok(_) => buf,
            Err(error) => return Err(fail(format!("cannot read {label} ({error})"))),
        }
    } else {
        match std::fs::read(&file) {
            Ok(bytes) => bytes,
            Err(error) => return Err(fail(format!("cannot read {label} ({error})"))),
        }
    };
    Ok((mime, bytes))
}

fn text(value: Option<&Value>, fallback: &str) -> String {
    match value.and_then(Value::as_str) {
        Some(text) if !text.trim().is_empty() => text.trim().chars().take(80).collect(),
        _ => fallback.to_owned(),
    }
}

/// Reads and validates one pet folder. `header_only` stops at the first 64 bytes of each image,
/// which is all listing and validation need.
pub fn load_pet_folder(dir: &Path, header_only: bool) -> Result<LoadedPet, PetError> {
    let json_path = dir.join("pet.json");
    let metadata = std::fs::metadata(&json_path)
        .map_err(|error| fail(format!("cannot read pet.json ({error})")))?;
    if metadata.len() > MAX_JSON_BYTES {
        return Err(fail("pet.json is too large"));
    }
    let json_text = std::fs::read_to_string(&json_path)
        .map_err(|error| fail(format!("cannot read pet.json ({error})")))?;
    let manifest: Value = serde_json::from_str(&json_text)
        .map_err(|error| fail(format!("cannot read pet.json ({error})")))?;
    if !manifest.is_object() {
        return Err(fail("pet.json is not an object"));
    }

    let (mime, sheet_bytes) = read_pet_image(
        dir,
        manifest.get("spritesheetPath"),
        "spritesheetPath",
        header_only,
    )?;
    let Some(size) = read_image_size(&sheet_bytes) else {
        return Err(fail("spritesheet is not a readable PNG or WebP"));
    };
    let rows = rows_for_size(size.0, size.1);
    if rows == 0 {
        return Err(fail(format!(
            "spritesheet is {}x{}; expected 1536 wide and 1872 or 2288 tall",
            size.0, size.1
        )));
    }

    let fallback_id = dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("pet")
        .to_owned();
    let id = text(manifest.get("id"), &fallback_id);
    let name = text(manifest.get("displayName"), &id);
    let row_fps = row_fps(manifest.get("fps"), &ROW_NAMES, rows as usize);
    let mut warnings = row_fps.warnings;
    let mut gaze = None;
    if let Some(gaze_value) = manifest.get("gazePath") {
        match read_pet_image(dir, Some(gaze_value), "gazePath", header_only) {
            Err(error) => warnings.push(format!("gaze image ignored: {error}")),
            Ok((gaze_mime, gaze_bytes)) => match read_image_size(&gaze_bytes) {
                None => warnings.push("gaze image ignored: not a readable PNG or WebP".to_owned()),
                Some((w, h)) if !is_gaze_sheet(w, h) => warnings.push(format!(
                    "gaze image ignored: it is {w}x{h}; expected {GAZE_W}x{GAZE_H}"
                )),
                Some(_) => {
                    gaze = Some(PetImage {
                        mime: gaze_mime,
                        bytes: if header_only { None } else { Some(gaze_bytes) },
                    })
                }
            },
        }
    }

    Ok(LoadedPet {
        dir: dir.to_path_buf(),
        id,
        name,
        rows,
        size,
        mime,
        bytes: if header_only { None } else { Some(sheet_bytes) },
        gaze,
        fps: row_fps.fps,
        warnings,
    })
}

/// Where a listed pet came from, and so which root a removal takes it from: Petdex's folder or
/// Codex's (#165). A pet is listed from one folder only, so it is removed from that one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetSource {
    Petdex,
    Codex,
}

impl PetSource {
    pub fn as_str(self) -> &'static str {
        match self {
            PetSource::Petdex => "petdex",
            PetSource::Codex => "codex",
        }
    }
}

/// One row of the pet menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedPet {
    pub key: String,
    pub name: String,
    pub rows: u8,
    pub source: PetSource,
}

/// The folders where Petdex and Codex install pets. `T3PET_PETDEX_DIR` points the first at a
/// throwaway folder for a test; it is never saved.
pub fn pet_roots() -> Vec<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default();
    let petdex = std::env::var_os("T3PET_PETDEX_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".petdex").join("pets"));
    vec![petdex, home.join(".codex").join("pets")]
}

/// Pets installed in the given roots, sorted by display name. A pet in an earlier root hides one
/// with the same key in a later root. Broken folders are skipped.
pub fn list_pets(roots: &[PathBuf]) -> Vec<ListedPet> {
    let mut out: Vec<ListedPet> = Vec::new();
    let mut seen = Vec::new();
    for (index, root) in roots.iter().enumerate() {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let key = entry.file_name().to_string_lossy().into_owned();
            if !kind.is_dir() || !valid_pet_key(&key) || seen.contains(&key) {
                continue;
            }
            let Ok(pet) = load_pet_folder(&entry.path(), true) else {
                continue;
            };
            seen.push(key.clone());
            out.push(ListedPet {
                key,
                name: pet.name,
                rows: pet.rows,
                source: if index == 0 {
                    PetSource::Petdex
                } else {
                    PetSource::Codex
                },
            });
            if out.len() >= MAX_LISTED {
                sort_pets(&mut out);
                return out;
            }
        }
    }
    sort_pets(&mut out);
    out
}

fn sort_pets(pets: &mut [ListedPet]) {
    pets.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// Finds a pet by folder name in the install folders, or loads an absolute folder path.
pub fn resolve_pet(spec: &str, roots: &[PathBuf]) -> Result<LoadedPet, PetError> {
    if spec.is_empty() {
        return Err(fail("no pet chosen"));
    }
    let path = Path::new(spec);
    if path.is_absolute() {
        return load_pet_folder(path, false);
    }
    if !valid_pet_key(spec) {
        return Err(fail(
            "pet id may only contain letters, digits, dot, dash and underscore",
        ));
    }
    for root in roots {
        let dir = root.join(spec);
        if dir.join("pet.json").exists() {
            return load_pet_folder(&dir, false);
        }
    }
    let roots: Vec<String> = roots.iter().map(|r| r.display().to_string()).collect();
    Err(fail(format!("no pet \"{spec}\" in {}", roots.join(" or "))))
}

/// True when `pet` names a folder directly inside `root`, and not `root` itself. Both are real
/// paths; Windows compares without case.
pub fn is_direct_child(root: &Path, pet: &Path) -> bool {
    let root = trim_separators(root);
    let pet = trim_separators(pet);
    if root.as_os_str().is_empty() || pet.as_os_str().is_empty() || pet == root {
        return false;
    }
    let Some(parent) = pet.parent() else {
        return false;
    };
    let equal = if cfg!(windows) {
        parent.to_string_lossy().to_lowercase() == root.to_string_lossy().to_lowercase()
    } else {
        parent == root
    };
    equal && pet.file_name().is_some()
}

fn trim_separators(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let trimmed = text.trim_end_matches(['/', '\\']);
    PathBuf::from(trimmed)
}

/// One removed pet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovedPet {
    pub key: String,
    pub name: String,
}

/// Which root a source means: `Petdex` is the first root, `Codex` the second. The second root
/// carries Codex's own pets (#165), which Codex itself also reads.
pub fn root_for_source(roots: &[PathBuf], source: PetSource) -> Option<&PathBuf> {
    match source {
        PetSource::Petdex => roots.first(),
        PetSource::Codex => roots.get(1),
    }
}

/// Removes one installed pet (#164, #165). The caller names the folder (the pet key) and where it
/// was listed from (its source); the folder is found again in that source's root, and only ever
/// deleted when its real path sits directly inside the real root, so a symlink or junction that
/// points elsewhere is refused rather than followed. The root itself is never deleted.
///
/// The source is what sends the delete to the folder the pet was listed from, not to whichever
/// root happens to be first. `list_pets` hides a later root's pet behind an earlier one with the
/// same folder name, so the picker shows one pet per key; without the source, removing a Codex-only
/// pet would look in Petdex's folder and fail. The source is an enum, so a caller cannot name a
/// folder this app does not know.
pub fn remove_pet(key: &str, roots: &[PathBuf], source: PetSource) -> Result<RemovedPet, PetError> {
    if !valid_pet_key(key) || key == "." || key == ".." {
        return Err(fail("that is not a pet folder name"));
    }
    let Some(root) = root_for_source(roots, source) else {
        return Err(fail(format!("there is no {} pets folder", source.as_str())));
    };
    let dir = root.join(key);
    let metadata = std::fs::symlink_metadata(&dir)
        .map_err(|error| fail(format!("could not find that pet ({error})")))?;
    if metadata.file_type().is_symlink() {
        return Err(fail("that pet is a link, not a folder"));
    }
    if !metadata.is_dir() {
        return Err(fail("that is not a pet folder"));
    }
    let root_real = std::fs::canonicalize(root)
        .map_err(|error| fail(format!("could not find that pet ({error})")))?;
    let dir_real = std::fs::canonicalize(&dir)
        .map_err(|error| fail(format!("could not find that pet ({error})")))?;
    if !is_direct_child(&root_real, &dir_real) {
        return Err(fail("that pet is not directly inside the pets folder"));
    }
    let name = load_pet_folder(&dir_real, true)
        .map(|pet| pet.name)
        .unwrap_or_else(|_| key.to_owned());
    std::fs::remove_dir_all(&dir_real)
        .map_err(|error| fail(format!("could not remove the folder ({error})")))?;
    Ok(RemovedPet {
        key: key.to_owned(),
        name,
    })
}

/// The settings plan after a pet folder is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovalPlan {
    pub switch_to_pip: bool,
    pub pet_fps: std::collections::BTreeMap<String, u32>,
    pub cleared: bool,
}

/// What happens to settings after `key` is removed. Its saved frame rate is dropped unless another
/// installed pet still uses the same key (frame rates are keyed by display name).
pub fn plan_removal(
    current: Option<&str>,
    key: Option<&str>,
    fps_key: Option<&str>,
    other_fps_keys: &[String],
    pet_fps: &std::collections::BTreeMap<String, u32>,
) -> RemovalPlan {
    let switch_to_pip = key.is_some() && current == key;
    let mut next = pet_fps.clone();
    let shared = fps_key.is_some_and(|fps_key| other_fps_keys.iter().any(|k| k == fps_key));
    let mut cleared = false;
    if let Some(fps_key) = fps_key
        && !shared
        && next.remove(fps_key).is_some()
    {
        cleared = true;
    }
    RemovalPlan {
        switch_to_pip,
        pet_fps: next,
        cleared,
    }
}

/// A chosen pet is loaded once and shown; Pip is loaded only when the chosen one could not be.
pub fn pick_pet<T>(
    key: Option<&str>,
    load: impl FnOnce(&str) -> Option<T>,
    pip: impl FnOnce() -> T,
) -> (T, Option<String>) {
    let Some(key) = key.filter(|key| !key.is_empty()) else {
        return (pip(), None);
    };
    match load(key) {
        Some(info) => (info, Some(key.to_owned())),
        None => (pip(), None),
    }
}

/// The Settings pet list's search filter: every whitespace-separated word of the query must
/// appear in the name, case-insensitively.
pub fn filter_pets<T: Clone>(
    pets: &[T],
    query: Option<&str>,
    name_of: impl Fn(&T) -> &str,
) -> Vec<T> {
    let query = query.unwrap_or("").to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return pets.to_vec();
    }
    pets.iter()
        .filter(|pet| {
            let hay = name_of(pet).to_lowercase();
            words.iter().all(|word| hay.contains(word))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn pet_key_rejects_dot_segments() {
        assert!(!valid_pet_key("."));
        assert!(!valid_pet_key(".."));
        assert!(valid_pet_key("a.b"));
        assert!(valid_pet_key("...x"));
    }

    use super::*;
    use serde_json::json;

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("t3pet-pets-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_png(w: u32, h: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; 33];
        bytes[0..8].copy_from_slice(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
        bytes[8..12].copy_from_slice(&13u32.to_be_bytes());
        bytes[12..16].copy_from_slice(b"IHDR");
        bytes[16..20].copy_from_slice(&w.to_be_bytes());
        bytes[20..24].copy_from_slice(&h.to_be_bytes());
        bytes
    }

    fn fake_webp_l(w: u32, h: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; 40];
        bytes[0..4].copy_from_slice(b"RIFF");
        bytes[8..12].copy_from_slice(b"WEBP");
        bytes[12..16].copy_from_slice(b"VP8L");
        bytes[20] = 0x2f;
        let v = ((w - 1) & 0x3fff) | (((h - 1) & 0x3fff) << 14);
        bytes[21..25].copy_from_slice(&v.to_le_bytes());
        bytes
    }

    fn make_pet(dir: &Path, manifest: &Value, sheet: Option<&[u8]>, sheet_name: &str) {
        std::fs::write(dir.join("pet.json"), manifest.to_string()).unwrap();
        if let Some(sheet) = sheet {
            std::fs::write(dir.join(sheet_name), sheet).unwrap();
        }
    }

    fn remove(dir: PathBuf) {
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reads_png_and_webp_sizes() {
        assert_eq!(read_image_size(&fake_png(1536, 1872)), Some((1536, 1872)));
        assert_eq!(
            read_image_size(&fake_webp_l(1536, 2288)),
            Some((1536, 2288))
        );
        assert_eq!(
            read_image_size(b"not an image at all, just text padding"),
            None
        );
        assert_eq!(read_image_size(&[0u8; 4]), None);
    }

    #[test]
    fn only_the_three_sheet_shapes_are_supported() {
        assert_eq!(rows_for_size(1536, 1872), 9);
        assert_eq!(rows_for_size(1536, 2288), 11);
        assert_eq!(rows_for_size(1536, 2000), 0);
        assert_eq!(rows_for_size(1024, 1872), 0);
    }

    #[test]
    fn loads_a_valid_pet_folder() {
        let dir = temp_dir("valid");
        make_pet(
            &dir,
            &json!({ "id": "boba", "displayName": "Boba", "spritesheetPath": "spritesheet.webp" }),
            Some(&fake_webp_l(1536, 2288)),
            "spritesheet.webp",
        );
        let pet = load_pet_folder(&dir, false).unwrap();
        assert_eq!(pet.id, "boba");
        assert_eq!(pet.name, "Boba");
        assert_eq!(pet.rows, 11);
        assert_eq!(pet.mime, Mime::Webp);
        assert!(pet.bytes.is_some());
        assert!(pet.warnings.is_empty());
        remove(dir);
    }

    #[test]
    fn name_falls_back_to_id_and_id_to_the_folder_name() {
        let dir = temp_dir("fallback");
        make_pet(
            &dir,
            &json!({ "spritesheetPath": "sheet.png" }),
            Some(&fake_png(1536, 1872)),
            "sheet.png",
        );
        let pet = load_pet_folder(&dir, false).unwrap();
        assert_eq!(pet.id, dir.file_name().unwrap().to_string_lossy());
        assert_eq!(pet.name, pet.id);
        assert_eq!(pet.mime, Mime::Png);
        remove(dir);
    }

    #[test]
    #[allow(clippy::type_complexity)]
    fn rejects_bad_pets_with_a_reason_instead_of_panicking() {
        let cases: Vec<(Option<Value>, Option<Vec<u8>>, &str)> = vec![
            (None, None, "pet.json"),
            (Some(json!({ "displayName": "x" })), None, "spritesheetPath"),
            (
                Some(json!({ "spritesheetPath": "../outside.webp" })),
                None,
                "outside",
            ),
            (
                Some(json!({ "spritesheetPath": "sheet.gif" })),
                Some(fake_png(1536, 1872)),
                ".webp or .png",
            ),
            (
                Some(json!({ "spritesheetPath": "spritesheet.webp" })),
                None,
                "cannot read spritesheet",
            ),
            (
                Some(json!({ "spritesheetPath": "spritesheet.webp" })),
                Some(b"this is not an image, only text for a test".to_vec()),
                "not a readable",
            ),
            (
                Some(json!({ "spritesheetPath": "spritesheet.webp" })),
                Some(fake_webp_l(512, 512)),
                "expected 1536 wide",
            ),
        ];
        for (index, (manifest, sheet, pattern)) in cases.iter().enumerate() {
            let dir = temp_dir(&format!("bad-{index}"));
            if let Some(manifest) = manifest {
                make_pet(&dir, manifest, sheet.as_deref(), "spritesheet.webp");
            }
            let error = load_pet_folder(&dir, false).unwrap_err();
            assert!(error.0.contains(pattern), "{}: {}", error.0, pattern);
            remove(dir);
        }
        let dir = temp_dir("broken-json");
        std::fs::write(dir.join("pet.json"), "{not json").unwrap();
        assert!(
            load_pet_folder(&dir, false)
                .unwrap_err()
                .0
                .contains("pet.json")
        );
        remove(dir);
    }

    #[test]
    fn the_built_in_pip_loads_with_no_warnings() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/pets/pip");
        let pet = load_pet_folder(&dir, false).unwrap();
        assert_eq!(pet.id, "pip");
        assert_eq!(pet.name, "Pip");
        assert_eq!(pet.rows, 9);
        assert_eq!(pet.mime, Mime::Png);
        assert!(pet.warnings.is_empty(), "{:?}", pet.warnings);
        assert_eq!(pet.fps.len(), 9);
        assert!(pet.bytes.as_ref().is_some_and(|b| b.len() > 1000));
        assert!(pet.gaze.is_some(), "Pip ships a gaze sheet");
    }

    #[test]
    fn a_broken_or_wrongly_sized_gaze_image_is_ignored_with_a_warning() {
        let cases: [(&str, Option<Vec<u8>>, &str); 4] = [
            ("missing.png", None, "cannot read gaze image"),
            ("gaze.png", Some(b"not an image".to_vec()), "not a readable"),
            ("gaze.png", Some(fake_png(1536, 1872)), "expected 576x624"),
            ("../gaze.png", None, "outside"),
        ];
        for (index, (gaze_path, gaze, pattern)) in cases.into_iter().enumerate() {
            let dir = temp_dir(&format!("gaze-{index}"));
            let manifest = json!({
                "spritesheetPath": "spritesheet.png",
                "gazePath": gaze_path,
            });
            make_pet(
                &dir,
                &manifest,
                Some(&fake_png(1536, 1872)),
                "spritesheet.png",
            );
            if let Some(gaze) = gaze {
                std::fs::write(dir.join("gaze.png"), gaze).unwrap();
            }
            let pet = load_pet_folder(&dir, false).unwrap();
            assert!(pet.gaze.is_none(), "{gaze_path}");
            assert!(
                pet.warnings.iter().any(|warning| warning.contains(pattern)),
                "{:?}",
                pet.warnings
            );
            remove(dir);
        }
    }

    #[test]
    fn scan_sheet_counts_frames_and_boxes_the_idle_row() {
        let rows = V1_ROWS as usize;
        let width = FRAME_W as usize * COLS;
        let height = FRAME_H as usize * rows;
        let mut rgba = vec![0u8; width * height * 4];
        let mut paint = |row: usize, col: usize, x: u32, y: u32| {
            rgba[(((row * FRAME_H as usize + y as usize) * width)
                + col * FRAME_W as usize
                + x as usize)
                * 4
                + 3] = 255;
        };
        for c in 0..6 {
            paint(0, c, 90 + c as u32, 40 + c as u32);
        }
        paint(0, 7, 100, 170);
        for c in 0..4 {
            paint(3, c, 10, 10);
        }
        let scan = scan_sheet(&rgba, width, height, rows, 8);
        assert_eq!(scan.frames_per_row, [8, 0, 0, 4, 0, 0, 0, 0, 0]);
        assert_eq!(
            scan.idle_box,
            FrameBox {
                left: 90,
                right: 100,
                top: 40,
                bottom: 170
            }
        );
    }

    #[test]
    fn an_empty_idle_row_gets_a_whole_frame_box() {
        let width = FRAME_W as usize * COLS;
        let height = FRAME_H as usize * V1_ROWS as usize;
        let scan = scan_sheet(&vec![0u8; width * height * 4], width, height, 9, 8);
        assert_eq!(
            scan.idle_box,
            FrameBox {
                left: 0,
                right: FRAME_W - 1,
                top: 0,
                bottom: FRAME_H - 1
            }
        );
    }

    #[test]
    fn every_animation_maps_to_a_real_row() {
        for anim in PetAnim::ALL {
            assert!(anim.row_for(None) < ROW_NAMES.len(), "{}", anim.name());
        }
        assert_eq!(PetAnim::Working.row_for(None), 7);
        assert_eq!(PetAnim::Waiting.row_for(None), 6);
        assert_eq!(PetAnim::Error.row_for(None), 5);
        assert_eq!(PetAnim::Done.row_for(None), 3);
        assert_eq!(PetAnim::Walk.row_for(Some(1)), 1);
        assert_eq!(PetAnim::Walk.row_for(Some(-1)), 2);
        assert_eq!(PetAnim::Run.row_for(Some(-1)), 2);
        assert_eq!(PetAnim::Run.row_for(None), 1);
        assert_eq!(PetAnim::Picked.row_for(None), 4);
        assert_eq!(PetAnim::Fall.row_for(None), 4);
        assert_eq!(PetAnim::Hurt.row_for(None), 5);
        assert_eq!(PetAnim::Dizzy.row_for(None), 5);
        assert_eq!(PetAnim::Ouch.row_for(None), 5);
        assert_eq!(row_for("nonsense", None), 0);
    }

    #[test]
    fn animation_kinds_cover_every_name() {
        let idle: Vec<&str> = PetAnim::ALL
            .iter()
            .filter(|a| a.kind() == AnimKind::Idle)
            .map(|a| a.name())
            .collect();
        assert_eq!(idle, ["idle", "sleep", "working", "waiting", "error"]);
        let moving: Vec<&str> = PetAnim::ALL
            .iter()
            .filter(|a| a.kind() == AnimKind::Move)
            .map(|a| a.name())
            .collect();
        assert_eq!(moving, ["walk", "run", "picked", "fall"]);
        for anim in PetAnim::ALL {
            assert_eq!(anim.is_idle_anim(), anim.kind() == AnimKind::Idle);
        }
    }

    #[test]
    fn row_fps_reads_numbers_objects_and_defaults() {
        let names: Vec<&str> = ROW_NAMES.to_vec();
        assert_eq!(row_fps(None, &names, 9).fps, vec![DEFAULT_FPS; 9]);
        assert_eq!(row_fps(Some(&json!(12)), &names, 11).fps, vec![12.0; 11]);
        let r = row_fps(Some(&json!({ "running": 12, "idle": 4 })), &names, 9);
        assert_eq!(r.fps[7], 12.0);
        assert_eq!(r.fps[0], 4.0);
        assert_eq!(r.fps[5], DEFAULT_FPS);
        assert!(r.warnings.is_empty());
        for bad in [
            json!(0),
            json!(61),
            json!(-3),
            json!("fast"),
            json!([8]),
            json!(true),
        ] {
            let r = row_fps(Some(&bad), &names, 9);
            assert_eq!(r.fps, vec![DEFAULT_FPS; 9], "{bad}");
            assert_eq!(r.warnings.len(), 1, "{bad}");
        }
        let r = row_fps(
            Some(&json!({ "running": "x", "nonsense": 5, "failed": 100, "waving": 10 })),
            &names,
            9,
        );
        assert_eq!(r.fps[3], 10.0);
        assert_eq!(r.fps[7], DEFAULT_FPS);
        assert_eq!(r.warnings.len(), 3);
    }

    #[test]
    fn one_shot_lengths_come_from_each_pets_own_row() {
        assert_eq!(one_shot_seconds(4, 8.0), 0.5);
        assert_eq!(one_shot_seconds(8, 8.0), 1.0);
        assert_eq!(one_shot_seconds(6, 12.0), 0.5);
        assert_eq!(one_shot_seconds(0, 8.0), 0.125);
    }

    #[test]
    fn override_fps_only_accepts_a_whole_number_in_range() {
        let base = vec![10.0, 12.0, 8.0];
        assert_eq!(override_fps(Some(&base), 3, Some(1)), vec![1.0; 3]);
        assert_eq!(override_fps(Some(&base), 3, Some(30)), vec![30.0; 3]);
        for bad in [Some(0), Some(31), Some(-5), Some(100), None] {
            assert_eq!(override_fps(Some(&base), 3, bad), base);
        }
        assert_eq!(override_fps(None, 9, Some(0)), vec![DEFAULT_FPS; 9]);
    }

    #[test]
    fn idle_cycle_plays_then_rests_then_repeats() {
        let at = |t: f64| idle_cycle(t, 4, 4.0, 2000.0);
        assert_eq!([0.0, 0.26, 0.51, 0.76].map(|t| at(t).col), [0, 1, 2, 3]);
        assert!([0.0, 0.26, 0.51, 0.76].iter().all(|t| !at(*t).resting));
        for t in [1.0, 1.5, 2.9] {
            assert_eq!((at(t).col, at(t).resting), (0, true), "{t}");
        }
        assert_eq!((at(3.0).col, at(3.0).resting), (0, false));
        assert_eq!(at(3.26).col, 1);
        assert!(at(4.01).resting);
        assert_eq!(at(6.51).col, 2);
        let start = idle_cycle(0.0, 4, 4.0, 2000.0);
        assert_eq!((start.col, start.resting), (0, false));
        assert!(start.wait_ms > 0.0);
        for delay in [0.0, -100.0, f64::NAN] {
            for k in 0..80 {
                let t = (k as f64 + 0.5) / 16.0;
                let cycle = idle_cycle(t, 6, 8.0, delay);
                assert!(!cycle.resting);
                assert_eq!(cycle.col, (t * 8.0) as usize % 6);
            }
        }
        let rest = idle_cycle(1.5, 4, 4.0, 2000.0);
        assert!((rest.wait_ms - 1500.0).abs() < 1e-6);
        let play = idle_cycle(0.1, 4, 4.0, 2000.0);
        assert!((play.wait_ms - 150.0).abs() < 1e-6);
        assert_eq!(idle_cycle(5.0, 0, 8.0, 2500.0).col, 0);
        assert_eq!(idle_cycle(-3.0, 4, 8.0, 2500.0).col, 0);
        assert_eq!(idle_cycle(f64::NAN, 4, 8.0, 2500.0).col, 0);
        assert_eq!(idle_cycle(0.3, 4, f32::NAN, 2500.0).col, 2);
    }

    #[test]
    fn gaze_frames_pick_the_nearest_direction() {
        assert_eq!((FRAME_W, FRAME_H, GAZE_COLS, GAZE_ROWS), (192, 208, 3, 3));
        assert_eq!((GAZE_W, GAZE_H), (576, 624));
        assert!(is_gaze_sheet(576, 624));
        assert!(!is_gaze_sheet(1536, 1872));
        assert_eq!(GAZE_NAMES[GAZE_CENTRE], "centre");
        let name = |degrees: f64| GAZE_NAMES[frame_for_angle(degrees.to_radians())];
        assert_eq!(name(0.0), "right");
        assert_eq!(name(90.0), "down");
        assert_eq!(name(180.0), "left");
        assert_eq!(name(-90.0), "up");
        assert_eq!(name(45.0), "down-right");
        assert_eq!(name(135.0), "down-left");
        assert_eq!(name(-45.0), "up-right");
        assert_eq!(name(-135.0), "up-left");
        assert_eq!(name(20.0), "right");
        assert_eq!(name(70.0), "down");
        assert_eq!(name(-100.0), "up");
        for degrees in (-180..=180).step_by(7) {
            assert_ne!(frame_for_angle((degrees as f64).to_radians()), GAZE_CENTRE);
        }
        assert!(
            (angle_gap(179f64.to_radians(), -179f64.to_radians()) - 2f64.to_radians()).abs() < 1e-9
        );
        let cursor =
            |cx: f64, cy: f64, near: f64| GAZE_NAMES[frame_for_cursor(100.0, 100.0, cx, cy, near)];
        assert_eq!(cursor(200.0, 100.0, 0.0), "right");
        assert_eq!(cursor(100.0, 100.0, 0.0), "centre");
        assert_eq!(cursor(110.0, 110.0, 20.0), "centre");
        assert_eq!(cursor(110.0, 110.0, 5.0), "down-right");
    }

    #[test]
    fn ring_look_directions_run_clockwise_from_up() {
        assert_eq!(RING_STEPS, 16);
        assert_eq!([0, 4, 8, 12].map(ring_degrees), [-90.0, 0.0, 90.0, 180.0]);
        assert_eq!(ring_degrees(15), -112.5);
        assert_eq!(ring_cell(0), (9, 0));
        assert_eq!(ring_cell(7), (9, 7));
        assert_eq!(ring_cell(8), (10, 0));
        assert_eq!(ring_cell(15), (10, 7));
        let at = |degrees: f64| ring_frame_for_angle(degrees.to_radians());
        assert_eq!(at(-90.0), 0);
        assert_eq!(at(0.0), 4);
        assert_eq!(at(90.0), 8);
        assert_eq!(at(180.0), 12);
        assert_eq!(at(-180.0), 12);
        assert_eq!(at(-45.0), 2);
        assert_eq!(at(45.0), 6);
        assert_eq!(at(135.0), 10);
        assert_eq!(at(-135.0), 14);
        for i in 0..16 {
            assert_eq!(at(ring_degrees(i)), i);
        }
        assert_eq!(at(-79.0), 0);
        assert_eq!(at(-101.0), 0);
        assert_eq!(at(-78.0), 1);
        assert_eq!(at(-102.0), 15);
        for d in (-720..=720).step_by(37) {
            assert!(at(d as f64) < 16);
        }
        let cursor =
            |cx: f64, cy: f64, near: f64| ring_frame_for_cursor(100.0, 100.0, cx, cy, near);
        assert_eq!(cursor(100.0, 0.0, 0.0), 0);
        assert_eq!(cursor(200.0, 100.0, 0.0), 4);
        assert_eq!(cursor(100.0, 100.0, 0.0), RING_CENTRE);
        assert_eq!(cursor(110.0, 110.0, 20.0), RING_CENTRE);
        assert_eq!(cursor(110.0, 110.0, 5.0), 6);
        assert_eq!(RING_CENTRE, 16);
    }

    #[test]
    fn has_look_rows_accepts_differing_v2_rows_and_refuses_duplicates() {
        let rows = V2_ROWS as usize;
        let width = FRAME_W as usize * COLS;
        let height = FRAME_H as usize * rows;
        let mut rgba = vec![0u8; width * height * 4];
        let paint = |rgba: &mut Vec<u8>, row: usize, col: usize, v: u8| {
            let i = (((row * FRAME_H as usize + 60) * width) + col * FRAME_W as usize + 50) * 4;
            rgba[i] = v;
            rgba[i + 3] = 255;
        };
        for row in [9, 10] {
            for col in 0..COLS {
                paint(&mut rgba, row, col, (row * 10 + col) as u8);
            }
        }
        let scan = scan_sheet(&rgba, width, height, rows, 8);
        assert_eq!(scan.frames_per_row[9], 8);
        assert_eq!(scan.frames_per_row[10], 8);
        assert!(has_look_rows(&rgba, width, rows, &scan.frames_per_row));

        let mut duplicate = vec![0u8; width * height * 4];
        for col in 0..COLS {
            paint(&mut duplicate, 9, col, col as u8 + 1);
            paint(&mut duplicate, 10, col, col as u8 + 1);
        }
        let scan = scan_sheet(&duplicate, width, height, rows, 8);
        assert!(!has_look_rows(
            &duplicate,
            width,
            rows,
            &scan.frames_per_row
        ));
    }

    #[test]
    fn lists_valid_pets_by_display_name_and_skips_broken_folders() {
        let root = temp_dir("list");
        for (folder, name, sheet) in [
            ("zed", "Zed", fake_png(1536, 1872)),
            ("amy", "Amy", fake_png(1536, 2288)),
            ("wrong-size", "Wrong", fake_png(100, 100)),
        ] {
            let dir = root.join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            make_pet(
                &dir,
                &json!({ "displayName": name, "spritesheetPath": "s.png" }),
                Some(&sheet),
                "s.png",
            );
        }
        std::fs::create_dir_all(root.join("empty")).unwrap();
        std::fs::write(root.join("file.txt"), "x").unwrap();
        let list = list_pets(std::slice::from_ref(&root));
        assert_eq!(
            list.iter()
                .map(|p| (p.key.as_str(), p.name.as_str(), p.rows))
                .collect::<Vec<_>>(),
            [("amy", "Amy", 11), ("zed", "Zed", 9)]
        );
        remove(root);
    }

    #[test]
    fn an_earlier_root_hides_the_same_key() {
        let a = temp_dir("root-a");
        let b = temp_dir("root-b");
        for (root, folder, name) in [
            (&a, "boba", "First"),
            (&b, "boba", "Second"),
            (&b, "keqing", "Keqing"),
        ] {
            let dir = root.join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            make_pet(
                &dir,
                &json!({ "displayName": name, "spritesheetPath": "s.png" }),
                Some(&fake_png(1536, 1872)),
                "s.png",
            );
        }
        let roots = vec![a.clone(), a.join("nope"), b.clone()];
        let list = list_pets(&roots);
        assert_eq!(
            list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["First", "Keqing"]
        );
        remove(a);
        remove(b);
    }

    #[test]
    fn resolve_pet_finds_by_id_and_refuses_odd_ids() {
        let root = temp_dir("resolve");
        let dir = root.join("boba");
        std::fs::create_dir_all(&dir).unwrap();
        make_pet(
            &dir,
            &json!({ "spritesheetPath": "spritesheet.webp" }),
            Some(&fake_webp_l(1536, 1872)),
            "spritesheet.webp",
        );
        assert!(resolve_pet("boba", &[root.join("nope"), root.clone()]).is_ok());
        assert!(
            resolve_pet("missing", std::slice::from_ref(&root))
                .unwrap_err()
                .0
                .contains("no pet")
        );
        assert!(
            resolve_pet("..\\boba", std::slice::from_ref(&root))
                .unwrap_err()
                .0
                .contains("letters, digits")
        );
        assert!(
            resolve_pet("", std::slice::from_ref(&root))
                .unwrap_err()
                .0
                .contains("no pet chosen")
        );
        assert!(resolve_pet(dir.to_str().unwrap(), &[]).is_ok());
        remove(root);
    }

    #[test]
    fn direct_child_check_refuses_escape_and_the_root_itself() {
        let root = Path::new("C:/tmp/pets");
        assert!(is_direct_child(root, &root.join("boba")));
        assert!(!is_direct_child(root, root));
        assert!(!is_direct_child(root, &root.join("boba").join("inner")));
        assert!(!is_direct_child(root, &root.join("..").join("elsewhere")));
        assert!(!is_direct_child(Path::new(""), &root.join("boba")));
        assert!(is_direct_child(
            Path::new("C:/tmp/pets/"),
            &root.join("boba")
        ));
    }

    #[test]
    fn remove_pet_deletes_one_folder_and_leaves_neighbours_alone() {
        let root = temp_dir("remove");
        let codex = temp_dir("remove-codex");
        for (base, folder, name) in [
            (&root, "boba", "Boba"),
            (&root, "amy", "Amy"),
            (&codex, "keqing", "Keqing"),
        ] {
            let dir = base.join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            make_pet(
                &dir,
                &json!({ "displayName": name, "spritesheetPath": "s.png" }),
                Some(&fake_png(1536, 1872)),
                "s.png",
            );
        }
        let roots = [root.clone(), codex.clone()];
        let removed = remove_pet("boba", &roots, PetSource::Petdex).unwrap();
        assert_eq!(removed.key, "boba");
        assert_eq!(removed.name, "Boba");
        assert!(!root.join("boba").exists());
        assert!(root.join("amy").exists());
        assert!(codex.join("keqing").exists());
        // A Codex pet is removed from Codex's folder, not the Petdex one.
        let removed = remove_pet("keqing", &roots, PetSource::Codex).unwrap();
        assert_eq!(removed.name, "Keqing");
        assert!(!codex.join("keqing").exists());
        assert!(root.join("amy").exists(), "the Petdex folder is untouched");
        for bad in ["", ".", "..", "a/b", "..\\boba"] {
            assert!(remove_pet(bad, &roots, PetSource::Petdex).is_err(), "{bad}");
        }
        assert!(remove_pet("missing", &roots, PetSource::Petdex).is_err());
        // Codex's root, not Petdex's, is where a Codex pet is looked for.
        assert!(
            remove_pet("amy", &roots, PetSource::Codex)
                .unwrap_err()
                .0
                .contains("could not find")
        );
        assert!(
            remove_pet("keqing", &roots, PetSource::Petdex)
                .unwrap_err()
                .0
                .contains("could not find")
        );
        remove(root);
        remove(codex);
    }

    #[test]
    fn remove_pet_never_deletes_the_other_root_when_a_folder_name_is_shared() {
        // `list_pets` hides a later root's pet behind an earlier one with the same folder name, so
        // the picker shows one "pip". Removing it must take the folder it was listed from and leave
        // the hidden copy standing, not delete from whichever root is first.
        let petdex = temp_dir("collide-petdex");
        let codex = temp_dir("collide-codex");
        for (base, name) in [(&petdex, "Petdex Pip"), (&codex, "Codex Pip")] {
            let dir = base.join("pip");
            std::fs::create_dir_all(&dir).unwrap();
            make_pet(
                &dir,
                &json!({ "displayName": name, "spritesheetPath": "s.png" }),
                Some(&fake_png(1536, 1872)),
                "s.png",
            );
        }
        let roots = [petdex.clone(), codex.clone()];
        // The Petdex copy hides the Codex one: one tile, sourced from Petdex.
        let listed = list_pets(&roots);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].key, "pip");
        assert_eq!(listed[0].source, PetSource::Petdex);
        let removed = remove_pet("pip", &roots, PetSource::Petdex).unwrap();
        assert_eq!(removed.name, "Petdex Pip");
        assert!(!petdex.join("pip").exists(), "the listed copy goes");
        assert!(codex.join("pip").exists(), "the hidden Codex copy stays");
        remove(petdex);
        remove(codex);
    }

    #[test]
    fn remove_pet_takes_a_codex_only_pet_from_the_codex_folder() {
        // A Codex pet with no Petdex twin: the source is what finds it, since Petdex's folder has
        // no such pet.
        let petdex = temp_dir("codex-only-petdex");
        let codex = temp_dir("codex-only-codex");
        let dir = codex.join("keqing");
        std::fs::create_dir_all(&dir).unwrap();
        make_pet(
            &dir,
            &json!({ "displayName": "Keqing", "spritesheetPath": "s.png" }),
            Some(&fake_png(1536, 1872)),
            "s.png",
        );
        let removed =
            remove_pet("keqing", &[petdex.clone(), codex.clone()], PetSource::Codex).unwrap();
        assert_eq!(removed.name, "Keqing");
        assert!(!codex.join("keqing").exists());
        remove(petdex);
        remove(codex);
    }

    #[test]
    fn remove_pet_refuses_a_source_that_has_no_root() {
        let only = temp_dir("single-root");
        let dir = only.join("boba");
        std::fs::create_dir_all(&dir).unwrap();
        make_pet(
            &dir,
            &json!({ "displayName": "Boba", "spritesheetPath": "s.png" }),
            Some(&fake_png(1536, 1872)),
            "s.png",
        );
        // One root only: there is no Codex folder to delete from.
        let roots = [only.clone()];
        let error = remove_pet("boba", &roots, PetSource::Codex).unwrap_err();
        assert!(error.0.contains("no codex pets folder"), "{}", error.0);
        assert!(only.join("boba").exists());
        remove(only);
    }

    #[test]
    fn plan_removal_switches_to_pip_only_for_the_chosen_pet() {
        let mut base = std::collections::BTreeMap::new();
        base.insert("Boba".to_owned(), 20);
        base.insert("Amy".to_owned(), 9);
        let plan = plan_removal(
            Some("boba"),
            Some("boba"),
            Some("Boba"),
            &["Amy".to_owned()],
            &base,
        );
        assert!(plan.switch_to_pip);
        assert!(plan.cleared);
        assert_eq!(plan.pet_fps.len(), 1);
        assert!(!base.is_empty(), "the saved map is not changed in place");
        let plan = plan_removal(None, Some("zed"), Some("Zed"), &[], &base);
        assert!(!plan.switch_to_pip);
        assert!(!plan.cleared);
        let shared = plan_removal(
            Some("a"),
            Some("a"),
            Some("Twin"),
            &["Twin".to_owned()],
            &base,
        );
        assert!(!shared.cleared);
        let empty = plan_removal(None, None, None, &[], &std::collections::BTreeMap::new());
        assert!(!empty.switch_to_pip);
        assert!(empty.pet_fps.is_empty());
    }

    #[test]
    fn picking_a_pet_loads_it_alone_or_falls_back_to_pip() {
        let mut calls = Vec::new();
        let (pet, key) = pick_pet(
            Some("keqing"),
            |key| {
                calls.push(format!("load:{key}"));
                (key == "keqing").then_some(key.to_owned())
            },
            || "pip".to_owned(),
        );
        assert_eq!((pet.as_str(), key.as_deref()), ("keqing", Some("keqing")));
        assert_eq!(calls, ["load:keqing"]);
        let calls = std::cell::RefCell::new(Vec::new());
        let (pet, key) = pick_pet(
            Some("gone"),
            |key| {
                calls.borrow_mut().push(format!("load:{key}"));
                None
            },
            || {
                calls.borrow_mut().push("pip".to_owned());
                "pip".to_owned()
            },
        );
        assert_eq!((pet.as_str(), key), ("pip", None));
        assert_eq!(calls.into_inner(), ["load:gone", "pip"]);
        let (pet, key) = pick_pet::<String>(None, |_| None, || "pip".to_owned());
        assert_eq!((pet.as_str(), key), ("pip", None));
    }

    #[test]
    fn filtering_matches_every_word_case_insensitively() {
        let pets = [
            ListedPet {
                key: "pip".into(),
                name: "Pip (built-in)".into(),
                rows: 9,
                source: PetSource::Petdex,
            },
            ListedPet {
                key: "boba".into(),
                name: "Boba".into(),
                rows: 9,
                source: PetSource::Petdex,
            },
            ListedPet {
                key: "sprout".into(),
                name: "Sprout".into(),
                rows: 9,
                source: PetSource::Petdex,
            },
        ];
        let names = |query: Option<&str>| {
            filter_pets(&pets, query, |p| p.name.as_str())
                .into_iter()
                .map(|p| p.key)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(None), ["pip", "boba", "sprout"]);
        assert_eq!(names(Some("   ")), ["pip", "boba", "sprout"]);
        assert_eq!(names(Some("BO")), ["boba"]);
        assert_eq!(names(Some("pip built")), ["pip"]);
        assert_eq!(names(Some("pip nope")), Vec::<String>::new());
        assert!(filter_pets::<ListedPet>(&[], Some("x"), |p| p.name.as_str()).is_empty());
    }
}
