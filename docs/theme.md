# Theme

Light, Dark or Match system (decided on #18: no custom or imported T3 themes). Chosen in Settings >
Appearance. It applies to the pill, the cards, the right-click menu and the settings window, all at
once and without a restart.

## Where it lives

- `design/tokens.css` holds both palettes: the `[data-theme="light"]` block and the
  `[data-theme="dark"]` block. Nothing else defines a colour.
- `src/shared/theme.js` is the choice: `auto` (Match system), `light` or `dark`, and `resolve()`,
  which turns the choice plus the OS light/dark flag into `light` or `dark`.
- Saved as `theme` in `settings.json` (see `src/main/settings.js`).
- The main process resolves the choice and sends `light` or `dark` to both windows (`theme` to the
  overlay, `settings:theme` to the settings window). Each renderer sets `data-theme` on `<html>`,
  which re-themes the tokens. The settings window also sets its own window background.
- Match system follows Electron's `nativeTheme`. When Windows switches light or dark,
  `nativeTheme.on('updated')` sends the new theme to both windows.

## Does it follow T3 Code's own light or dark choice?

No. Checked on 29/11/2026: T3 Code's own theme is not in `statev2.sqlite`. None of its 54 tables
has a theme, appearance or preference column, and `orchestration_v2_projection_metadata` only holds
projection checkpoints. Reading T3's config elsewhere (under `~/.t3`) is outside what `AGENTS.md`
allows, so there is no "follow T3 Code" option. Light, Dark and Match system are the only choices,
which is also what #19 and #18 decided.

## Checking it

`test/theme.test.js` covers the choice and the settings round-trip (including a settings file from
before this setting existed, which reads as Match system). The windows were checked in an offscreen
harness: the overlay's `data-theme` and the settings window's `data-theme` both follow the pushed
theme, and the pill and a card take the light and dark surfaces from the tokens.
