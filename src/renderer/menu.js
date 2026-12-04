// The right-click menu, drawn in the overlay at the pointer and styled like the cards (design/
// pet-ui.html lines 176-210, design/pet.css .menu). It is a plain DOM menu, not Electron's native
// one, so the overlay window can keep the whole pointer: items are real buttons with a roving
// tabindex, so the keyboard lands on them and a screen reader reads them.
//
// The items and the keyboard rules come from src/shared/menu-model.js; this draws them and turns a
// press into one call in `host`. The main process owns everything an item does (open the app, mark
// cards read, choose a pet, quit), so the tray menu and this menu share one implementation.
//
// Opening and closing are the host's business too (overlay.js): it makes the window clickable and
// focused before showing the menu, and hands both back when the menu closes. While the menu is
// open it owns the pointer: overlay.js sends nothing here, so the pet is not petted by a click that
// belongs to the menu.
(function () {
  'use strict';
  const M = window.T3MenuModel;
  const SVG = 'http://www.w3.org/2000/svg';

  function mk(tag, cls, text) {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text != null) n.textContent = text;
    return n;
  }
  function icon(id, cls) {
    const s = document.createElementNS(SVG, 'svg');
    s.setAttribute('class', cls ? `icon ${cls}` : 'icon');
    s.setAttribute('aria-hidden', 'true'); // decorative: the label says it
    const u = document.createElementNS(SVG, 'use');
    u.setAttribute('href', `#i-${id}`);
    s.appendChild(u);
    return s;
  }

  // host: {
  //   act(id, petKey, state) — run a top-level item (or a pet-row pick),
  //   close(reason)  — dismiss the menu ('escape', 'outside', 'blur', 'act'),
  //   reading()      — { following, unread, pets, petKey } for labels and the submenu,
  //   area()         — { width, height } of the display's work area, in work-area coordinates,
  // }
  // The menu is drawn inside #root, which is sized to the work area and moved by the window's box
  // (#189). Its `position: fixed` makes it relative to that moved root, so its left/top are
  // work-area coordinates, the same as the pointer it opens at; only its own getBoundingClientRect
  // is window-local, and `rectOf` turns that back.
  class Menu {
    constructor(host) {
      this.host = host;
      this.el = mk('div', 'menu');
      this.el.setAttribute('role', 'menu');
      this.el.setAttribute('aria-label', 'Pet menu');
      this.sub = null; // the open submenu's <div>, or null
      this.rows = []; // the drawn top-level rows, separators included
      this.focusId = null; // which item had focus, so the submenu can hand it back
      this.el.addEventListener('keydown', (e) => this.key(e));
      // A press inside the menu never reaches the window's own mousedown (overlay.js), so a card
      // under the menu cannot be opened by it; the item's click runs from here.
      this.el.addEventListener('mousedown', (e) => e.stopPropagation());
    }

    get isOpen() { return this.el.isConnected; }

    // The open submenu's panel, for the window's box, or null.
    subPanel() { return this.sub; }

    // The work area the menu is kept inside, from the host: the display's size, not the window's
    // (#189, the window is only as big as what is visible). With no answer, nothing is clamped.
    area() {
      const a = this.host.area ? this.host.area() : null;
      return a && a.width > 0 && a.height > 0 ? a : { width: Infinity, height: Infinity };
    }

    // An element's box in work-area coordinates: its window-local rect plus the box's origin.
    rectOf(el) {
      const r = el.getBoundingClientRect();
      const o = this.host.origin ? this.host.origin() : { x: 0, y: 0 };
      return { left: r.left + o.x, right: r.right + o.x, top: r.top + o.y, bottom: r.bottom + o.y };
    }

    openAt(x, y) {
      this.build(M.items(this.host.reading()));
      // Inside #root, not <body>: the root is the work area and is moved by the window's box, so
      // the menu's fixed left/top are work-area coordinates and it travels with the content (#189).
      const home = this.host.home ? this.host.home() : document.body;
      home.appendChild(this.el);
      this.place(x, y);
      this.focus(0);
      this.host.placed && this.host.placed(); // the window's box grows to hold the menu (#189)
    }

    close(reason) {
      if (!this.isOpen) return;
      this.closeSub();
      this.el.remove();
      this.focusId = null;
      this.host.close(reason);
      this.host.placed && this.host.placed(); // the window's box shrinks back once the menu is gone (#189)
    }

    // ---- drawing -----------------------------------------------------------------------
    // Redraw the open menu from the host's current reading, keeping the row that had focus if it is
    // still drawn (a live gravity change rebuilds the list without closing the menu, #108). Focus is
    // only moved when the menu had it, so a rebuild while another window is in front does not steal
    // the keyboard or fire the overlay's own outside-press handler.
    refresh() {
      const keep = this.focusId;
      const hadFocus = this.el.contains(document.activeElement);
      const rows = M.items(this.host.reading());
      this.build(rows);
      this.host.placed && this.host.placed(); // the rebuilt menu may be a different size (#189)
      if (!hadFocus) return;
      const i = rows.findIndex((r) => !r.sep && r.id === keep);
      this.focus(i >= 0 ? i : 0);
    }

    build(rows) {
      this.closeSub();
      this.rows = rows;
      const kids = rows.map((r, i) => {
        if (r.sep) return mk('div', 'menu__sep');
        const b = mk('button', 'menu__item');
        b.type = 'button';
        b.setAttribute('role', 'menuitem');
        b.tabIndex = -1;
        b.dataset.id = r.id;
        if (r.id === this.focusId) b.dataset.remember = ''; // re-focus after a submenu round trip
        b.append(icon(r.icon), mk('span', 'menu__label', r.label));
        if (r.sub) {
          b.setAttribute('aria-haspopup', 'menu');
          b.setAttribute('aria-expanded', 'false');
          b.append(icon('chevron-right', 'menu__sub'));
        }
        if (r.checked) b.setAttribute('aria-checked', 'true');
        if (r.toggle) b.setAttribute('role', 'menuitemcheckbox');
        if (r.hint) {
          const h = mk('span', 'menu__hint', r.hint);
          h.setAttribute('aria-hidden', 'true'); // the count is spoken through a live region instead
          b.append(h);
        }
        b.addEventListener('click', () => this.press(r, i));
        // Hovering a row moves the keyboard focus to it, so Up/Down continue from where the eye is.
        b.addEventListener('pointerenter', () => this.focus(i));
        return b;
      });
      this.el.replaceChildren(...kids);
    }

    // The drawn rows that the keyboard can land on, in order, with their index in this.rows.
    items() {
      const out = [];
      this.rows.forEach((r, i) => { if (!r.sep) out.push(i); });
      return out;
    }

    focus(i) {
      const r = this.rows[i];
      if (!r || r.sep) return;
      const b = this.el.querySelector(`.menu__item[data-id="${CSS.escape(r.id)}"]`);
      if (!b) return;
      for (const x of this.el.querySelectorAll(':scope > .menu__item')) {
        x.tabIndex = x === b ? 0 : -1;
        x.classList.toggle('is-focus', x === b);
      }
      b.focus();
      this.focusId = r.id;
    }

    // ---- keyboard ----------------------------------------------------------------------
    // The row the keyboard acts on is whatever holds focus, so a real Tab or a script that focuses
    // a row both work; `focusId` is only the fallback when focus is somewhere unexpected.
    currentRow() {
      const el = document.activeElement;
      const id = el && el.dataset && el.dataset.id;
      if (id) {
        const i = this.rows.findIndex((r) => !r.sep && r.id === id);
        if (i >= 0) return i;
      }
      return this.rows.findIndex((r) => !r.sep && r.id === this.focusId);
    }

    key(e) {
      // In the submenu, its own rows take the arrow keys; Escape closes just the submenu.
      if (this.sub) {
        this.subKey(e);
        return;
      }
      const idx = this.currentRow();
      const list = this.items();
      const at = list.indexOf(idx);
      switch (e.key) {
        case 'ArrowDown': case 'ArrowUp': case 'Home': case 'End': {
          e.preventDefault();
          const to = M.move(at, e.key, list.length);
          this.focus(list[to]);
          break;
        }
        case 'Enter': case ' ': {
          e.preventDefault();
          if (idx >= 0) this.press(this.rows[idx], idx);
          break;
        }
        case 'ArrowRight': {
          const r = this.rows[idx];
          if (r && r.sub) { e.preventDefault(); this.openSub(r, idx); }
          break;
        }
        case 'Escape':
          e.preventDefault();
          this.close('escape');
          break;
        case 'Tab':
          e.preventDefault();
          this.close('tab');
          break;
        default:
          break;
      }
    }

    press(r, i) {
      if (r.sub) { this.openSub(r, i); return; }
      this.act(r);
    }

    // Run one drawn row: the model says which id and pet key it carries, so a Switch pet row keeps
    // its `pet:<key>` id and chooses that pet rather than falling through to "Pet it" (#107). The
    // reading is sent along so a toggle flips the value the reader saw (#108).
    act(r) {
      const a = M.action(r);
      if (a) this.host.act(a.id, a.petKey, this.host.reading());
    }

    // ---- submenu (Switch pet) ----------------------------------------------------------
    openSub(r, i) {
      this.closeSub();
      this.subParentId = r.id;
      const { pets, petKey } = this.host.reading();
      const rows = M.petItems(pets, petKey);
      const box = this.el.querySelector(`[data-id="${CSS.escape(r.id)}"]`);
      const panel = mk('div', 'menu menu--sub');
      panel.setAttribute('role', 'menu');
      panel.setAttribute('aria-label', r.label);
      this.subRows = rows;
      this.subFocus = 0;
      const kids = rows.map((p) => {
        const b = mk('button', 'menu__item');
        b.type = 'button';
        b.dataset.id = p.id;
        b.setAttribute('role', p.checked ? 'menuitemradio' : 'menuitemcheckbox');
        if (p.checked) { b.setAttribute('aria-checked', 'true'); b.append(icon('check', 'menu__check')); }
        else b.append(mk('span', 'menu__check', ''));
        b.append(mk('span', 'menu__label', p.label));
        b.addEventListener('click', () => this.act(p));
        b.addEventListener('pointerenter', () => { this.subFocus = rows.indexOf(p); this.subPaint(); });
        return b;
      });
      panel.replaceChildren(...kids);
      // No keydown listener on the panel: key events bubble to this.el's one handler, which routes
      // them here while this.sub is set. Two listeners would run each key twice.
      panel.addEventListener('mousedown', (e) => e.stopPropagation());
      this.el.appendChild(panel);
      this.sub = panel;
      if (box) box.setAttribute('aria-expanded', 'true');
      // Beside the item, flipped left if it would go off the right edge. The submenu is absolutely
      // positioned inside the parent menu (its backdrop-filter makes the parent the containing
      // block for fixed descendants), so the item's box is turned into parent coordinates; it may
      // overflow the parent, which is fine for an absolute box. Both boxes are work-area
      // coordinates, so they compare with the work area's size, not the window's.
      const b = this.rectOf(box || this.el);
      const p = this.rectOf(this.el);
      const a = this.area();
      const w = panel.offsetWidth, h = panel.offsetHeight;
      let left = b.right - p.left - 4;
      if (b.left + left + w > a.width - 4) left = b.left - p.left - w + 4;
      const topRoom = a.height - 4 - b.top;
      const top = Math.max(2, Math.min(b.top - p.top, b.top - p.top + topRoom - h));
      panel.style.left = `${Math.round(left)}px`;
      panel.style.top = `${Math.round(top)}px`;
      this.subFocus = Math.max(0, rows.findIndex((p) => p.checked));
      this.subPaint();
      panel.querySelectorAll('.menu__item')[this.subFocus].focus();
      this.host.placed && this.host.placed(); // the box grows to hold the submenu (#189)
    }

    subKey(e) {
      const n = this.subRows.length;
      // Follow whatever row holds focus in the submenu, so the pointer and the last key agree.
      const el = document.activeElement;
      const byId = el && el.dataset && el.dataset.id ? this.subRows.findIndex((p) => p.id === el.dataset.id) : -1;
      if (byId >= 0) this.subFocus = byId;
      switch (e.key) {
        case 'ArrowDown': case 'ArrowUp': case 'Home': case 'End':
          e.preventDefault();
          this.subFocus = M.move(this.subFocus, e.key, n);
          this.subPaint();
          this.sub.querySelectorAll('.menu__item')[this.subFocus].focus();
          break;
        case 'Enter': case ' ':
          e.preventDefault();
          this.act(this.subRows[this.subFocus]);
          break;
        case 'ArrowLeft':
          e.preventDefault();
          this.closeSub();
          this.focus(this.rows.findIndex((r) => !r.sep && r.id === this.subParentId));
          break;
        case 'Escape':
          e.preventDefault();
          this.closeSub();
          this.focus(this.rows.findIndex((r) => !r.sep && r.id === this.subParentId));
          break;
        default:
          break;
      }
    }

    subPaint() {
      const items = this.sub.querySelectorAll('.menu__item');
      items.forEach((b, i) => { b.tabIndex = i === this.subFocus ? 0 : -1; });
    }

    closeSub() {
      if (!this.sub) return;
      const box = this.el.querySelector('[aria-haspopup="menu"]');
      if (box) box.setAttribute('aria-expanded', 'false');
      this.sub.remove();
      this.sub = null;
      this.subRows = null;
      this.host.placed && this.host.placed(); // the box shrinks back to the menu (#189)
    }

    // ---- placement ---------------------------------------------------------------------
    // At the pointer (work-area coordinates), but kept on screen: flip to the left of it if the menu
    // would cross the right edge, and nudge up if it would cross the bottom. The menu is fixed
    // inside the moved root, so left/top are work-area coordinates and the work area's size is the
    // screen edge; the window's own size has nothing to do with it (#189).
    place(x, y) {
      const a = this.area();
      const w = this.el.offsetWidth, h = this.el.offsetHeight;
      const margin = 4;
      const left = x + w + margin > a.width ? Math.max(margin, x - w) : x;
      const top = y + h + margin > a.height ? Math.max(margin, a.height - h - margin) : y;
      this.el.style.left = `${Math.round(left)}px`;
      this.el.style.top = `${Math.round(top)}px`;
    }
  }

  window.T3Menu = Menu;
})();
