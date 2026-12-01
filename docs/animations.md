# Animations and sheet rows

A Petdex/Codex pet sheet has nine rows (frames 192x208, 8 columns). The mapping from what the pet is doing to a row is one table, `ROW_FOR` in `src/shared/pet-rows.js`. Change a line there to change what an animation looks like. `test/pet-rows.test.js` fails if a built-in animation has no entry.

The row meanings follow the Codex hatch-pet contract.

| Row | Name | Meant for |
|---|---|---|
| 0 | idle | Calm, subtle breathing or blink |
| 1 | running-right | Directional drag movement |
| 2 | running-left | Directional drag movement |
| 3 | waving | Greeting |
| 4 | jumping | Vertical motion |
| 5 | failed | Failure |
| 6 | waiting | Needs approval, help or input |
| 7 | running | Active task work, thinking (not literal running) |
| 8 | review | Focus pose: lean, blink, head tilt |

Sheets with 11 rows (v2) have two more. They are not animations: they are 16 look directions, used as the pet's gaze and never as a state (see `docs/pets.md`).

## What plays when

| Pet is... | Animation | Row |
|---|---|---|
| Idle, asleep, just landed | idle, sleep, land | idle |
| T3 is working | working | running |
| T3 needs you | waiting | waiting |
| T3 run failed | error | failed |
| T3 run done | done | waving |
| Petted, woken | petted, wake | waving |
| Following the cursor | walk, run | running-right or running-left, by direction |
| Dragged, falling | picked, fall | jumping |
| Hurt, dizzy, knocked out | hurt, dizzy, ouch | failed |

Decisions to revisit:
- **Done** uses `waving` because the contract has no "done" row. `review` is the alternative.
- **Hurt, dizzy, knocked out** use `failed` for now. A dedicated animation would need an optional extra row or a `pet.json` field; not built yet.
- **Gravity off** (free 2D floating, issue #37) uses the same table. See below.

## Gravity on and off (#37)

Settings > Pet has a Gravity switch, off by default for new installs (#140). A `settings.json` that already has a `gravity` value keeps it; a file with no `gravity` key means off.

- **On** is the behaviour above: the pet walks along the bottom of the window, falls if it is put in the air, and can be hurt by a hard landing or a wall.
- **Off** is free 2D floating. The pet drifts slowly across the window and bobs up and down, in a middle band clear of the edges and the floor, so it never falls, lands or gets hurt. It uses the same rows as gravity on (idle, working, waiting, walking, and so on), so Pip and any Petdex pet look the same in both modes. Gaze still works: the floating pet looks at the pointer when it is idle. Dragging still works and lets the pet go back to floating; the pill, cards and sleeping work as before.
- The pure motion (target point and bob) is in `src/shared/float.js`; the controller switches mode in `setGravity` and the float branch of `update`. Changing the setting applies at once, without a restart.
- Following the cursor needs gravity (#108): the float branch returns before the ground branch, so a floating pet never walks to the pointer. Settings grey the Follow switch with a "Needs gravity." hint while gravity is off, and the right-click menu leaves out Pause/Resume following (and adds its own Gravity toggle). Turning gravity back on restores the saved follow choice; it is never cleared.

## Timing

For a sheet pet, nothing about timing is hard-coded per animation.

- **One-shot animations** (hurt, dizzy and ouch, petted, wake, land) play the pet's own row once, from the first frame to the last. They last `frames in the row / fps`, so two pets with different row lengths take different times. Hurt, dizzy and ouch all use `failed`, so a drop plays that row once in total.
- **Looping animations** (idle, sleep, working, waiting, error, walking) loop until the state changes; the stationary ones pause between plays (see Animation pause). Dragging and falling last as long as the motion does.
- **Animation pause** (#118, #139). Every animation has a kind in `ANIM_KIND` (`src/shared/pet-rows.js`). The stationary loops (idle, sleep, working, waiting and error, kind `idle`) play their row once, rest on frame 0 (or the gaze frame, when the pet is looking at the pointer) for the animation pause, then repeat. The pause comes only between plays, never before the first one. Movement (walk, run, picked, fall) loops with no pause, and bounded reactions (land, petted, wake, hurt, dizzy, ouch, done) are unchanged. While resting there is no hop and no 60 fps redraw. The pause is Settings > Pet > **Animation pause**, 0 s to 10 s in 0.5 s steps, 2.5 s by default; 0 s loops with no pause. The saved key is still `idleDelayMs`. It works at any frame rate, including the per-pet override.
- **Size** (#142). Settings > Pet has a Size slider, 50% to 200% in 25% steps, saved as `petScale` (0.5 to 2, 1 by default; `src/shared/pet-scale.js`) and applied live. The drawing, hit box, ground shadow, gaze radius, walking speed and gravity all follow it, and the pill, cards and follow-up bar are placed against the scaled box. They are not resized. At 100% the pet is scaled smoothly as before; at any other size it is drawn nearest-neighbour (`image-rendering: pixelated`), so in-between sizes show uneven pixels. A size change keeps the pet on its feet and inside the display.
- **Playback speed** is 8 frames per second unless the pet says otherwise. A pet can add an optional `fps` to `pet.json`. This is a t3-pet extension: Petdex does not define it, and other apps ignore it.

```json
{ "fps": 12 }
{ "fps": { "running": 12, "idle": 6 } }
```

A number applies to every row. An object names rows (`idle`, `running-right`, `running-left`, `waving`, `jumping`, `failed`, `waiting`, `running`, `review`); the others use 8. Values must be from 1 to 60. Anything else is ignored with a line in the log.

Pip, the built-in pet, sets its own speeds in its `pet.json`. The rules live in `src/shared/sheet-timing.js`.

Settings > Pet includes a **Frame rate** slider (1 to 30 fps) that overrides playback speed per pet (#117). Built-in Pip and installed pets each store their own frame rate; clicking the reset button restores the pet's default frame rate. The rate is saved under the pet's display name from `pet.json` (Pip uses `:builtin`), not its folder name, so it survives a folder rename or a reinstall, and a pet loaded with `T3PET_PET` from a path has its own. Two installed pets with the same name share one rate. Rates saved under a folder name before #130 move to the pet's name the next time the pet list is read; keys for pets that are not installed are kept.
