# Pets: where to get them and licensing

t3-pet shows Pip, a small robot, by default. It can also show any pet in the Petdex/Codex format. Pip is used when no pet is chosen, and when the chosen pet can't be loaded.

## Getting a pet

1. Install one with the Petdex CLI, or copy a Codex pet folder you already have into one of the folders below. Pets are looked up in `~/.petdex/pets` and `~/.codex/pets` (one folder per pet, with `pet.json` and a `spritesheet.webp` or `.png`).
2. Open the tray menu, then Pet, and choose it. The choice is remembered.

In Settings > Pet you can also pick a pet, search the list by name, and press **Refresh** to rescan `~/.petdex/pets` and `~/.codex/pets` after installing one, without reopening the window.

You can also point `T3PET_PET` at a folder name or a full folder path. See `AGENTS.md`.

## Licensing

- **This repo ships no community pets.** Petdex pets belong to their creators, who set their own terms. Nothing in this repo's MIT licence covers them.
- **Pip is original work for this repo, released under MIT** like the code. It is a Petdex-format pet in `assets/pets/pip/` (`pet.json` and `spritesheet.png`) and has no T3 branding.
- Check a pet's terms with its creator before you redistribute it, put it in a video, or use it commercially.
- If you make your own pet, you choose its licence.

## For contributors

- Never commit third-party pet art. That includes spritesheets, `pet.json` files copied from Petdex, and screenshots or GIFs that show a community pet.
- `.gitignore` blocks `design/assets/`, `design/*.png`, `pets/`, and `spritesheet.webp`, `spritesheet.png`, `*-spritesheet.webp` and `*-spritesheet.png` anywhere in the repo. The one exception is Pip, in `assets/pets/pip/`. If you need a community pet for a mock-up, keep it in `design/assets/`.
- Tests build their own stand-in pet files in a temporary folder and never read community pets. The one real pet they read is Pip.
- A pet you made yourself can be committed only if you wrote its licence next to it and the repo owner has agreed.

## The `fps` extension

`pet.json` may carry an optional `fps` field. It is a t3-pet extension, not part of the Petdex format. See `docs/animations.md`.

## The `gazePath` extension (gaze frames)

A Petdex sheet has nine rows and none of them turn the head. To let the pet look at the cursor, `pet.json` may name a second image with `gazePath`. It is a t3-pet extension, not part of the Petdex format; other apps ignore it, and a pet without it is a plain Petdex pet, drawn exactly as before.

```json
{ "spritesheetPath": "spritesheet.png", "gazePath": "gaze.png" }
```

**The gaze sheet** is one PNG or WebP, 576 by 624 px: nine still frames, each 192 by 208 px (the same frame size as the main sheet), in a 3 by 3 grid. Read row by row:

```
up-left    up        up-right
left       centre    right
down-left  down      down-right
```

Each frame is the pet with the head and eyes turned that way and the body still. `centre` must be the pet's idle pose. The pet shows one frame while it is idle and the cursor is inside the hover radius (a t3-pet behaviour, not part of the image), and picks it from the angle between the sprite and the cursor, with eight directions; `centre` is used when the cursor is almost on top of the sprite.

**Rules and fallbacks**

- The gaze image must be in the pet folder, with the same `.png` or `.webp` rule as the spritesheet.
- A missing, unreadable or wrongly sized gaze image does not stop the pet loading: it is ignored, the pet gets no gaze frames, and the reason goes in the log as a `pet.json` warning.
- `gazePath` is only read when a pet is loaded, not while the Pet menu builds its list.
- The angle-to-frame choice and the layout live in `src/shared/gaze.js`; `src/main/pets.js` validates the image; `test/gaze.test.js` covers both.

Pip ships gaze frames (`assets/pets/pip/gaze.png`) so the behaviour can be seen without another pet.
