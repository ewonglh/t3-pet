// PetController: behaviour + rendering for the pet inside a container element. The pet is drawn
// from a Petdex sheet (spritesheet.js): Pip, or the pet the user chose.
// Used by the Electron overlay (a pet-sized window onto one display's work area, #189) and by
// preview.html's playground. Coordinates are CSS px relative to the container; the host feeds it
// cursor positions. In the overlay the container is a work-area-sized root moved by a transform, so
// these are work-area coordinates, not window coordinates.
(function () {
  'use strict';
  const A = window.T3Anims, G = window.T3SheetGrid, P = window.T3PetRows, ST = window.T3SheetTiming, F = window.T3Float, PR = window.T3Press, LR = window.T3LoopRate;
  const V = window.T3Viewport || { union: (rs) => rs[0] || null }; // preview.html may not load it
  const PS = window.T3PetScale || { readPetScale: (v) => (typeof v === 'number' && v > 0 ? v : 1) }; // preview.html may not load it

  // Ground shadow canvas, in art pixels (drawn at 3x, like the 192 px sheet frame at 1:1).
  const SH_W = 44, SH_H = 8;
  // Height in art px at which the ground shadow has faded out completely: half the 192x208 frame, well
  // above a hop or a bounce, below a floating pet's resting height.
  const SHADOW_GONE = 96;

  const CFG = {
    stopDist: 70, // how close (CSS px at 3x) the pet gets to the cursor
    startDist: 130, // cursor must be at least this far away before it sets off
    walkSpeed: 150,
    runSpeed: 540,
    runAbove: 420, // distance at which it starts running
    gravity: 2600,
    sleepAfter: 30000, // ms without cursor movement
    footPad: 2,
    hurtFloorSpeed: 1250, // landing faster than this (px/s at 3x) hurts: a drop from ~1/3 of a 1080p screen
    hurtWallSpeed: 650, // hitting a screen edge faster than this hurts
    pokeWindow: 1200, // ms; 3 clicks inside it make him cry, 5 knock him out
    gazeRadius: 220, // CSS px at 3x: inside this the idle pet looks at the cursor (pets with gaze frames only)
    gazeNear: 24, // CSS px at 3x: closer than this to the sprite centre, show the centre gaze frame
  };

  const clamp = (v, a, b) => Math.max(a, Math.min(b, v));

  function el(tag, cls) {
    const e = document.createElement(tag);
    e.className = cls;
    e.style.cssText = 'position:absolute;left:0;top:0;pointer-events:none;image-rendering:pixelated;will-change:transform;';
    return e;
  }

  // A soft three-tone pixel ellipse. alt = how high the pet is in art px; it shrinks and fades as it rises,
  // and is gone at SHADOW_GONE. Returns how much of it is left (0 to 1). A gone shadow is not part of the
  // window's box (#189), so a pet floating high up does not stretch the window down to the floor.
  function drawShadow(ctx, width, alt) {
    const cx = SH_W / 2, cy = SH_H / 2;
    const up = Math.max(0, alt);
    const k = 1 / (1 + up / 30);
    const fade = Math.max(0, 1 - up / SHADOW_GONE);
    const rx = (width / 2) * (0.5 + 0.5 * k);
    const ry = 2.6 * (0.6 + 0.4 * k);
    const a = k * k;
    const tones = [70 * a + 10, 46 * a + 8, 24 * a + 6].map((v) => `rgba(0,0,0,${(Math.round(v * fade) / 255).toFixed(3)})`);
    ctx.clearRect(0, 0, SH_W, SH_H);
    if (!fade) return 0;
    for (let y = Math.floor(cy - ry); y <= Math.ceil(cy + ry); y++) {
      for (let x = Math.floor(cx - rx); x <= Math.ceil(cx + rx); x++) {
        const dx = (x + 0.5 - cx) / rx, dy = (y + 0.5 - cy) / ry;
        const d = dx * dx + dy * dy;
        if (d > 1) continue;
        ctx.fillStyle = d < 0.35 ? tones[0] : d < 0.7 ? tones[1] : tones[2];
        ctx.fillRect(x, y, 1, 1);
      }
    }
    return fade;
  }

  class PetController {
    constructor(root, host = {}) {
      this.root = root;
      this.host = host;
      this.shadow = el('canvas', 't3-shadow');
      this.stage = el('canvas', 't3-stage');
      this.shadow.width = SH_W; this.shadow.height = SH_H;
      this.stage.width = G.FRAME_W; this.stage.height = G.FRAME_H;
      this.stage.style.imageRendering = 'auto'; // HD art scales smoothly
      this.stage.style.visibility = 'hidden'; // until a sheet is loaded
      root.append(this.shadow, this.stage);
      this.sctx = this.stage.getContext('2d');
      this.shctx = this.shadow.getContext('2d');

      this.w = 800; this.h = 600;
      this.x = 400; this.alt = 0; this.vx = 0; this.vy = 0;
      this.mode = 'ground';
      this.gravity = false; // #37: off (default, #140) floats; on walks, falls and can be hurt (see float.js)
      this.scale = 1; // #142: the size setting, 0.5 to 2; everything drawn or measured goes through u()
      this.cursor = { x: 0, y: 0, has: false, movedAt: performance.now() };
      this.status = { state: 'idle', title: '', key: '', since: 0 };
      this.paused = false;
      this.asleep = false; this.sleepSince = 0;
      this.timers = { land: Infinity, wake: Infinity, petted: Infinity, hurt: Infinity, ouch: Infinity, drag: 0, fall: 0 };
      this.hurtSide = 0; this.pokes = [];
      this.facing = 0; this.faceHold = 0; this.phase = 0;
      this.chasing = false; this.running = false;
      this.hover = false; this.drag = null; this.press = null;
      this.hold = false; // the pill or cards are open: stay put and keep the head clear
      this.seed = Math.random() * 100;
      this.last = performance.now();
      this.raf = 0; this.timer = 0;
      this.bobClock = LR.bobClock(); // #155: the bob stops while a floating pet rests
      this.capped = false; // the pending timer is a capped-rate frame (#154), not the slow rest timer
      this.loopAt = 0; // when the last loop started
      this.frame = null;
      this.sheet = null;
      this.idleDelayMs = ST.IDLE_DELAY_DEFAULT; // #118, replaced by the saved setting once the overlay is ready
      this.animName = ''; this.animSince = 0;
      this.kick();
    }

    // ---- host API ---------------------------------------------------------------------
    // The size of the space the pet moves in: the work area of the display it is on, in the
    // overlay (#189). `reason` says why it changed: 'init' (the first size), 'switch' (another
    // display, so the pet drops in there), 'carry' (another display while in hand, so it stays under
    // the pointer), or 'resize' (the same display's work area changed). W and h are the new space.
    setBounds(w, h, reason) {
      const first = !this.sized;
      this.w = w; this.h = h; this.sized = true;
      // A carried pet (#178): the display changed mid-drag. Keep the drag going and reset nothing:
      // no drop-in, no mode change, no clamp of the pet's old x into the new width. The pointer in
      // the new work area was just given to pointer()/placeCursor(), so it places the pet there.
      if (reason === 'carry' && this.mode === 'drag' && this.drag) {
        const c = this.cursor, d = this.drag;
        this.x = clamp(c.x - d.gx, 10, w - 10);
        this.alt = Math.max(0, this.groundY() - (c.y - d.gy));
        this.kick();
        return;
      }
      if (first || reason === 'switch') {
        // drop in from above, near the cursor if we know where it is
        const tx = this.cursor.has ? this.cursor.x - CFG.stopDist * this.k() : w * 0.72;
        this.x = clamp(tx, 40, w - 40);
        this.alt = Math.min(h * 0.55, 420);
        this.vy = 0; this.vx = 0;
        this.mode = this.gravity ? 'fall' : 'float'; this.timers.fall = 0;
        this.softLanding = true; // his own entrance never hurts
        this.wakeUp(false);
      } else {
        this.x = clamp(this.x, 30, w - 30);
      }
      this.kick();
    }

    // Where the pointer is, in this window's coordinates, after the window moved to another display
    // (#178). Not a pointer move: nothing wakes and the idle clock is left alone.
    placeCursor(x, y) {
      const c = this.cursor;
      c.x = x; c.y = y; c.has = true;
    }

    pointer(x, y) {
      const c = this.cursor;
      if (!c.has || Math.abs(x - c.x) + Math.abs(y - c.y) > 2) {
        c.movedAt = performance.now();
        if (this.asleep) this.wakeUp(true);
      }
      c.x = x; c.y = y; c.has = true;
      this.updateHover();
      this.kick();
    }

    // The hover radius setting (#20): how close the cursor must be for the idle pet to look at it,
    // in CSS px at 3x, the unit CFG.gazeRadius already uses. Takes effect on the next frame.
    setGazeRadius(px) {
      if (!Number.isFinite(px)) return;
      CFG.gazeRadius = clamp(px, 80, 400);
      this.kick();
    }

    // The size setting (#142), from the settings window via the main process: 0.5 to 2 in steps of
    // 0.25. Takes effect at once. The drawing, hit box, shadow, gaze radius and walking speed all
    // follow u(), so they scale together. A size other than 1 is drawn nearest-neighbour (the stage
    // is scaled by CSS, so `image-rendering` is the switch; the frame itself is drawn 1:1): in-between
    // sizes get uneven pixels, which is accepted. At 1 it keeps the smooth scaling it always had.
    setScale(v) {
      const next = PS.readPetScale(v);
      if (next === this.scale) return;
      this.scale = next;
      this.stage.style.imageRendering = next === 1 ? 'auto' : 'pixelated';
      this.fit();
      this.kick();
    }

    // Keep the whole pet inside the window, on its feet: after a size change a bigger pet could
    // overhang an edge or, floating, poke out of the top. Ground mode keeps its feet where they are.
    fit() {
      if (!this.sized) return;
      const b = this.petBox(true);
      const half = (b.r - b.l) / 2;
      if (half * 2 < this.w) this.x = clamp(this.x, half, this.w - half);
      this.alt = clamp(this.alt, 0, this.maxAlt());
    }

    // The highest the feet can be with the head still inside the window (0 with no sheet to measure).
    maxAlt() {
      if (!this.sheet) return Infinity;
      const b = this.petBox(true);
      return Math.max(0, this.groundY() - (b.b - b.t) - 4);
    }

    // Gravity on or off (#37), from the settings window via the main process. On is today's
    // behaviour. Off, the pet floats: it drifts and bobs in two dimensions and never falls or is
    // hurt, and the same sheet rows are used. Switching on drops it gently from where it floats;
    // switching off lifts it from the floor into the float band. Takes effect at once.
    setGravity(on) {
      on = !!on;
      if (on === this.gravity) return;
      this.gravity = on;
      if (!on) {
        // Leave any fall or landing, and start floating from the height it is at now.
        if (this.mode === 'fall' || this.mode === 'ground') { this.mode = 'float'; this.vy = 0; }
        this.chasing = false; this.running = false;
        if (this.asleep) this.wakeUp(false);
      } else {
        // Back to gravity: drop from where it is (never as a hurt fall).
        if (this.mode === 'float') { this.mode = 'fall'; this.vy = 0; this.vx = 0; this.softLanding = true; }
      }
      this.kick();
    }

    // A press on the pet (#106). It is not a pick-up yet: the press is read as a tap, a hold or a
    // drag while it is down (see src/shared/press.js), and only a hold or a drag lifts the pet. A
    // tap leaves it standing, so a click and release never moves the window or starts a fall.
    pointerDown() {
      if (!this.hover || this.mode === 'drag' || this.press) return false;
      const now = performance.now();
      const feetY = this.groundY() - this.alt;
      // px and palt: how it stood at the press, so a tap can put it back untouched (no fall, no move).
      this.press = { gx: this.cursor.x - this.x, gy: this.cursor.y - feetY, sx: this.cursor.x, sy: this.cursor.y, at: now, px: this.x, palt: this.alt, mode: this.mode };
      if (this.asleep) this.wakeUp(false);
      this.host.setClickable && this.host.setClickable(true);
      this.kick();
      return true;
    }

    // The press turned into a pick-up: drag from here on. Only a hold or a drag reaches this.
    lift() {
      const p = this.press;
      if (!p) return;
      this.press = null;
      this.drag = { gx: p.gx, gy: p.gy, sx: p.sx, sy: p.sy, at: p.at, vx: 0, vy: 0, px: p.px, palt: p.palt, swing: 0 };
      this.prevMode = p.mode === 'drag' ? 'ground' : p.mode;
      this.mode = 'drag'; this.timers.drag = 0;
      this.softLanding = false;
      // In hand (#178): the main process now moves the window to the pointer's display, so the
      // drag can cross a seam. drop() sends the matching false on every way the drag can end.
      this.host.setHeld && this.host.setHeld(true);
      this.kick();
    }

    // The pet leaves the hand (#178): gravity on falls to this display's floor, gravity off floats
    // there. Used by the drag release and by every path that ends a drag the user did not finish
    // (a pointer cancel, the window losing focus, the renderer going away). Returns true when it
    // ended a drag, so the caller can clear its own dragging look.
    release(thrown) {
      const d = this.drag;
      this.drag = null;
      if (!d) return false;
      this.host.setHeld && this.host.setHeld(false);
      this.softLanding = false;
      if (!this.gravity) {
        // Released with gravity off: carry on floating from where it was let go.
        this.mode = 'float'; this.vy = 0; this.vx = 0;
      } else {
        this.mode = 'fall'; this.timers.fall = 0;
        const k = thrown ? 1 : 0; // a throw keeps its momentum; an interrupted drag drops straight
        this.vx = clamp(d.vx * 0.6 * k, -1400, 1400);
        this.vy = clamp(-d.vy * 0.5 * k, -600, 900);
      }
      this.updateHover();
      this.kick();
      return true;
    }

    // Drop the pet without a finish: a pointer cancel, the window losing focus or the renderer
    // going away mid-press or mid-drag. A press that never lifted is put back where it stood, with no
    // click counted; a drag is released in place. Returns true when it was a drag (for the caller's
    // dragging look).
    drop() {
      if (this.drag) return this.release(false);
      if (this.press) {
        this.cancelPress();
        return false;
      }
      return false;
    }

    // The pointer left the window, or a menu opened, mid-press: drop it without counting it as a
    // click, so nothing is petted or thrown by accident, and put the pet back where it was.
    cancelPress() {
      if (this.drag) { this.release(false); return; }
      const p = this.press;
      this.press = null;
      if (p) { this.mode = p.mode; this.x = p.px; this.alt = p.palt; this.vx = 0; this.vy = 0; this.timers.fall = 0; }
      this.updateHover();
      this.kick();
    }

    pointerUp() {
      const p = this.press;
      if (p) {
        // Released without a pick-up yet, so it was a tap or a hold that ended (#106). A tap plays the
        // petting animation and nothing else: the pet goes back exactly as it stood, so no fall and
        // no move. A hold has lifted this pet: lift it now and let it drop from there, as a release
        // after a drag does.
        this.press = null;
        const kind = PR.classify({ ms: performance.now() - p.at, dx: this.cursor.x - p.sx, dy: this.cursor.y - p.sy });
        if (kind !== 'hold') {
          // A click is a poke (gentle ones are pets). Opening T3 Code is the pill's and cards' job.
          this.mode = p.mode; this.x = p.px; this.alt = p.palt; this.vx = 0; this.vy = 0; this.timers.fall = 0;
          this.poke();
          this.updateHover();
          this.kick();
          return;
        }
        this.press = p;
        this.lift();
      }
      this.release(true);
    }

    setStatus(s) {
      const state = (s && s.state) || 'idle';
      const key = (s && s.key) || state + ':' + ((s && s.title) || '');
      if (key !== this.status.key || state !== this.status.state) {
        this.status = { state, title: (s && s.title) || '', key, since: performance.now() };
        if (state !== 'idle' && this.asleep) this.wakeUp(true);
      }
      this.kick();
    }

    setPaused(p) { this.paused = !!p; this.kick(); }

    pet() {
      this.timers.petted = 0;
      if (this.asleep) this.wakeUp(false);
      this.kick();
    }

    // A click: gentle ones are pets; too many in a row make him cry, then knock him out.
    poke() {
      const now = performance.now();
      this.pokes = this.pokes.filter((t) => now - t < CFG.pokeWindow);
      this.pokes.push(now);
      if (this.pokes.length >= 5) { this.pokes = []; this.bonk(0); }
      else if (this.pokes.length >= 3) { this.timers.ouch = 0; this.timers.petted = Infinity; this.wakeUp(false); this.kick(); }
      else this.pet();
    }

    // Hit something hard: side -1/1 = a screen edge, 0 = the floor (or poked senseless).
    bonk(side) {
      const T = this.timers;
      T.hurt = 0; T.ouch = Infinity; T.petted = Infinity; T.land = Infinity;
      this.hurtSide = side;
      if (this.asleep) this.wakeUp(false);
      this.kick();
    }

    sleepNow() {
      if (this.mode !== 'ground' && this.mode !== 'float') return;
      this.asleep = true; this.sleepSince = performance.now();
      this.chasing = false; this.vx = 0;
      this.host.setAsleep && this.host.setAsleep(true);
      this.kick();
    }

    // ---- internals --------------------------------------------------------------------
    k() { return this.u() / 3; } // distance scale relative to the 3x design size
    // The size of one art pixel in CSS px. The 100% size is snapped to whole device pixels, as it
    // always was, and the size setting (#142) multiplies that, unsnapped, so the steps are exact
    // fractions of it (125% is 1.25 times 100%, not 1.25 rounded to a device pixel).
    u() {
      const dpr = window.devicePixelRatio || 1;
      const base = this.host.scale ? this.host.scale() : 3;
      const dev = Math.max(2, Math.round(base * dpr));
      return (dev / dpr) * this.scale;
    }
    snap(v) { const dpr = window.devicePixelRatio || 1; return Math.round(v * dpr) / dpr; }
    groundY() { return this.h - CFG.footPad; }

    wakeUp(startle) {
      const was = this.asleep;
      this.asleep = false;
      this.cursor.movedAt = performance.now();
      if (was) {
        if (startle) this.timers.wake = 0;
        this.host.setAsleep && this.host.setAsleep(false);
      }
    }

    // While the pill or cards are open the pet stops following the cursor.
    setHold(on) {
      this.hold = !!on;
      if (this.hold) this.chasing = false;
      this.kick();
    }

    // Show this Petdex Sheet (see spritesheet.js). With null nothing is drawn.
    setSheet(sheet) {
      this.sheet = sheet || null;
      this.stage.style.visibility = this.sheet ? '' : 'hidden';
      this.fit(); // a bigger pet's box is only known once its sheet is
      this.kick();
    }

    setFps(fps) {
      if (this.sheet && Array.isArray(fps)) {
        this.sheet.setFps(fps);
        this.kick();
      }
    }

    // The animation pause (#118, #139), in ms: how long a stationary loop rests on frame 0 between plays.
    // 0 loops with no pause. Takes effect on the next frame, with any frame rate.
    setIdleDelay(ms) {
      if (!Number.isFinite(ms)) return;
      this.idleDelayMs = ST.readIdleDelay(ms);
      this.kick();
    }

    // steady: leave out the animation's own hops, so things placed against the pet (the cards)
    // stay put while it celebrates. Falling and being carried still move it.
    petBox(steady = false) {
      const u = this.u();
      const feetY = this.groundY() - this.alt - (!steady && this.frame ? this.frame.offsetY * u : 0);
      if (!this.sheet) return { l: this.x, r: this.x, t: feetY, b: feetY }; // nothing drawn, nothing to hover
      const s = u / 3, b = this.sheet.box;
      return {
        l: this.x + (b.left - G.FRAME_W / 2) * s, r: this.x + (b.right + 1 - G.FRAME_W / 2) * s,
        t: feetY - (b.bottom - b.top + 1) * s, b: feetY + u,
      };
    }

    updateHover() {
      if (!this.cursor.has) return;
      const b = this.petBox();
      const c = this.cursor;
      // A press keeps the pet clickable even if the pointer drifts off it, so the release lands here.
      const hover = this.mode === 'drag' || !!this.press || (c.x >= b.l && c.x <= b.r && c.y >= b.t && c.y <= b.b);
      if (hover !== this.hover) {
        this.hover = hover;
        this.host.setClickable && this.host.setClickable(hover);
      }
    }

    // The pointer has not moved, but the main process has put the window back to click-through
    // (the menu closed, the follow-up bar went), so the hover has to be told again even if it did
    // not change (#196). The shell asks for this when it resyncs the click state, and takes the
    // answer: true when the pointer is over the pet (or a press or a drag keeps it ours).
    resendHover() {
      if (!this.cursor.has) return this.hover;
      const b = this.petBox();
      const c = this.cursor;
      const hover = this.mode === 'drag' || !!this.press || (c.x >= b.l && c.x <= b.r && c.y >= b.t && c.y <= b.b);
      if (hover !== this.hover) { this.hover = hover; this.kick(); }
      return hover;
    }

    // Seconds a one-shot animation lasts. A pet plays the row it maps to once, so the time is that
    // row's own length (frames / fps), which differs per pet. hurt, dizzy and ouch all map to one
    // row, so dizzy adds nothing.
    dur(name) {
      if (!this.sheet) return 0;
      if (name === 'dizzy') return 0;
      return this.sheet.seconds(P.rowFor(name));
    }

    busyAnim() {
      const t = this.timers;
      if (t.land < this.dur('land') || t.wake < this.dur('wake') || t.petted < this.dur('petted')) return true;
      if (t.hurt < this.dur('hurt') + this.dur('dizzy') || t.ouch < this.dur('ouch')) return true;
      if (this.status.state === 'done' && (performance.now() - this.status.since) / 1000 < this.dur('done')) return true;
      return false;
    }

    update(dt, now) {
      const T = this.timers;
      for (const k of ['land', 'wake', 'petted', 'hurt', 'ouch', 'drag', 'fall']) T[k] += dt;
      const u = this.u(), k = u / 3;
      // How hard a fall or a wall hurts depends on the speed of the hit, not on how big the pet is
      // drawn (#142): speeds that scale with the pet (k) would make a 200% pet unhurtable. This is k
      // for the screen's pixel density alone.
      const kHurt = k / this.scale;
      const ground = this.groundY();
      const c = this.cursor;

      // A press that has become a drag or lasted long enough to be a hold is a pick-up (#106): the
      // pet lifts and follows the pointer. Checked every frame, so a hold works without moving.
      if (this.press && PR.classify({ ms: now - this.press.at, dx: c.x - this.press.sx, dy: c.y - this.press.sy }) !== 'tap') this.lift();

      if (this.mode === 'drag' && this.drag) {
        const d = this.drag;
        const nx = c.x - d.gx;
        const nalt = Math.max(0, ground - (c.y - d.gy));
        const ivx = (nx - this.x) / Math.max(dt, 1 / 240), ivy = (nalt - this.alt) / Math.max(dt, 1 / 240);
        const a = 1 - Math.exp(-dt * 14);
        d.vx += (ivx - d.vx) * a; d.vy += (-ivy - d.vy) * a;
        d.swing += (clamp(d.vx / 700, -1, 1) - d.swing) * (1 - Math.exp(-dt * 8));
        // Clamped to this window's edges. After a carry the window is the new display's, and the
        // cursor frame with it is rebased into it (#178), so the clamp is against the right window
        // and never pins the pet to the display it was dragged from.
        this.x = clamp(nx, 10, this.w - 10); this.alt = nalt;
        this.vx = 0;
        return;
      }

      if (this.mode === 'fall') {
        this.vy -= CFG.gravity * dt; // vy: upward speed. Not scaled by size (#142): a drop takes as long at any size
        this.alt += this.vy * dt;
        this.x += this.vx * dt;
        this.vx *= Math.exp(-dt * 0.8);
        for (const side of [-1, 1]) {
          const edge = side < 0 ? 20 * k : this.w - 20 * k;
          if (side * (this.x - edge) <= 0) continue;
          if (Math.abs(this.vx) > CFG.hurtWallSpeed * kHurt && T.hurt > 0.5) this.bonk(side);
          this.x = edge; this.vx = -side * Math.abs(this.vx) * 0.5;
        }
        if (this.alt <= 0) {
          const impact = -this.vy;
          this.alt = 0; this.vy = 0; this.vx *= 0.25;
          this.mode = 'ground';
          if (impact > CFG.hurtFloorSpeed * kHurt && T.hurt > 0.5 && !this.softLanding) this.bonk(0);
          else if (T.hurt > this.dur('hurt')) T.land = 0;
          this.softLanding = false;
        }
        return;
      }
      // Floating (gravity off, #37): drift and bob in two dimensions. Same sheet rows as gravity
      // on, so the screens look the same; the difference is only that it moves in 2D and never
      // falls, lands or gets hurt. Gaze still works (the sprite is the same).
      if (this.mode === 'float') {
        // Sleep when idle and left alone, as on the ground; any cursor move wakes it (pointer()).
        if (!this.asleep && this.status.state === 'idle' && now - c.movedAt > CFG.sleepAfter && !this.busyAnim() && !this.paused) {
          this.asleep = true; this.sleepSince = now;
          this.host.setAsleep && this.host.setAsleep(true);
        }
        const p = F.point(now, this.seed, this.w, this.h);
        // A pet asleep, held (pill open) or hovered stops travelling, and also stops bobbing and drops to
        // the slow timer (#155; see loop-rate.js). Easing towards the drift point keeps a window resize
        // or the switch to floating from jumping it.
        const still = this.paused || this.asleep || this.hold || this.hover;
        // The drift point is chosen without knowing the pet's size, so a bigger pet is kept inside
        // the window here (#142): its box within the edges, its head below the top.
        const b = this.petBox(true), half = (b.r - b.l) / 2;
        const goalX = still ? this.x : clamp(p.x, Math.min(half, this.w / 2), Math.max(this.w - half, this.w / 2));
        const goalAlt = still ? this.alt : clamp(Math.max(0, p.alt), 0, this.maxAlt());
        const e = 1 - Math.exp(-dt * 2.5);
        this.x += (goalX - this.x) * e;
        this.alt += (goalAlt - this.alt) * e;
        this.vx = 0; this.vy = 0; this.chasing = false; this.running = false;
        this.phase = 0; // no footsteps
        return;
      }

      // on the ground: sleep / wake
      const st = this.status.state;
      const idleFor = now - c.movedAt;
      if (!this.asleep && st === 'idle' && !this.chasing && Math.abs(this.vx) < 1 && idleFor > CFG.sleepAfter && !this.busyAnim()) {
        this.asleep = true; this.sleepSince = now;
        this.host.setAsleep && this.host.setAsleep(true);
      }

      // follow the cursor horizontally, keeping a little distance
      let desired = 0;
      const canMove = !this.paused && !this.asleep && c.has && !this.busyAnim() && !this.hover && !this.hold;
      if (canMove) {
        const dx = c.x - this.x;
        const side = dx > 0 ? -1 : 1; // which side of the cursor we're on
        const goal = clamp(c.x + side * CFG.stopDist * k, 24 * k, this.w - 24 * k);
        const err = goal - this.x;
        if (!this.chasing && Math.abs(dx) > CFG.startDist * k && Math.abs(err) > 6) this.chasing = true;
        if (this.chasing) {
          this.running = Math.abs(err) > (this.running ? 160 : CFG.runAbove) * k;
          const vmax = (this.running ? CFG.runSpeed : CFG.walkSpeed) * k;
          desired = clamp(err * 3.2, -vmax, vmax);
          if (Math.abs(err) < 2 && Math.abs(this.vx) < 20 * k) { this.chasing = false; desired = 0; }
        }
      } else this.chasing = false;
      if (!this.chasing) this.running = false;
      this.vx += (desired - this.vx) * (1 - Math.exp(-dt * 7));
      if (!this.chasing && Math.abs(this.vx) < 2) this.vx = 0;
      this.x = clamp(this.x + this.vx * dt, 16 * k, this.w - 16 * k);

      const stride = (this.running ? 20 : 14) * u;
      this.phase = (this.phase + (Math.abs(this.vx) * dt) / stride) % 1;
      if (Math.abs(this.vx) > 25 * k) { this.facing = Math.sign(this.vx); this.faceHold = 0.25; }
      else if ((this.faceHold -= dt) <= 0) this.facing = 0;
    }

    pickAnim(now) {
      const T = this.timers;
      const st = this.status.state;
      const u = this.u();
      const c = this.cursor;
      const feetY = this.groundY() - this.alt;
      const look = c.has ? {
        x: clamp((c.x - this.x) / (90 * u / 3), -1, 1) * 0.99,
        y: c.y < feetY - 60 * u ? -1 : c.y > feetY + 4 * u ? 1 : 0,
      } : { x: 0, y: 0 };
      const ctx = { look, facing: this.facing, phase: this.phase, seed: this.seed };
      if (this.mode === 'drag') return ['picked', T.drag, Object.assign(ctx, { swing: this.drag ? this.drag.swing : 0 })];
      const hurtFor = this.dur('hurt');
      if (T.hurt < hurtFor) return ['hurt', T.hurt, Object.assign(ctx, { side: this.hurtSide })];
      if (this.mode === 'fall') return ['fall', T.fall, ctx];
      if (T.hurt < hurtFor + this.dur('dizzy')) return ['dizzy', T.hurt - hurtFor, ctx];
      if (T.ouch < this.dur('ouch')) return ['ouch', T.ouch, ctx];
      if (T.land < this.dur('land')) return ['land', T.land, ctx];
      if (T.wake < this.dur('wake')) return ['wake', T.wake, ctx];
      if (T.petted < this.dur('petted')) return ['petted', T.petted, ctx];
      if (this.asleep) return ['sleep', (now - this.sleepSince) / 1000, ctx];
      if (Math.abs(this.vx) > 12 && this.facing) {
        if (st === 'error') Object.assign(ctx, { brows: 'sad', mouth: 'frown' });
        else if (st === 'waiting') Object.assign(ctx, { brows: 'up', mouth: 'o' });
        else if (st === 'working') Object.assign(ctx, { brows: 'focus', mouth: 'flat' });
        return [this.running ? 'run' : 'walk', now / 1000, ctx];
      }
      const since = (now - this.status.since) / 1000;
      if (st === 'working' || st === 'waiting' || st === 'done' || st === 'error') return [st, since, ctx];
      return ['idle', now / 1000, ctx];
    }

    // Which gaze frame to show, or -1 to draw the normal frame. Only the idle pet looks: not in the
    // air, asleep, dragged, mid-animation, or walking. Hovering it (the pill opening) does not stop
    // it: looking at the cursor is the point. (Follow cursor being off does not stop it either; that
    // setting only stops it walking.) Pets without gaze frames, and a cursor outside CFG.gazeRadius,
    // never get one, so they behave exactly as before.
    gazeFrame(animName) {
      if (animName !== 'idle' || !this.sheet || !this.sheet.hasGaze) return -1;
      const c = this.cursor;
      const inAir = this.mode === 'fall' || this.mode === 'drag';
      if (!c.has || this.asleep || inAir) return -1;
      // Floating (gravity off) keeps looking while it drifts: the eyes are the point. On the
      // ground only a still pet looks, as before.
      if (this.mode !== 'float' && (this.moving() || this.busyAnim())) return -1;
      const k = this.u() / 3, b = this.petBox(true);
      const sx = (b.l + b.r) / 2, sy = (b.t + b.b) / 2;
      const r = CFG.gazeRadius * k;
      const dx = c.x - sx, dy = c.y - sy;
      if (dx * dx + dy * dy > r * r) return -1;
      return this.sheet.gazeFor(sx, sy, c.x, c.y, CFG.gazeNear * k);
    }

    render(now) {
      const u = this.u();
      const [name, t, ctx] = this.pickAnim(now);
      // The idle clock starts afresh each time the animation changes, so a cycle always begins on
      // frame 0 (#118).
      if (name !== this.animName) { this.animName = name; this.animSince = now; }
      const f = A.frame(name, t, ctx);
      this.frame = f;

      // Which frame of the row to draw. Stationary loops (idle, sleep, working, waiting, error; pet-rows.js, ANIM_KIND) play their row once,
      // then rest on frame 0 for the animation pause, then repeat; movement loops with no pause.
      let row = 0, col = 0;
      if (this.sheet) {
        const sh = this.sheet;
        row = sh.usableRow(P.rowFor(name, ctx));
        if (P.isIdleAnim(name)) {
          const cyc = ST.idleCycle((now - this.animSince) / 1000, sh.frames(row), sh.fps(row), this.idleDelayMs);
          col = cyc.col;
          if (cyc.resting) {
            // Still: no hop, no squash, and no 60 fps redraw. Wake at the end of the pause (and at
            // least once a second, so sleeping and state changes are noticed).
            f.offsetY = 0; f.smooth = false; f.fps = 1; f.resting = true; f.waitMs = cyc.waitMs;
            f.pose = Object.assign({}, f.pose, { squash: 0 });
          }
        } else col = Math.floor(t * sh.fps(row)) % sh.frames(row);
      }
      const sit = !!f.pose.sit;

      // pet: the current frame of the sheet, feet on the ground
      const ground = this.groundY();
      const bobT = this.mode === 'float' ? this.bobClock.at(now, LR.floatRests(this.rate())) : now;
      const lift = (f.offsetY + (this.mode === 'float' ? F.bob(bobT, this.seed) : 0)) * u;
      if (this.sheet) {
        const sh = this.sheet, s = u / 3, box = sh.box;
        const gaze = this.gazeFrame(name);
        if (gaze < 0) { sh.draw(this.sctx, row, col); if (!f.resting) f.fps = Math.max(f.fps || 0, sh.fps(row)); }
        else sh.drawGaze(this.sctx, gaze);
        f.gaze = gaze;
        // feet (lowest painted pixel of the idle row) on the ground, body centred on x
        const left = this.snap(this.x - (G.FRAME_W / 2) * s);
        const top = this.snap(ground - this.alt - lift - (box.bottom + 1) * s);
        this.stage.style.width = G.FRAME_W * s + 'px';
        this.stage.style.height = G.FRAME_H * s + 'px';
        this.stage.style.transform = `translate3d(${left}px,${top}px,0)`;
        this.stageRect = { x: left, y: top, width: G.FRAME_W * s, height: G.FRAME_H * s };
      }

      // shadow stays on the ground
      const shown = drawShadow(this.shctx, sit ? 36 : 30 + Math.max(0, f.pose.squash || 0) * 30, (this.alt + lift) / u) > 0;
      const shLeft = this.snap(this.x - (SH_W / 2) * u), shTop = this.snap(ground - (SH_H / 2 + 1.5) * u);
      this.shadow.style.width = SH_W * u + 'px';
      this.shadow.style.height = SH_H * u + 'px';
      this.shadow.style.transform = `translate3d(${shLeft}px,${shTop}px,0)`;
      this.shadow.style.visibility = shown ? '' : 'hidden';
      this.shadowRect = shown ? { x: shLeft, y: shTop, width: SH_W * u, height: SH_H * u } : null;

      this.host.frame && this.host.frame();
    }

    // The box around what the pet has drawn, in work-area coordinates (#189): its sprite frame and
    // its ground shadow. The sprite frame (192x208 art px, scaled) holds every pose, arms out and
    // jumps included, so the window never clips a frame's edge. Null until a sheet has been drawn.
    drawnBox() {
      if (!this.sheet || !this.stageRect) return null;
      return V.union([this.stageRect, this.shadowRect]);
    }

    // What loop-rate.js needs to know. A floating pet moves (drifts, bobs) unless it rests: asleep,
    // held or hovered (#155).
    rate(smooth = false) {
      return { mode: this.mode, chasing: this.chasing, vx: this.vx, smooth, asleep: this.asleep, hold: this.hold, hover: this.hover, press: !!this.press };
    }

    moving() { return LR.isMoving(this.rate()); }

    loop(now) {
      this.raf = 0; this.timer = 0;
      const dt = Math.min(0.05, Math.max(0, (now - this.last) / 1000));
      this.last = now; this.loopAt = now;
      this.update(dt, now);
      this.render(now);
      this.updateHover();
      this.schedule();
    }

    // While something moves, a timer at a fixed rate from loop-rate.js (30 a second floating, 60 for
    // drag, fall, chase and smooth animations): never requestAnimationFrame, whose rate is the
    // display's (241 a second on a 240 Hz screen, #154). Otherwise a slow timer at the animation's
    // own frame rate (pixel art doesn't need 60 fps to idle or sleep).
    schedule() {
      if (this.raf || this.timer) return;
      const f = this.frame;
      const fps = LR.loopFps(this.rate(!!(f && f.smooth)));
      if (fps > 0) {
        this.capped = true;
        this.timer = setTimeout(() => this.loop(performance.now()), LR.frameDelay(fps, performance.now() - this.loopAt));
      } else {
        this.capped = false;
        // At rest (the idle pause) the wait ends when the pause does, if that is sooner.
        const ms = Math.min(1000 / ((f && f.fps) || 8), f && f.resting ? Math.max(16, f.waitMs + 1) : Infinity);
        this.timer = setTimeout(() => this.loop(performance.now()), ms);
      }
    }

    // Something changed: draw soon. A capped-rate timer is at most one frame away, so it is left to
    // fire (a pointer event every 33 ms must not push the loop past its rate). The slow timer is cut short.
    kick() {
      if (this.timer) {
        if (this.capped) return;
        clearTimeout(this.timer); this.timer = 0;
      }
      if (!this.raf) this.raf = requestAnimationFrame((n) => this.loop(n));
    }
  }

  window.PetController = PetController;
  window.PetController.CFG = CFG;
})();
