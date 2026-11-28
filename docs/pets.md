# Pets: where to get them and licensing

t3-pet shows Pip, a small robot, by default. It can also show any pet in the Petdex/Codex format. Pip is used when no pet is chosen, and when the chosen pet can't be loaded.

## Getting a pet

1. Install one with the Petdex CLI, or copy a Codex pet folder you already have into one of the folders below. Pets are looked up in `~/.petdex/pets` and `~/.codex/pets` (one folder per pet, with `pet.json` and a `spritesheet.webp` or `.png`).
2. Open the tray menu, then Pet, and choose it. The choice is remembered.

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
