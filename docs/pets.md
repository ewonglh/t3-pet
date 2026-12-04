# Pets: where to get them and licensing

t3-pet shows Pip, a small robot, by default. It can also show any pet in the Petdex/Codex format. Pip is used when no pet is chosen, and when the chosen pet can't be loaded.

## Getting a pet

1. Install one with the Petdex CLI, or copy a Codex pet folder you already have into one of the folders below. Pets are looked up in `~/.petdex/pets` and `~/.codex/pets` (one folder per pet, with `pet.json` and a `spritesheet.webp` or `.png`).
2. Open the tray menu, then Pet, and choose it. The choice is remembered.

In Settings > Pet you can also pick a pet, search the list by name, and press **Refresh** to rescan `~/.petdex/pets` and `~/.codex/pets` after installing one, without reopening the window.

To remove one, press its small cross in the Installed list and confirm. Both Petdex and Codex pets can be removed this way; Pip is built in, so it cannot. The pet's own folder is deleted (nothing else), only after the app has checked that the folder really sits inside the folder it was listed from, so a link that points elsewhere is refused. A Codex pet lives in `~/.codex/pets`, which Codex uses too, so removing one also removes it from Codex; the dialog says so before anything is deleted. If it was the pet in use, the pet switches to Pip and its saved frame rate is cleared.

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

## Petdex v2 sheets: the 16 look directions (rows 9 and 10)

A Petdex v2 sheet is 1536 by 2288 px: the nine rows above, then two more of eight frames each. Those two rows are 16 look directions, the pet's head (or, for a pet that turns its whole body, the body) turning round in 16 steps. A v2 pet with no `gazePath` uses them as its gaze, so it looks at the cursor in 16 directions instead of the eight that a gaze image gives. If `gazePath` is set, that image wins and rows 9 and 10 are ignored. Pip is unchanged: it has a nine-row sheet and its own gaze image. Close to the pet, a v2 pet shows its idle frame (row 0, column 0), as a gaze image's centre frame does.

**The order** (found on 01/12/2026; neither Petdex's docs nor its code say; see Evidence). Count the frames 0 to 15, row 9 first (frames 0 to 7), then row 10 (frames 8 to 15). Frame `i` faces `i x 22.5` degrees clockwise from up, as seen on screen:

```
row 9      0 up    1  2 up-right   3  4 right   5  6 down-right   7
row 10     8 down  9  10 down-left 11 12 left    13 14 up-left     15
```

So the cursor above the pet gives frame 0, to its right frame 4, below it frame 8, to its left frame 12; frame 15 is just left of up, which closes the circle. The mapping from the angle to the frame is `ringFrameForAngle` in `src/shared/gaze.js`, with tests in `test/gaze.test.js`.

**How sure.** High for the direction of travel and the four main directions (frames 0, 4, 8 and 12): five of the eight pets looked at agree, and a sixth agrees on up, right and down. Medium for the in-between frames being evenly spaced: they are 22.5 degrees apart by eye, not by measurement. This is a finding from sample pets, not a published format. If Petdex or OpenAI Codex documents these rows and the order differs, change `RING_*` in `src/shared/gaze.js` and its tests.

**Evidence.** I downloaded ten v2 pets from the Petdex catalogue into a temporary folder and cropped each cell of rows 9 and 10 to read it. Pets: `sakiko-pixel-pet`, `ovsyankin`, `ember-3`, `milk-tea-koala` and `club-penguin-blue` all turn the same way: frame 0 looks up, frame 4 is a right-facing profile, frame 8 looks down (facing the viewer), frame 12 is a left-facing profile, and frames 13 to 15 come back up. `club-penguin-blue` turns its whole body: back to the viewer at frame 0, right side on at 4, front at 8, left side on at 12. `cyborg` matches on up, right and down, but its head does not turn left in the second half of row 10. `chime`, `fizz` and `acorn` have the same art on row 9 and row 10, which is not look directions. The Codex pet format was not found in a search, so this was not checked against it.

**Sheets that are not used.** A v2 sheet is used for gaze only when rows 9 and 10 each have eight painted frames and the two rows are not identical (`hasLookRows` in `src/shared/sheet-grid.js`). Some v2 pets fill those rows with other art; of the ten above, three had two identical rows. A sheet that passes can still hold art that is not look directions, and nothing here can tell.
