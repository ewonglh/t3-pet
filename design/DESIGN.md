# T3 Pet overlay: design notes

Files: `tokens.css` (all colours, radii, blur, spacing, motion), `pet.css` (pet, pill, card, stack), `pet-ui.html` (states, card anatomy, live stack demo), `settings.html`. Plain HTML/CSS/vanilla JS, no build step, no network at runtime. Screenshots (`pet-ui-*.png`, `settings-*.png`, `context-menu.png`) are local only: they are git-ignored and not part of the committed design.

## Direction

One idea: the pet is the anchor and everything else hangs off it. The pet never moves when the pill or cards appear; the pill sits directly under it, the stack under the pill. The memorable part is the stack (depth by offset, scale and fade). Everything else is T3's own quiet look, so the pet feels like part of T3 rather than a skin.

## Token source

Light and dark only (plus Match system). Colours come from T3's built-in palettes, `packages/shared/src/themePalettes.ts` in `pingdotgg/t3code` (`T3_CODE_LIGHT_THEME_COLORS`, `T3_CODE_DARK_THEME_COLORS`), read-only via `gh api` on 24/11/2026. Imported and custom T3 themes are out of scope.

| Token | Source |
|---|---|
| `--background` | palette `canvas` (#fcfcfc light, #0a0a0a dark) |
| `--foreground` | palette `text` |
| `--card`, `--popover` | palette `surface`, `surfaceOverlay` (#ffffff light, #111111 dark) |
| `--primary`, `--ring` | palette `accent` (#1b4ed8 light, #346bf1 dark) |
| `--border`, `--input` | palette `border`, `input` |
| `--muted`, `--accent` | palette `muted`, `accentSurface` |
| `--error`, `--error-foreground` | palette `error`, `errorForeground` |
| `--success`, `--success-foreground` | `apps/web/src/index.css` (emerald; the palettes have no success role) |
| Glass blur, opacity, saturation, radius scale, font stack | `apps/web/src/index.css` |
| Card, chip and menu surfaces, shadows, stack and motion numbers | mine, derived from the tokens above |

Two deliberate departures, both for legibility on glass: `--muted-foreground` is zinc-600 (light) and #a3a3a3 (dark) instead of the palette's #71717b and #818181; and `--card-border` is a translucent white or black edge rather than the palette `border`, which is nearly invisible over a wallpaper. The old true-black dark canvas from `index.css` is replaced by the palette's #0a0a0a. `tokens.css` re-derives the glass tokens on any element with `data-theme`, so a light and a dark panel can sit on one page.

## Approximated or my own

- `--radius-card` 12px (T3 xl), `--glass-opacity-card` 88%, shadows and highlights, stack depth steps and durations were tuned by eye.
- Wallpapers are CSS gradients, stand-ins for a desktop. The pet is Pip, the built-in pet: the first idle frame of `assets/pets/pip/spritesheet.png`, original work for this repo (MIT). Sprout, Ember and Pebble in settings are Pip with CSS filters, for layout only.
- The pill follows the theme. Bell becomes a chevron when expanded, so the badge is replaced by the "2 / 4" indicator.

## Behaviour


- Placement (decided in #10, revised in #48): the pill and stack sit under the pet when there is room and above it otherwise. The pill sits next to the pet and the stack grows beyond it, with the cards behind peeking away from the pill (upwards when above the pet). With gravity on the pet stands on the bottom edge, so in practice they sit above. The side is picked using the expanded height, so expanding never flips it. While they are open the pet stops following the cursor. While the pet is carried (#60) the stack folds to the pill, which follows the pet and stays on screen at the edges, and comes back as it was on the release; its buttons take no clicks until then. The speech bubble is gone (#48): while a thread runs or a card is unread, the pill stays up at rest and its bell is the status light (amber alert for waiting on you, spinner for working). A live card leads the stack when it is open. **Open or closed is the user's choice and survives hover (#101):** leaving folds a hovered pill away after 350 ms, but an open stack stays open and a closed one never opens on a hover; only the bell toggles it. **An important update opens it on its own**: a thread that newly completes, fails or starts waiting on you opens the stack with its card at the front; a working thread does not, and neither does the start-up replay. The mockups show the "under" case. The card arrows and "n / total" live in two chips on the deck's edge, never in the pill (#61), so opening the stack does not move the pill's buttons.
- Until the settings window exists (v0.4.0), the gear opens the tray menu. With no completed threads, the expanded stack shows "No completed threads yet" in a pill (not in the mockups).
- Cards: completed (green tick) or failed (red). Front card shows the dismiss badge (top-left, as in the reference) on hover or focus; the time stays (#136). The whole card opens the thread (`t3code://threads/<environmentId>/<threadId>`, ids URL-encoded).
- Stack: front card plus up to three behind, 7px apart (deck, not fan). Down moves to older cards, Up back. A card already passed lifts away; clicking a peeking card brings it forward. The indicator is two chips on the deck's edge (the arrow hints, also clickable) with "n / total" between them (#61). Keys follow a focus-on-hover model: while the pointer is over the open stack, Up and Down step through cards; on leave they stop. A "keys active" cue shows when this is live: the chips take an accent halo, a dot appears beside them and the count turns accent (`data-keys="on"`). Keybinds are read from one `KEYS` object, which settings overwrites.
- Settings is its own window with a title bar and window controls. Navigation is a left sidebar with a search field on top: General, Pet, Cards, Keyboard, Connection, About (About at the bottom), each with a Lucide icon; a vertical tab list (Up, Down, Home, End). General: launch at login, theme (Match system, Light or Dark). Pet: picker (radio group, arrow keys), follow the pointer (greyed with a "Needs gravity." hint while gravity is off, #108), display, gravity, hover radius with live preview. Cards: check interval (1 s, 5 s or 30 s; default 1 s), open chats in (read-only note), failed runs, provider and project, stack size, auto-remove. Keyboard: four rebindable keys with a capture field (Esc cancels, conflicts refused, reset arrow). Connection: pairing state, token, capabilities while connected. About: version, pet format, icon licence.

## Motion

Decided in #49, built in `src/renderer/shell.css`, `design/pet.css` and the token durations. Tokens: `--dur-move` 240ms, `--dur-fade` 160ms, `--dur-fast` 120ms, `--ease-out` `cubic-bezier(.2,.8,.2,1)`, `--ease-in` `cubic-bezier(.4,0,1,1)` (added in #150: hiding needed an ease-in and none of the existing ones fitted). Only `transform` and `opacity` are animated, and every transition is a plain CSS transition or animation, so a change halfway through retargets from wherever it is rather than jumping to the end (interruptible).

What moves:

- **Cards:** the existing behaviour. Enter from 10px above at 98%, exit fades and lifts 6px, shuffle is the same transition as a depth change.
- **Deck (the cards, with the edge chips beside them) (#49, reworked in #102):** one row that fades in and lifts in. Open: `opacity` 0 to 1 over `--dur-fade` and a lifted `transform` (6px, away from the pill via `--stack-dir`, and 99% scale) to none over `--dur-move` with `--ease-out`. Close: the reverse, quicker (`--dur-fade` for both, `--ease-in`). It uses the same `data-phase` as the pill and the bar (`gone`, `in`, `out`; see "Who takes the pointer" below), not an entry keyframe plus `display` with `allow-discrete` as in #49: a keyframe restarts from zero when the stack is reopened mid-close, and now the transition simply retargets from where the deck is. A closing deck takes no pointer from the moment it starts to close (it is `inert`, and the shell's hit box shrinks to the pill, `hitBox`), and the shell is placed again once it has left the layout.
- **Pill show and hide (#150, replaces the instant show of #49):** `--dur-fade` (160ms) both ways, `--ease-out` in and `--ease-in` out. The pill fades and scales between 92% and 100% from the edge nearest the pet (its top below the pet, its bottom above it), with `transform` and `opacity` only. The scale is small on purpose: the buttons move about 6px at the pill's edges, so the pointer is still on the button it was aimed at. The pill is in a wrapper (`.t3-shell__pill`) because the pill's own `transform` is its sideways placement, written each frame.
- **Who takes the pointer (#150):** an element that is hiding takes none, from the moment it starts to hide, so click-through is never blocked by something that is only fading out; an element that is showing takes it from the first frame. The rule is `takesPointer` in `src/shared/presence.js` (tested in `test/presence.test.js`): each fading element is in one of three phases, `gone` (`display: none`), `in` (wanted: the only phase that takes the pointer) or `out` (fading: painted and laid out, takes none, also `inert`). `src/renderer/presence.js` writes the phase as `data-phase`, CSS keys the transitions on it, and the window's click-through (`setClickable`) reads the same rule, so the two never disagree. The shell stays laid out and placed each frame through the fade, so a fading pill still follows the pet.
- **Follow-up bar open and close (#150):** the same 160ms and eases. The bar slides 8px from the card edge it hangs off (up towards the card for a bar below it, down for one above it, `--bar-dir`) with a 97% scale, and fades. Focus is not part of the animation: `reply-focus` fires, the input blurs and the window is given back at the moment of the click, as before; only the visuals take 160ms. The window's click-through is asked again at that moment (`Shell.recheck`), because the cursor poll only reports a change and a pointer parked on the bar would otherwise keep the window clickable until it next moved. A fading bar is still in the layout, so the shell's hit box is trimmed back to the cards' box on its side (`hitRect`): the strip it leaves takes no pointer either. The shell is placed again when the bar enters and when it leaves the layout, because above the pet the shell's top moves with its height; without that the pill and cards would sit 19px low until the next pet frame.
- **Reversing (#150):** pointing at the pet again, or reopening the bar, mid-fade goes back to `in` without resetting anything. The element was never `display: none`, so the CSS transition retargets from the current opacity and scale (and runs shortened for the distance left). Only an element coming from `gone` is drawn once in its `out` look and flushed first, so its transition has a start state.
- **Status dot hand-over (#150):** the dot leaves in `--dur-fast` when the pill comes up, and arrives after a `--dur-fast` delay over `--dur-fade` when the pill goes, so the two are never both solid. A breathing (working) dot takes the delay with its own `dot-in` animation first, because an animation on `opacity` overrides a transition.
- **Bell status icon:** cross-fades. The bell holds two stacked icons; a status change puts the new glyph on the hidden one, brings it forward and sends the other back, both over `--dur-fade`. The working spinner is the only animated one (`card-spin`).
- **Badge:** scales in from 60% and fades, and fades out, the same entry-animation/exit-transition pair as the deck. A count change while it is up replays a small 1.18 scale pop (`badge-pop`).
- **Side flip:** instant. The pill and deck snap to the other side of the pet when there is no room; the placement already picks the side on the expanded height, so a flip cannot happen *because* of a transition, only when the pet itself moves. Animating a flip would need a crossfade or a height change that fights the per-frame placement.

**Following the pet each frame.** `Shell.place()` writes the shell's `transform` every frame while it shows or is fading out, so the shell is never animated by `left`/`top`; only its children's `transform` and `opacity` move. That is why placement and pointer hit-testing keep working mid-transition: the outer transform is still written each frame, and the fading deck is inside it.

Reduced motion (OS setting, or `data-motion="reduce"` on the root): movement durations go to 0ms and only 120ms fades remain. The deck still fades but does not lift or scale; the bell still cross-fades (a fade); the badge still fades (its scale-in and pop are dropped); the pill and the follow-up bar only fade (120ms, no scale and no slide, nothing moves); the status dot waits for the pill to be gone and then appears at once; the side flip is unchanged (instant).

**Scrolling through the cards (#102):** already animated by #49 (the cards' `data-d` depth drives `transform` and `opacity` transitions: Up and Down, the chips, the wheel and a click on a peeking card all go through `go`), and kept as it was. A second step in the middle of the first retargets each card from where it is (sampled: no frame-to-frame jump above 0.06 opacity or 1.8px). Nothing needed changing.

**Swipe (#102):** the drag, the snap-back and the exit were already animated (#58, below). The one gap was a card grabbed again while it is still springing back: it jumped to 0 and followed from there. It now starts from its on-screen offset (`visualX` in `cards.js`, read before the transition is switched off), and the dismiss threshold counts that offset too. Reduced motion is unchanged: no slide, the card fades.

Not animated, by choice: the empty note replacing the stack (it is inside the deck, so it enters with it), and the reading of a new card (its own enter/leave animation already covers it).

### Swipe to dismiss (#58)

Dragging the front card sideways dismisses it, the same as its x. The card follows the pointer with a little resistance past the threshold; a short drag springs back.

- **Threshold: 96px** (`SWIPE_DISMISS_PX` in `src/shared/card-view.js`, a quarter of the 384px card), or a flick faster than **0.6px/ms** (`SWIPE_FLICK_PX_PER_MS`) the way it travelled and moved at least **48px** (`SWIPE_FLICK_MIN_PX`, so a twitch cannot dismiss). The card turns "armed" (dims to 0.82) once past the distance.
- A press only becomes a swipe after 6px of sideways travel (`SWIPE_AXIS_PX`); more vertical than sideways travel (14px, `SWIPE_Y_SLOP`) cancels it, so a shaky click still opens the card.
- Only the front card, and never a live one (it has no x and goes by itself). The x stays the non-gesture path; the release after a swipe does not also open the card.
- Motion: past the threshold, the card slides fully off the way it was thrown (`translateX` 120% with a 4° tilt) with `--dur-move`/`--ease-out`, then is removed; under it, a spring-back over `--dur-move`. It uses `transform` only. Reduced motion: no slide, the card just fades (the normal leave).
- **Right settles when paired (#252, native app).** Connected, a swipe to the right settles the thread and a 28px round check shows in the strip the card uncovers: muted on the popover colour from 32px, solid primary with a white check from the 96px threshold. Left, and right while not connected, stay a local dismiss with no icon.
- **Snooze (#253, native app).** Connected, the front finished card has a neutral 28px round alarm clock before Reply. It opens the menu surface, flush with the card's right edge and clear of the card, with three rows: For 1 hour, Until tomorrow (hint 09:00), Until I wake it. Same keys and outside click as the right-click menu.
- A drag on the card never moves the pet (the press is inside the shell, which the pet's pick-up ignores), and a drag on the pet never moves a card (it starts away from the shell). While a card is dragged the shell keeps the window clickable and does not close, so the release still lands.

## Accessibility

Contrast, computed for the worst plausible case (88% card or pill over a mid-tone wallpaper): light title and pill icons 16:1, light snippet 7.1:1 (zinc-500 would be 4.5:1), dark title and pill icons 15:1, dark snippet 6.6:1. The pill uses the same foreground and glass as the cards, so it has the same numbers. Badge: a circle with no ring, sitting inside the pill's edge. Light: white on emerald-700, 5.5:1 for the number and for the circle against the white pill (emerald-400 would be 1.9:1 there). Dark: dark text on emerald-400, 7.9:1 for the number and 9.8:1 against the dark pill. Status icons use T3's `-foreground` green and red (the plain green is 2.3:1 on a light card). Settings: the sidebar section label under search results uses `--sidebar-muted-foreground` (4.6:1 on the light sidebar). Control edges that carry meaning (switch off track, key-capture border, selected sidebar row) use `--border-strong`, about 3.2:1 to 3.8:1 against their surroundings, instead of the faint palette borders (about 1.0 to 1.7:1). The destructive button (#209, "Remove" in the pet dialog) is filled with `--error-fill`, the palette error mixed 80% with black: white text on it is 5.59:1 in light and 5.21:1 in dark, where the bare `--error` is 3.81:1 and 3.53:1. Its hover darkens the same fill (6.80:1 and 6.36:1).

Checked for #15 against the extremes the glass lets through (the 88% surface composited over a pure-white and a pure-black wallpaper, and a dense checker as a busy stand-in). Body text clears 4.5:1 and status icons clear 3:1 everywhere, except one. In dark, the palette accent (`--primary`, #346bf1) as *text* or a *thin ring* is only 2.9:1 on dark glass over a bright wallpaper, so the keys-active "n / total" count and the focus ring use a new `--accent-glass` (#6a9bff), which is 5.0:1 there and 8.3:1 over a dark wallpaper. In light, `--accent-glass` is the palette accent, already 5.1:1 on the black glass. The menu is styled from the same card tokens, so it inherits these numbers.

Focus: every control shows a two-tone ring (background gap, then the accent), and the same ring inside the pill (it follows the theme). Never colour-only: status has an icon and an accessible name ("Completed", "Failed"). The card's status is a visually hidden word inside the card's button, so a screen reader reads "Completed. <title> <snippet>" instead of only the position ("2 / 4"). Keyboard: Tab reaches the pill, the front card and its dismiss button; Up/Down (rebindable) browse; Enter opens; Delete dismisses. The right-click menu is a real `menu` with roving focus (see the menu section below). Back cards are `aria-hidden` and untabbable. The "n / total" count is a polite live region with the thread title and status. Pet picker and polling choice are radio groups with arrow keys; toggles are `role="switch"`. The overlay window is non-focusable in normal use, so the card keys are hover-scoped global shortcuts (`docs/keyboard.md`); the menu takes focus only while it is open, from the click that opens it.

Round card buttons (#136): Stop, Reply, dismiss, the browse chips and the follow-up bar's Send and close are one shared style, `.round-btn` in `design/pet.css` (24px, `--round-btn-size`, a 12px Lucide icon). Hover adds the pill buttons' `--pill-hover` tint on top of the surface; no border change, no outline, no red on Stop. The focus ring shows on `:focus-visible` only.

Follow-up bar (#137): a pill the width of the card and 36px tall (`--reply-bar-height`), on the outer side of the front card (below it when the stack is below the pet, above it when above; `replyBarEdge` in `src/shared/overlay-shell.js`). It overlaps the cards peeking out behind the front one, so it sits 4px from the card. The text input, then a round Send and a round close (the shared `.round-btn`). A refused send shows its message in red inside the bar, and the bar gets a red inset ring. The input shows the focus ring on the whole bar.

## Open questions

1. Overlay focus: the focus-on-hover model needs the overlay window to become focusable while the pointer is over the stack and to release focus on leave. Check this does not steal typing focus from T3 mid-sentence (consider only taking focus after a short hover delay).
2. Compose state (input pill from the reference) is not designed here.
3. How the pet learns T3's light or dark choice when set to Match T3 is open; "Match system" is drawn, since that needs no link to T3.
4. The "Switch pet" submenu is not drawn; it would reuse the menu styles.

## What changed in revision 2

Small tweaks only; structure, glass look and T3 tokens are unchanged.
- Tighter deck: 7px offset per layer, scale step 0.02, opacity step 0.22, shuffle travel 10px, three layers behind the front card (four in all). Tokens: `--stack-step-y`, `--stack-step-scale`, `--stack-step-fade`, `--stack-travel`.
- Voice button removed. The compose button is now "Open T3 Code" (Lucide external-link). Pill is now open + bell (expanded: open + chevron).
- Cards show a quiet second line: provider (Claude or Codex), then project name; failed cards lead it with "Failed" in red. Toggle in settings ("Show provider and project").
- Differences from the reference: 1.75px icon strokes, 12px card radius (T3 xl), 38px pill, 13px title with 12.5px snippet and 11px meta and time, 14px card padding.
- The pill was dark in both themes in this revision; part 2 below supersedes that, and it now follows the theme.

### Revision 2, part 2 (direction from the user)
- Settings is a real window (title bar, controls) with section navigation and six panes (the sidebar moved to the left in revision 3); the settings content was regrouped into them. A gear in the pill opens it.
- Right-click menu on the pet or pill, in light and dark, built from the card tokens. This was the revision 2 list (it also had Go to sleep / Wake); revision 3 below has the current 7 items. One row shows the keyboard-focus state (inset ring). The menu is keyboard operable (Up, Down, Enter).
- Pill now follows the theme (answers the earlier open question about a dark pill). Its tokens derive from the card tokens, and the badge ring and dismiss badge follow the theme too.
- Expand and collapse is kept as in the first version (scaled-back direction): the bell shows the unread count; clicking it swaps it for a chevron that collapses the stack, and the count moves to the n / total control. A gear sits beside it.
- Themes: light and dark plus Match system; custom and imported theme wording removed. Colours now come from T3's built-in palettes (table above).
- Focus-on-hover keyboard model with a "keys active" cue on the n / total control.

## What changed in revision 3

- Context menu: "Hide for 1 hour" and "Go to sleep" removed (7 items now: Open T3 Code, Mark all read, Pet it, Pause pet / Resume, Switch pet, Settings, Quit). The pet already falls asleep by itself after 30 seconds of inactivity, so Pause is the only switch.
  - #108 adds a **Gravity** toggle (on or off; its label says which way pressing it goes, "Turn gravity off" / "Turn gravity on"). Following needs gravity, so **Pause following** is shown only while gravity is on; it appears or disappears at once when gravity changes, from the menu or from Settings. So the menu is 7 items with gravity on and 6 with it off.
- Check interval: the "Live" option and all wording about live or push updates are gone. The control offers 1 s, 5 s and 30 s, default 1 s. Helper text describes only how soon cards appear.
- Settings navigation moved to the left, matching T3's own settings sidebar (read from `apps/web/src/components/settings/SettingsSidebarNav.tsx` and `components/ui/sidebar.tsx` in `pingdotgg/t3code`, read-only, 24/11/2026).
  - Matched: 240px sidebar with a right border; 8px padding; 32px rows with 8px icon gap and 16px icons in the muted icon colour; selected row uses the `sidebarRowSelected` fill and medium weight with the icon turning to the foreground colour; hover uses `sidebarRowHover`; pressed uses `sidebarRowActive`; inset 2px focus ring; search field is a 32px row with a search icon, "Search" placeholder, a "/" key hint that becomes a clear (x) button while typing; results replace the section list as a listbox with icon, title and section name (40px minimum row); empty state is centred small muted text; `/` focuses the search, Up, Down, Enter and Esc work inside it.
  - Tokens: the eight `sidebar*` roles from T3's palettes (`sidebar`, `sidebarForeground`, `sidebarMutedForeground`, `sidebarRowHover`, `sidebarRowActive`, `sidebarRowSelected`, `sidebarBorder`, plus the icon colour, which T3 sets to the muted foreground).
  - Not matched: T3's collapsed icon rail below the `md` breakpoint (this window becomes a top strip when narrow); its section group headings; its account footer.
  - Mine: matched text is marked, and opening a result shows the section with the row outlined in the primary colour. Empty state reads "No settings match".
- Screenshots added: `settings-search-light.png` (query "card", second result opened, row highlighted) and `settings-search-empty-dark.png`. `context-menu.png` is re-captured for the 7-item menu.

### Revision 3 review fixes
- Card text is never parsed as HTML: cards are built with `createElement`, `textContent` and `setAttribute` (a title containing a quote cannot break the dismiss button's `aria-label`). Safe to lift into the Electron renderer.
- Focus follows the front card: when focus is inside the stack, Down, Up and Delete move it to the new front card, so Enter always acts on the visible card. With only the pointer over the stack, Enter opens the front card.
- Settings search highlighting uses one combined pattern over the raw text, with each piece escaped, so queries such as "show a", "pet a" and "ar" cannot break the markup.
- The check-interval and theme controls are radio groups with a single Tab stop and arrow-key selection, sharing one helper with the pet picker.
- Pet tiles use `span`s inside their buttons (valid HTML). Leftover unused icon, comments and a no-op loop removed.

## Keyboard: test commands

The bottom of the Keyboard section has a **Test commands** group: a switch (off by default) and one rebindable shortcut per command that forces a status (live, idle, working, waiting, done, error). The shortcut buttons are disabled while the switch is off. These are global shortcuts meant for trying the pet without a live T3 task, so they are opt-in and kept apart from the card keys. See issue #17.


## Badge (revised in #10)

The count badge is a circle (a capsule for two or more digits) with no ring, replacing the earlier rounded square with a ring in the pill colour. It sits just inside the pill's edge, so the pill is its only background, and its colour changes with the theme to keep contrast without an outline: white on emerald-700 in light, dark on emerald-400 in dark.

## Stack navigation (revised in #11, again in #61)

The separate "n / total" pill under the deck is gone. Revision 2 of #11 brought the card arrows and "n / total" into the right end of the action pill once the bell was pressed; that made the pill widen from 118px to 227px, so it re-centred and the bell slid 54px to the left. #61 moves them out again into two small round **chips on the deck's edge** (the owner's choice), and the pill is untouched, so the bell is at the same screen position with the stack open and closed. See `design/pill-nav.html` for the three options compared.

- The chips are a group of two 22px buttons with "n / total" between them, hanging just outside the deck's right edge, vertically centred on the front card (`src/renderer/shell.css` sets the position; `design/pet.css` draws them). Chip, 4px gap, count, 4px gap, chip come to the card's 64px exactly, so they sit flush with the card. They follow the front card in both directions: below the pet they centre on the deck's top card, above it on the deck's bottom card.
- **They flip to the left edge when the right has no room** (`chipSide` in `src/shared/overlay-shell.js`). The group is positioned outside the shell's box, so it never widens the shell or shifts the deck; only its side changes near a screen edge. When neither side has the full room, the roomier side wins.
- They show only with two or more cards. Because they sit inside the front card's height, they add nothing to `reserveHeight`: the expanded shell stays 127px tall, and the side is still chosen on the tallest case so it never flips.
- **The pill is placed on its own, not centred in the shell** (`pillShift` in `src/shared/overlay-shell.js`). The shell is as wide as its widest row, and near a screen edge the shell box is clamped; a pill merely centred in it would still slide when the deck grew. The pill is instead placed where its closed-state placement puts it and nudged by that difference. The nudge keeps it inside the shell's box, so the shell's hit test still covers it.
- A disabled chip fades to 35%. `--accent-glass` (not `--ring`) for the keys-active cue (a 2px halo on each chip, the dot beside the group, and the count in accent): the chips sit on glass over any wallpaper, where the palette accent fails 3:1 in dark. The chips are a `role="group"` with "Previous card" and "Next card" names, and the count is a polite live region with the card's title and status.
