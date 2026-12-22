# Keyboard on the overlay

How Up/Down/Enter/Delete reach the card stack while the pointer is over the pet, pill or cards (#12, #13, #59). The overlay window is transparent, always on top and click-through (`setIgnoreMouseEvents`), and it is created `focusable: false`; it never takes the keyboard, so keys cannot be delivered to it the way they are to a normal window.

## Decision (29/11/2026): keys are global shortcuts that exist only while hovering

The owner's first call was focus on hover: while the pointer is over the stack the overlay would take keyboard focus and hand it back on leave. The spike shows that does not work on Windows, so the model changed to a hover-scoped hotkey model:

- When the pointer is over the open stack (pet, pill or cards — not the bare pill), the main process registers Up, Down, Enter and Delete as **global shortcuts**. They are unregistered the moment the pointer leaves. So the keys exist only over the overlay, and every other app keeps them the rest of the time.
- The main process forwards the action to the renderer (`send('key', action)`); the renderer acts on the front card. The keys act on what the pointer sees, like the front card's body and its x.
- A key name that another app already holds globally cannot be registered; that one key is skipped and logged, and the rest still work. Rebinding and conflict handling arrive with the settings window (#17).
- The keys are one object, `src/shared/keymap.js` (`DEFAULT_KEYS`), with a pure `actionFor` lookup the tests call. No key name appears in an event handler; the renderer only ever sees an action name.

## Why not focus on hover (what the spike found)

Tested on Windows 11 26100, Electron 44, a throwaway transparent always-on-top click-through window and a second app ("other") holding focus, with real input-queue mouse moves. Findings, all reproducible:

1. **Programmatic focus does not reach the keyboard.** `win.setFocusable(true)` then `win.focus()` makes Electron report `isFocused: true` and fire the `focus` event, but Windows' real foreground window does not move to the overlay. Keys typed at the cursor still go to the other app. This is Windows' foreground-lock rule: a process may only call `SetForegroundWindow` if it received the last input event. Move or type in another app, and the overlay is not allowed to steal foreground. `app.focus({ steal: true })`, `win.moveTop()`, re-showing the window and `blur()`-then-`focus()` all fail the same way when the pointer only *hovered* in.
2. **A click does take focus**, because the click is an input event to the overlay. That is exactly why `lendForeground` in `src/main.js` works for opening a thread: it focuses during a real click. It is not something a pointer that merely rests over the overlay can rely on.
3. **Returning focus is the easy half.** When the overlay did hold focus (after a click) and it was released with `blur()`, Windows gave focus back to the previous app cleanly. The hard half is taking it without a click, which the foreground lock prevents.
4. **Global shortcuts are reliable.** Registering Up/Down/Enter/Delete on hover worked on every trial; the keys reached the overlay and the other app kept them while the pointer was away. Electron accepts bare key names (`Up`, `Down`, `Enter`, `Delete`); the browser name `ArrowUp` is rejected as an accelerator.

So focus on hover trades a reliable model for one that works only if the user clicks first, and that risks eating a keystroke whenever the pointer happens to rest over the pet. Scoped global shortcuts give the wanted behaviour — keys work over the overlay, do nothing elsewhere — without taking the keyboard from anyone.

Trade-off accepted: while the keys are live they are true global shortcuts, so if the user is typing in T3 Code *and* their pointer is resting on the pet, Up/Down/Enter/Delete go to the cards, not their text. This is the same "live only over the overlay" scope the owner asked for; the pointer has to be over the pet, pill or cards, which is deliberate. If it proves intrusive, the next step is a short dwell before the keys go live, or a click to arm them.

## What the overlay shows

While the keys are live, the deck's edge chips (the arrows and n / total on the front card's edge, #61) take an accent outline, a small dot appears beside them, and the count turns accent (`data-keys="on"` on `.t3-shell`, `src/renderer/shell.css`). The arrows already name their direction, so the cue is about *when* the keys answer, not which key to press. It is a quiet accent halo, and it does not add a tab stop or change the chips' size.

## Keys

| Action | Default | Does |
|---|---|---|
| `prev` | Up | newer card to the front (stops at the newest) |
| `next` | Down | older card to the front (stops at the oldest) |
| `open` | Enter | open the front card's thread, like clicking it |
| `settle` | Delete | dismiss the front card, like its x (local only) |

Up and Down **stop at the ends**; they do not wrap. The arrows and n / total already show when you are at an end (the arrow fades), and stopping matches the click and scroll behaviour, so the keys, the buttons and the wheel all end the same way.

## The right-click menu's keys (#28)

The menu is a different model, and simpler: opening it is a click on the overlay (a right-click on the pet or the shell), so the window may take the keyboard the same way `lendForeground` does — the main process makes the window focusable, focuses it, and hands focus back when the menu closes. No global shortcuts are needed, because the menu only exists while the window holds the keys.

- **Up / Down** move the highlight and **wrap** at the ends, like a native menu; **Home** and **End** jump. The highlighted row is real keyboard focus (roving tabindex), so a screen reader announces it.
- **Enter** (or Space) chooses the highlighted item; **ArrowRight** opens the Switch pet submenu, **ArrowLeft** and **Escape** close just the submenu.
- **Escape** closes the menu, as does a click outside it, choosing an item, or the window losing focus.
- The item ids and the wrap/first-row rules live in `src/shared/menu-model.js`, tested without a DOM; the drawing is `src/renderer/menu.js`, and `src/main/menu.js` maps ids onto the same actions the tray uses.

## Scope

- Keys are live only while the stack is open (`expanded`) *and* the pointer is on the pet, pill or cards. Over the bare pill (stack closed) they do nothing; nothing is on screen to move through.
- Because they are registered only over the stack and released on leave, other windows keep their keys while the pointer is away: the acceptance test for #59.
- Dragging the pet hides the shell and releases the keys.
- `open` and `settle` act on the front card and match clicking it. **Open** opens the front card's thread; on a live card it opens that running thread. **Settle** is the card's x, so it dismisses a completed or failed card. It does nothing to a live card (it has no x and goes away by itself) or to a forced (tray) state with no thread.
- The decision (which action maps to which effect on which kind of card) is one pure function, `keyEffect` in `src/shared/card-view.js`, so it is tested without the deck.

## Not done here

- Rebinding, conflict detection and the Settings > Keyboard pane: #17. The defaults and the lookup they will edit are already in `src/shared/keymap.js`.
- Settling the thread in T3 Code from the keyboard. The settle key dismisses the card locally, like the x; only a swipe to the right settles (#252).
- Opening the snooze menu from the keyboard. Once its button has opened it, Up, Down, Enter and Esc work as in the right-click menu (#253).
- The gaze code (`src/renderer/pet.js`, `src/shared/gaze.js`) is untouched by the card keys. The pill's layout changed in #61 (the arrows moved out to chips on the deck's edge), but its buttons and their hit areas did not.
