// A loaded Petdex spritesheet: decodes the image once, counts the frames each row really has,
// and draws single frames. The main process has already validated the file and its size.
// A pet may also have an optional gaze image (src/shared/gaze.js): nine still frames drawn when
// the pet looks at the cursor. A v2 sheet without one uses its rows 9 and 10 (16 directions).
(function () {
  'use strict';
  const G = window.T3SheetGrid, T = window.T3SheetTiming, Z = window.T3Gaze;

  class Sheet {
    constructor(image, rows, name, fps, gazeImage) {
      this.image = image;
      this.rows = rows;
      this.name = name;
      this.fpsPerRow = Array.isArray(fps) ? fps : [];
      this.gazeImage = gazeImage || null;
      const c = document.createElement('canvas');
      c.width = image.naturalWidth; c.height = image.naturalHeight;
      const ctx = c.getContext('2d', { willReadFrequently: true });
      ctx.drawImage(image, 0, 0);
      const rgba = ctx.getImageData(0, 0, c.width, c.height).data;
      const scan = G.scanSheet(rgba, c.width, c.height, rows);
      this.framesPerRow = scan.framesPerRow;
      this.box = scan.idleBox; // painted area of the idle row, in frame px
      // A v2 sheet's rows 9 and 10 are 16 look directions. They are the gaze unless the pet has a
      // gaze image, which wins.
      this.lookRows = !this.gazeImage && G.hasLookRows(rgba, c.width, rows, scan.framesPerRow);
    }

    // True when the pet can look at the cursor: it has a gaze image, or a v2 sheet's look rows.
    get hasGaze() { return !!this.gazeImage || this.lookRows; }

    // Which gaze frame to draw for a cursor at (cx, cy) and a sprite centre at (sx, sy). The index
    // means what drawGaze expects: one of the nine frames of the gaze image, or a look direction.
    gazeFor(sx, sy, cx, cy, near) {
      return this.gazeImage ? Z.frameForCursor(sx, sy, cx, cy, near) : Z.ringFrameForCursor(sx, sy, cx, cy, near);
    }

    // Number of frames on a row (at least 1, so an empty row still shows something).
    frames(row) { return Math.max(1, this.framesPerRow[row] || 1); }

    // An empty row (a pet that leaves a state out) falls back to the idle row.
    usableRow(row) { return this.framesPerRow[row] > 0 ? row : 0; }

    // Playback speed of a row: the pet's own fps from pet.json, else the default.
    fps(row) { return this.fpsPerRow[row] || T.DEFAULT_FPS; }

    setFps(fps) {
      if (Array.isArray(fps)) this.fpsPerRow = fps.slice();
    }

    // Seconds to play a row's frames once. This is the length of every one-shot animation.
    seconds(row) { const r = this.usableRow(row); return T.oneShotSeconds(this.frames(r), this.fps(r)); }

    draw(ctx, row, col) {
      ctx.clearRect(0, 0, G.FRAME_W, G.FRAME_H);
      ctx.drawImage(this.image, col * G.FRAME_W, row * G.FRAME_H, G.FRAME_W, G.FRAME_H, 0, 0, G.FRAME_W, G.FRAME_H);
    }

    // Draw a gaze frame. With a gaze image, index is one of its nine frames (index into Z.NAMES).
    // With a v2 sheet's look rows, it is one of the 16 directions, or Z.RING_CENTRE for the idle
    // frame. Does nothing otherwise, so a plain pet keeps drawing its normal frame.
    drawGaze(ctx, index) {
      if (!this.gazeImage) {
        if (!this.lookRows) return false;
        if (index === Z.RING_CENTRE) { this.draw(ctx, 0, 0); return true; }
        if (!(index >= 0 && index < Z.RING_STEPS)) return false;
        const cell = Z.ringCell(index);
        this.draw(ctx, cell.row, cell.col);
        return true;
      }
      if (!(index >= 0 && index < Z.NAMES.length)) return false;
      const col = index % Z.COLS, row = Math.floor(index / Z.COLS);
      ctx.clearRect(0, 0, G.FRAME_W, G.FRAME_H);
      ctx.drawImage(this.gazeImage, col * G.FRAME_W, row * G.FRAME_H, G.FRAME_W, G.FRAME_H, 0, 0, G.FRAME_W, G.FRAME_H);
      return true;
    }
  }

  function decode(dataUrl) {
    return new Promise((resolve) => {
      const img = new Image();
      img.onload = () => resolve(img);
      img.onerror = () => resolve(null);
      img.src = dataUrl;
    });
  }

  // info: { name, rows, fps (one number per row), dataUrl, gazeUrl? } from the main process.
  // Resolves to a Sheet, or null on a problem with the main sheet. A gaze image that cannot be
  // decoded is dropped, and the pet works as a plain Petdex pet.
  async function load(info) {
    if (!info || !info.dataUrl || !G.rowsForSize(G.FRAME_W * G.COLS, G.FRAME_H * info.rows)) return null;
    const img = await decode(info.dataUrl);
    if (!img) return null;
    if (G.rowsForSize(img.naturalWidth, img.naturalHeight) !== info.rows) return null;
    let gaze = null;
    if (info.gazeUrl) {
      const g = await decode(info.gazeUrl);
      if (g && Z.isGazeSheet(g.naturalWidth, g.naturalHeight)) gaze = g;
    }
    try { return new Sheet(img, info.rows, info.name, info.fps, gaze); } catch { return null; }
  }

  window.T3Sheet = { load };
})();
