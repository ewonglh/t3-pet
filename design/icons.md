# Icons

Set: Lucide (https://lucide.dev), ISC licence, copyright Lucide Contributors (parts derived from Feather, MIT, copyright Cole Bemis). Paths are the exact SVGs from `lucide-static` **1.83.0**, copied in as inline `<symbol>` elements, 24x24 viewBox, `currentColor`. No runtime CDN and no runtime dependency: the package was fetched only to copy the paths, not added to `package.json`. Keep the ISC licence text with the app when these are bundled.

Two deliberate departures from the package:

- **Stroke width 1.75**, not Lucide's default 2 (changed in revision 2). Set in `design/pet.css` and `src/settings/settings.css` on `.icon`; the SVG path data is unchanged.
- Only the paths are copied. The `class`, `xmlns`, `width`, `height`, `fill`, `stroke`, `stroke-width`, `stroke-linecap` and `stroke-linejoin` attributes on Lucide's outer `<svg>` are not needed: the `<symbol>` carries `viewBox`, and the CSS sets fill/stroke. Attribute order on the inner elements is whatever Lucide uses.

The paths were checked against 1.83.0 on 29/11/2026 (a one-off script compared each `<symbol>` with `lucide-static/icons/<name>.svg`). Nine differed from the previously hand-typed paths and were replaced: `settings`, `settings-2`, `circle-check`, `heart`, `pause`, `play`, `arrow-left-right`, `log-out` and `search`. The rest were already exact. Re-run the same comparison when bumping the version.

| Lucide name | Used for | File |
|---|---|---|
| external-link | Open T3 Code | pet-ui.html |
| bell | Unread completions (with count badge) | pet-ui.html |
| chevron-up, chevron-down | Collapse / expand the stack | pet-ui.html |
| circle-check | Completed status | pet-ui.html |
| circle-x | Failed status | pet-ui.html |
| x | Dismiss card; clear search | pet-ui.html |
| arrow-up-right | "Open" affordance | pet-ui.html |
| arrow-up, arrow-down | Deck edge chips: previous and next card | pet-ui.html |
| settings | Settings gear in the pill; menu item | pet-ui.html |
| check-check | Mark all read (menu) | pet-ui.html |
| heart | Pet it (menu) | pet-ui.html |
| pause, play | Pause pet / Resume (menu) | pet-ui.html |
| arrow-left-right | Switch pet (menu) | pet-ui.html |
| chevron-right | Submenu arrow | pet-ui.html |
| log-out | Quit (menu) | pet-ui.html |
| check | Submenu tick (Switch pet) | menu (renderer) |
| settings-2 | General section | settings.html |
| paw-print | Pets section | settings.html |
| layers | Cards section | settings.html |
| keyboard | Keyboard section | settings.html |
| palette | Appearance section | settings.html |
| info | About section; settings notes | settings.html |
| search | Settings search field | settings.html |
| minus, square | Window controls | settings.html |
| rotate-ccw | Reset keybind | settings.html |
| plus | Add a pet folder | settings.html |
| loader-circle | Live card: working (spins; static with reduced motion) | src/renderer/index.html |
| circle-alert | Live card: needs your input | src/renderer/index.html |
| message-square | Live card and completed card: message / Reply (opens the follow-up bar) | src/renderer/index.html |
| list-end | Follow-up bar on the live card: Queue (send when the run ends) | src/renderer/index.html |
| navigation | Follow-up bar on the live card: Steer (send into the run now) | src/renderer/index.html |
