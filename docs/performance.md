# Performance: RAM and CPU (spike #127)

Measured on 30/11/2026 on `main` at `891bbf2`, Windows 11, Electron 44.11.6. This is a note and a
decision, not a fix. Each fix below is a separate issue.

## Summary

1. **The default setup burns 30 to 50% of one CPU core, all the time.** With gravity off (the default
   since #140) the pet is always "moving", so the overlay redraws on every display refresh, even when
   the pet is asleep. On a 240 Hz display that is 241 frames a second. Almost all of it is the GPU
   process (about 27%) and the overlay renderer (about 14%). With gravity on, the same pet asleep uses
   about 1%.
2. **Active window mode costs about one more core.** Every poll starts `powershell.exe`, which
   compiles C# with `csc.exe`: 0.66 to 0.71 CPU seconds per poll, 80 polls a minute. A single
   long-lived PowerShell would cost about 1.5% instead.
3. **Memory is not the problem.** About 300 MB private across four processes, whatever the state.
   The settings window adds about 100 MB while open. The status database poll is below 1% either way.

## How to measure

Everything below can be repeated with the scripts in `scripts/`. They start their own t3-pet and never
touch another one, and they never open the real T3 database.

```powershell
# one state: 20 s warm-up, then two 60 s windows
pwsh scripts/measure-resources.ps1 -Name idle
pwsh scripts/measure-resources.ps1 -Name asleep-float -Action keep-asleep
pwsh scripts/measure-resources.ps1 -Name working -Action working
pwsh scripts/measure-resources.ps1 -Name follow -Action move -SettingsJson '{"gravity":true,"follow":true}'
pwsh scripts/measure-resources.ps1 -Name active-window -SettingsJson '{"display":"window"}' -WatchChildren
pwsh scripts/measure-resources.ps1 -Name settings -Action settings

# what a status poll costs (made-up data), and what one Active window poll costs
node scripts/bench-status-poll.mjs --indexed
pwsh scripts/measure-foreground-poll.ps1
```

What `measure-resources.ps1` does:

- Starts `electron.exe` with `--user-data-dir` set to a throwaway folder, `T3_STATE_DB` pointing at a
  file that does not exist (so the poller stays in demo mode and the real database is never opened),
  `ELECTRON_RUN_AS_NODE` removed, and `--inspect=9334`.
- Forces the state through the inspector (`scripts/measure-inject.mjs`) by sending the same IPC
  messages the main process sends (`command: sleep`, `status`, `cursor`), so the tray, the global
  hotkeys and the real mouse are not used. Settings go in the throwaway `settings.json`.
- Finds its processes from the PID tree of the Electron it started. The overlay and settings
  renderers are told apart with `webContents.getOSProcessId()`.
- **CPU** is the change in each process's `TotalProcessorTime` over the window, divided by the wall
  time, as a share of **one logical core** (100 = one core fully busy). This machine has 16, so 44%
  is about 2.8% of the whole machine.
- **RAM** is the working set and private bytes (`Process.WorkingSet64`, `PrivateMemorySize64`),
  averaged over samples every 15 s.
- **Frames** are counted by wrapping `requestAnimationFrame` and `PetController.loop` in the overlay.
- The machine's total CPU load (`\Processor(_Total)\% Processor Time`) is sampled beside each
  window, because other work on the machine moves the numbers.

Things to know before comparing numbers:

- The test machine had a 240 Hz display, a game and an emulator running, and other builds from other
  agents. Machine load during the windows was 24 to 66% (table below). Each state was read twice;
  where the two readings differ a lot, both are shown. Treat the numbers as good to roughly
  plus or minus 10 points of CPU, not to the decimal.
- Working set drifts with Windows trimming memory (the same idle state showed 410 MB in one batch and
  540 MB in another). **Use private bytes to compare memory.**
- The pet window appears on the screen for each run, and the overlay is on top for about 2.5 minutes
  per state.
- Short-lived child processes (the PowerShell polls) are not in the per-process table, because they
  are gone before the next sample. They are measured separately, with a job object that counts every
  process that ever ran in it (`measure-foreground-poll.ps1`).

## Baseline

Default settings unless the row says otherwise: gravity off (the pet floats), display `never`, follow
off, 2.5 s idle pause, 1 s status poll, demo mode (no database). CPU is % of one core, two readings
(run 1 / run 2). "Priv" is private bytes in MB, summed over all processes of the instance.

| State | CPU (run 1 / run 2) | Priv MB | Machine CPU | Frames/s | Where the CPU goes (average of the two runs) |
|---|---|---|---|---|---|
| **Asleep**, nothing running (default, floating) | 28.0 / 39.9 | 297 | 30 / 34 % | 241 | GPU 23, renderer 10.5, main 0.2 |
| **Idle**, 2.5 s pause (default) | 44.4 / 44.3 | 315 | 66 / 54 % | 242 | GPU 27, renderer 16, main 0.9 |
| **Working**, live card shown | 47.7 / 43.0 | 316 | 48 / 57 % | 240 | GPU 28, renderer 15, main 1.9 |
| **Follow cursor** on, pointer moving (gravity on, chasing) | 46.4 / 35.7 | 302 | 40 / 47 % | 241 | GPU 26, renderer 14, main 1.0 |
| **Active window** display mode | 42.7 / 39.8 | 300 | 57 / 47 % | 241 | GPU 26, renderer 13, main 2.6; **PowerShell polls not included (see suspect 1)** |
| *Reference:* pointer moving, floating, follow off | 35.0 / 41.8 | 302 | 37 / 36 % | 241 | GPU 25, renderer 12, main 0.9 |
| *Reference:* idle, **gravity on** (walks the floor) | 1.5 / 4.6 | 296 | 39 / 37 % | 7 | GPU 1.1, renderer 1.1, main 0.9 |
| *Reference:* asleep, **gravity on** | 1.1 / 1.2 | 296 | 30 / 34 % | 2.7 | GPU 0.6, renderer 0.3, main 0.2 |
| *Reference:* settings window open (floating, idle) | 42.6 / 30.6 | 401 | 33 / 36 % | 241 | settings renderer 0 |

Private bytes per process, the same in every state: main about 90 MB, GPU about 105 MB (150 MB with the
settings window open), overlay renderer about 40 MB, network utility process about 65 MB. The settings
renderer is about 48 MB.

The first "asleep" reading I took (floating) was not valid: the real pointer moved and woke the pet,
so the table uses a second run that sends the sleep command again every second (`keep-asleep`). The
frame count is the same awake or asleep, which is the point of suspect 3.

## The suspects

### 1. Active window mode starts a new PowerShell for every poll: confirmed, and it is the most expensive thing in the app

- `src/main/foreground-window.js` runs `execFile('powershell.exe', ['-NoProfile', ..., '-Command', SCRIPT])`.
  `SCRIPT` calls `Add-Type -TypeDefinition`, which in Windows PowerShell 5.1 starts `csc.exe` and
  `cvtres.exe` to compile the C# every time.
- Measured with the main process in Active window mode: **80 and 79 `powershell.exe` children in two
  60 s windows** (one about every 0.75 s). Each started at the 700 ms interval in `syncDisplay`, with no
  guard against one still running.
- Cost of one poll, with a job object around it (12 polls, two readings): **0.714 and 0.658 CPU
  seconds, 0.60 s wall, 4 processes.** At 85 polls a minute that is **94 to 102% of one core**, on top of
  everything in the baseline table. It does not show up in the Electron process table because the
  children exit before they are sampled; the main process itself only rose from 0.9% to 2.6%.
- It also runs while the pet is asleep, since `pollCursor` keeps calling `syncDisplay` every 250 ms
  and the 700 ms gate is the only limit.
- Experiment: one long-lived `powershell.exe` that compiles once and answers every 700 ms for 43 s
  used **0.64 CPU seconds in total, 1.5% of one core** (60 polls answered, 3 processes ever).
- The feature is off by default since #140, so only people who turn it on pay this.

**Fixed in #156.** One long-lived helper now compiles once and answers a line per request
(`src/main/foreground-window.js`, `src/main/foreground-helper.js`), and the poll is skipped while the
pet sleeps and when there is only one display. Re-measured on 03/12/2026, Windows 11, PowerShell 5.1,
with the same job-object accounting:

| | Before: one process a poll (`measure-foreground-poll.ps1`, 6 polls) | After: one helper (`foregroundRect`, 150 requests at 700 ms) | After: 3000 back-to-back requests |
|---|---|---|---|
| CPU a poll | 0.823 s | 7.7 ms | 0.75 ms (marginal, start-up excluded) |
| Constants | 3.8 processes a poll | 5 processes ever, 0 after | same |
| At 85 polls a minute | 118% of one core | 1.1% of one core | 0.1% |
| Answer | about 1 ms | 0.8 ms average, 3.2 ms worst | 0.8 ms average |

The first answer after start-up takes about 0.9 s (the launch and the one compile); the start-up cost
is paid once per visit to the mode, not per poll. The 1.1% figure includes that start-up spread over
150 requests; on a longer visit it tends to the marginal 0.1%. Both agree with the #127 spike's 1.5%.

### 2. The cursor poll in the main process: partly confirmed, not worth fixing

- `pollCursor` runs every 33 ms while awake and every 250 ms while asleep, so it slows down, it does
  not stop. It sends to the renderer only when the pointer moved.
- Main process CPU: about 0.9% awake, 0.1 to 0.2% asleep (all states in the table). Total cost of
  the poll is about 0.7% of one core awake. It is not a reason to change anything.

### 3. `requestAnimationFrame` at full rate: confirmed, and worse than suspected

- It is not 60 fps. `requestAnimationFrame` runs at the display's refresh rate: **241 loops a second
  on this 240 Hz display** (counted by wrapping `PetController.loop`).
- `PetController.moving()` (`src/renderer/pet.js`) returns `true` for the whole of `mode === 'float'`,
  and `schedule()` uses `requestAnimationFrame` whenever `moving()` is true. Gravity is off by default
  (#140), so the default pet is always in float mode and never reaches the slow timer: not when idle,
  not when the idle pause is resting, not when asleep. The bob and the drift are drawn every frame
  even while the pet sleeps.
- Gravity on works as the code comment says: idle 1.5 to 4.6%, asleep 1.1%, with 3 to 7 loops a second.
  So the rest logic is fine; floating bypasses it.
- Chasing the cursor with gravity on is also a full-rate loop: 36 to 46% on this display.
- Experiment (applied at run time only, nothing in `src/` changed): the loop on a timer at a fixed rate.

  | Floating, idle | CPU (run 1 / run 2) | Loops/s |
  |---|---|---|
  | `requestAnimationFrame` (today) | 44.4 / 44.3 | 241 |
  | capped at 60 per second | 15.2 / 15.6 | 59 |
  | capped at 30 per second | 9.4 / 8.8 | 29.5 |

  The GPU process is most of it: 27 to 10 to 5.4%. On a 60 Hz display today's code should land near
  the 60 per second row (not measured: there was no 60 Hz display to try).
- The float motion is slow (a 3.2 s bob, a 24 s drift), so 30 per second should look the same.
  Not checked by eye in this spike.

### 4. Status poll: CPU is small, but on a large database it blocked the main thread (#177)

- The reader is `node:sqlite` in a `worker_threads` Worker off the main thread (log line `reader:
  node:sqlite worker`). Before #177 it ran in the main process (`reader: node:sqlite in Electron`).
- Benchmark of the same three calls a poll makes, on a made-up 30 MB database (300 threads, 3,000
  runs, 30,000 messages), no indexes: 3.4 ms a poll, **0.34% of one core at 1 s**. With indexes 2.5 ms,
  0.25%. A small database: 0.5 ms, 0.05%. The real database's size and indexes are not known (and not
  read), so this is a range.
- In Electron, with a made-up database, gravity on and the pet asleep: main process 0.8% against 0.2%
  with no database, so about **0.6% of one core** for the 1 s poll. 5 s and 30 s would save at most
  0.5 points.
- The CPU was never the problem. On the owner's ~3 GB database one poll took **88 ms mean (p95 144,
  max 192)** in the main process, because every query scans a large table. That mattered because the
  overlay runs `setIgnoreMouseEvents(true, {forward: true})`, which on Windows installs a system-wide
  low-level mouse hook on the main thread: each poll stalled the whole system cursor. Measured
  03/12/2026 with a 30 s idle trace, that was **28 stalls over 50 ms (up to 133 ms) attributed to
  `tickNative`**.
- Two changes fixed it, both in `src/status/`:
  - **A 64 MB page cache** on the reader (`PRAGMA cache_size=-65536`) cut one poll from ~73 ms to
    ~15 ms. It is set in the Worker and in the in-thread fallback.
  - **The Worker** moves the remaining read off the main thread. Over 30 s idle against the real
    database the main thread showed **0 stalls over 50 ms** in two of three runs (one start-up stall
    in the first run), and `tick` (the message post) is **0.6 ms mean**; the read itself runs on the
    Worker's thread. This was a measurement instance, not the packaged app.
- The child-process fallback (`T3PET_SQLITE=child`) is about the same CPU (node 0.55%, main 0.16%) but
  **adds a `node.exe` (26 MB private, 114 MB working set) and a `conhost.exe` (1.4 MB)**. It is now the
  second fallback: used only if the Worker cannot start and the in-thread reader is unavailable.

### 5. The settings window: destroyed on close, costs RAM while open

- `settings-window.js` sets `win = null` on `closed` and builds a new `BrowserWindow` on each open, so
  it is destroyed, not hidden. Confirmed: after the window's close button path the settings renderer
  process was gone from the tree.
- While open: **about +100 MB private** (settings renderer 48 MB, GPU process +47 MB, main +5 MB),
  and 0% CPU.
- One reading 30 s after closing showed about 55 MB more private memory than before it was opened
  (357 MB against 297 to 315 MB), in main, the overlay renderer and the GPU process. That is a single
  run and I could not explain it; it may be Windows or Chromium not having returned memory yet.
  Not confirmed.

### 6. Base64 `data:` URL spritesheets, and Chromium features the overlay does not need: not measured

- Pip's sheet is 41 KB (55 KB as base64), so the default run has nothing to measure. I did not load a
  third-party sheet. By reading the code, a 2 MB sheet is held in main as a `Buffer` and as a base64
  string (about 5 MB together), decoded once in the renderer, and `petTiles()` reads and encodes every
  installed pet's sheet each time the settings window opens (`settings:get`). With 6 pets installed
  (if all were listed) it did not show in the settings window's 48 MB. Worth a measurement with a real large pet before
  changing anything.
- The fixed cost is the processes: GPU about 105 MB and the network utility about 65 MB are 57% of the
  private memory at rest. Electron starts both; I did not try to switch features off.

## Proposed fixes, ranked by gain against effort

| # | Fix | Expected gain (measured where noted) | Effort |
|---|---|---|---|
| 1 | Cap the pet loop: 30 fps for floating, 60 fps for drag, fall and chasing, never the display rate | Idle floating 44% to 9% at 30, 15% at 60 (measured). Follow cursor 36 to 46% to about 15%. Applies to every default user. | S: one change in `schedule()` |
| 2 | Let a floating pet rest: asleep, held (pill open) or hovered switches to the slow timer, and the bob stops | Floating asleep from 28 to 40% towards the gravity-on figure of 1.1% (not yet measured with the change) | S to M: `moving()` and the bob in `render()` |
| 3 | Active window: one long-lived PowerShell that compiles once; skip it while asleep; skip it when there is one display; do not start a poll while one is running | Active window mode from about 100% to about 1.5% of one core (measured). Only affects people who use that mode. **Done, #156: 118% to 1.1%** | M |
| 4 | Re-measure and look at memory: a real 2 MB pet sheet, and the 55 MB left after closing settings | Unknown. Could be 0, could be 50 MB. | S: measurement only |

Do 1 and 2 first. They are small, they apply to every install, and together they take the default
from about 44% to a few percent. Do 3 next, because it is the single largest cost, but it is behind a
setting that is off by default. Leave the status poll, the cursor poll and the poll interval alone.

Decision for the owner: **gravity off as the default (#140) is what made the default expensive.**
Keeping it is fine once fixes 1 and 2 are in; until then, turning gravity on drops the pet from about
44% to about 2% of one core.

## Fix 1 applied: the loop is capped (#154)

`src/shared/loop-rate.js` chooses how often the pet loop wakes, and `schedule()` in `src/renderer/pet.js`
uses a timer at that rate instead of `requestAnimationFrame`: **30 a second floating, 60 a second for
drag, fall, chase, walking and the smooth animations** (hops and squashes), and the slow timer
(the sprite's own fps) at rest, as before. Sprite frame timing and the animation pause are not touched:
only how often the loop wakes changes. `kick()` leaves a pending capped timer alone (it is at most one frame
away), so a pointer event every 33 ms cannot push the loop past its rate.

Measured on 01/12/2026 with `scripts/measure-resources.ps1`, Windows 11, Electron 44.11.6, a 240 Hz display,
two readings per state (run 1 / run 2). "Before" is `main` at `6f0acfe`; "after" is the #154 branch. Both
batches ran on the same quiet machine, one after the other (machine CPU 9 to 31% before, 9 to 24% after).
CPU is % of one core, total over all Electron processes.

| State | Before CPU | Before loops/s | After CPU | After loops/s |
|---|---|---|---|---|
| Idle, floating (default) | 39.0 / 40.9 | 240.6 | **7.5 / 7.0** | 27.0 / 27.5 |
| Asleep, floating | 35.6 / 33.0 | 240.8 | **7.6 / 5.4** | 27.1 / 27.1 |
| Follow cursor on, floating, pointer moving | 35.0 / 37.4 | 240.7 | **6.7 / 6.9** | 21.7 / 21.5 |
| Follow cursor on, gravity on, chasing | 29.2 / 31.2 | 199 / 201 | **13.0 / 14.2** | 59.6 / 59.5 |
| Idle, gravity on (reference) | 0.9 / 1.3 | 2.8 / 2.7 | 1.0 / 0.7 | 2.8 / 2.7 |
| Asleep, gravity on (reference) | 1.0 / 0.8 | 3.5 / 3.5 | 1.4 / 0.7 | 3.5 / 3.4 |

Things to know:

- The loop no longer follows the display. On the 240 Hz display it was 241 a second; it is now 27 floating
  and 59.5 chasing. A floating pet still uses about 7% asleep, because only fix 2 (#155) lets it rest.
- Floating runs at 21 to 27 a second rather than 30 on this machine. A Windows timer can only fire on its own
  tick (about 15.6 ms) unless something asks for finer ones, so a 33 ms wait is sometimes 47 ms. The bob moves
  under half a pixel per loop at that rate, so it is not visible; the 60 a second path (16.7 ms) is not affected.
- The earlier spike's numbers (44% idle floating, 15% at 60, 9% at 30) were taken on a busier machine, so
  compare the before and after columns above, not across the two documents.
- The real pointer is now muted in the measurement (`measure-inject.mjs` `instrument`). On a machine in use it
  moves, wakes the pet and kicks the loop, so the same state read 40 to 150 loops a second between runs.
  Only the `move` action reaches the pet's `pointer()` now.
- Smoothness was checked from per-frame logs (position and time of every rendered frame), not only by eye:
  the longest gap between frames was 36 ms floating and 19 ms dragging or falling, with no step larger than
  the speed allows and no jump on wake. Steps per frame are bigger at 60 a second than at 240 (a fall steps up
  to 26 px a frame instead of 6), which is the same motion drawn less often.

## Fix 2 applied: a floating pet rests (#155)

`floatRests()` in `src/shared/loop-rate.js`: a floating pet that is **asleep, held (pill or cards open) or hovered**
now uses the slow timer, like a gravity-on pet standing still, and its bob freezes. `moving()` and
`schedule()` in `src/renderer/pet.js` read it. A press on the pet does not rest it (a hold becomes a pick-up
on the loop's clock), and a smooth animation such as the wake hop is still drawn at 60 a second.

The bob reads a clock (`bobClock()`) that stands still while the pet rests, instead of real time. It freezes
where it was and carries on from there when the pet wakes, so waking does not jump it to wherever real time
has got to. The drift already stopped in these states (`still` in `update()`).

Same method and machine as fix 1, 01/12/2026, two readings (run 1 / run 2). "Before" is the #154 branch
(fix 1 only), measured earlier the same day; machine CPU 9 to 24% before, 10 to 11% after.

| State | Before CPU | Before loops/s | After CPU | After loops/s |
|---|---|---|---|---|
| **Asleep, floating** | 7.6 / 5.4 | 27.1 / 27.1 | **1.1 / 1.3** | 3.5 / 3.5 |
| Idle, floating (default, still bobbing) | 7.5 / 7.0 | 27.0 / 27.5 | 7.2 / 5.7 | 27.3 / 27.3 |
| Follow on, floating, pointer moving | 6.7 / 6.9 | 21.7 / 21.5 | 6.0 / 5.9 | 21.6 / 21.9 |
| Follow on, gravity on, chasing | 13.0 / 14.2 | 59.6 / 59.5 | 13.9 / 14.1 | 59.5 / 59.4 |
| Idle, gravity on (reference) | 1.0 / 0.7 | 2.8 / 2.7 | 1.0 / 1.3 | 2.8 / 2.7 |
| Asleep, gravity on (reference) | 1.4 / 0.7 | 3.5 / 3.4 | 0.8 / 1.1 | 3.5 / 3.5 |

A floating pet asleep (1.1 to 1.3%) now costs the same as a gravity-on pet asleep (0.8 to 1.1%).

Counted from the start of this document, on the default setup (gravity off, 240 Hz display) the asleep pet went
from 33 to 36% of one core to about 1%, and the idle pet from 39 to 41% to about 6 to 7%. The idle floating pet is
still moving (the bob), so it stays at the 30 a second rate; only an asleep, held or hovered pet rests.

Checked from per-frame logs on a real overlay (`main` was 240 frames a second in every state below):

- Floating asleep: 2.7 loops a second, no frame-to-frame step at all (the bob is frozen).
- Hovered: 4.5 loops a second, no step. Leaving the pet resumes the 30 a second loop.
- Waking (the pointer moves): the largest step on a frame is the wake hop animation's own (2 px on a frame at
  38 loops a second), not a bob jump; `test/loop-rate.test.js` checks the bob has no step on resume and never
  steps more than its own speed allows across rests.

Not measured: the CPU of a held (pill open) or hovered floating pet. The pointer is muted in the measurement
and the pill needs a real press, so those states were checked for their loop rate only (the slow timer, as above).

## Fix 3 applied: Petdex Browse, measured (#163)

`Settings → Pet → Browse` lists 5,413 Petdex pets and installs one with a click. Its non-functional
targets were: List at most about 30 MB private memory over Settings alone, Grid at most about 80 MB,
CPU at rest under 2% of one core, and memory back to the baseline after closing Settings.

Measured on 01/12/2026 with `scripts/measure-resources.ps1`, Windows 11, Electron 44.11.6, a 240 Hz
display, a 15 s warm-up and two 30 s readings per state (run 1 / run 2). Every state opened Settings
on the **Pet** pane. Machine CPU was 21 to 30% during the windows (the result files record it). CPU is
% of one core. Private memory is the total over every Electron process. The numbers below are the last
run, taken on the final code; an earlier pass gave the same picture (+30 MB List, +22 to +30 MB Grid),
so the run-to-run spread is a few MB to about a dozen, from Chromium's own GC.

| State | Private RAM | Δ vs Settings/Pet | CPU, settings process | CPU, total |
|---|---|---|---|---|
| Never opened | 288 / 296 MB | — | — | 7.4 / 7.3 |
| **Settings open on Pet (baseline)** | 432 / 401 MB | — | 0.05 / 0.00 | 9.2 / 9.1 |
| **Browse, List** (5,413 pets) | 446 / 427 MB | **+14 / +26 MB** | 0.10 / 0.00 | 10.5 / 8.5 |
| **Browse, Grid** after scrolling 100 pets | 453 / 454 MB | **+21 / +53 MB** | 0.00 / 0.00 | 9.8 / 9.6 |
| **After closing Settings** | 335 / 332 MB | see below | window gone | 10.1 / 11.3 |
| Same close, `main` at `9bcacc9` (no Browse code) | 335 / 337 MB |  | window gone | 12.6 / 18.7 |

All four targets are met:

- **List +14 to +26 MB** (target 30). Of that, the settings renderer is +2 to +7 MB; most is the main
  process holding the parsed catalogue (about +25 MB over the baseline's own spread). It is one array
  of 5,413 small objects, parsed once and released when Settings closes.
- **Grid +21 to +53 MB** (target 80). The settings renderer is +8 MB over the List view, and no more
  after 100 pets than at the start: the thumbnails are 64×69 PNGs (2 to 9 KB each, 600 kept at most)
  and the sheets are never held.
- **CPU at rest** in Browse is 0.00% of one core in the settings process, and the main process is 0.6
  to 1.4%, which is inside the baseline's own noise (0.5 to 4.4). No timer runs while Browse is
  closed or the window is hidden: the thumbnail queue stops, and the preview's CSS animation pauses.
- **After close** the number is 40 MB above never-opened, but that is the same on `main` without any
  of this work (335 against 288): it is the GPU process keeping compositor memory once a window has
  been shown. The settings renderer process is gone (four processes, as at start), and the parsed
  catalogue is dropped.

### The Grid miss that was fixed

The first Grid reading was **+170 MB**, a clear miss. Cause: decoding a sheet through an `<img>` plus a
canvas copy decodes the whole 1536×1872 sheet (about 11 MB) and Chromium keeps the decoded image. The
fix decodes **one frame, cropped and scaled, in a single `createImageBitmap()` call** (`browse.js`,
`makeThumb`), so no full sheet is ever decoded. Measured again: +21 to +53 MB, inside the target. The
spike note on #163 had already found that `nativeImage` cannot decode WebP and that `createImageBitmap`
can.

Two things caught while checking that fix, both now covered:

- The sheets were being reported as WebP because the CDN names them `sprite.webp`, but some pets are
  PNGs. A browser will not draw a PNG labelled WebP, so the type is now read from the bytes
  (`sniffImage`), for both the preview and the install (which saves the sheet under the extension its
  bytes really have, and says so in `pet.json`).
- Thumbnails were checked to hold real art, not a blank crop: 8 sampled tiles had 510 to 2,228 distinct
  colours each (a blank tile has one).
- The preview no longer takes a base64 data URL: the sheet's bytes cross IPC as they are (a `Buffer`
  arrives as a `Uint8Array`), the renderer wraps them in a `Blob` and shows it through one object URL,
  which is revoked when the picture is replaced or Browse closes. A 2 MB sheet used to become a 2.7 MB
  string in main and a copy decoded with `atob()` in the renderer. Thumbnails still use the small PNG
  data URL path above, unchanged.

### What was checked in the real window

Through `scripts/measure-inject.mjs` driving the actual settings renderer, against the live catalogue
(no fake server):

- Browse opens on List with 13 rows built for 5,413 pets (virtualised: the row pool only ever holds
  what is on screen), and the count line reads "5,413 pets on Petdex".
- Clicking a row (`paper-ledger-spacer`) fills the detail panel (name, "by codexfede", "Object", a link
  to `https://petdex.dev/pets/paper-ledger-spacer`) and shows the preview animating (`browse-idle`,
  the sheet's 1536×1872 first-frame crop).
- **Install** pressed for real, with the pet folder pointed at a throwaway directory
  (`T3PET_PETDEX_DIR`): it wrote `pet.json` and `spritesheet.webp`, the normal loader accepts the folder
  (9 rows, `image/webp`), and the button became **Use**. Nothing was written to `~/.petdex/pets`.

Not measured or not automated: the settings window in light and dark themes by eye, reduced motion,
keyboard-only navigation of the grid, and the offline message with a real network drop. These are
listed as manual checks on the PR.

## #157: a large pet sheet, and what is left after Settings closes

Measured on 02/12/2026 on `main` at `c81d37d`, Windows 11, Electron 44.11.6, a 240 Hz display, with the
scripts in `scripts/` unchanged. Private memory is the total over every Electron process of the
instance, averaged over samples 15 s apart and reported as two readings (run 1 / run 2). Default
settings unless a row says otherwise, so the pet floats.

The large pet is `keqing`, a real third-party Petdex pet with a 2,552,174-byte (2.4 MB) WebP sheet of
1536×1872. It was read from a throwaway copy of the pet folders (`T3PET_PETDEX_DIR`), with all four
installed pets present; the other three sheets are 2.44, 2.06 and 1.86 MB. A 2.4 MB sheet is about the
top of what Petdex serves, and the app caps a sheet at 16 MB, so this is the "large third-party pet"
case rather than an extreme.

| State | Private MB (run 1 / run 2) | Δ vs baseline |
|---|---|---|
| **Baseline, Pip only** (empty pet folder) | 297 / 291 | — |
| **Large pet (Keqing), 4 pets installed** | 320 (324 / 316) | **+26** |
| **Settings open** (large pet, 4 pets) | 407 / 392 | **+110 / +101** |
| *Control:* Settings open, Pip only | 366 / 355 | +69 / +64 |

What is left after the settings window closes, against the same pet with Settings never opened (320 MB,
the large-pet row above), because that isolates the cost of opening it:

| State | Private MB | Δ vs the same pet, Settings never opened |
|---|---|---|
| **Settings closed, 30 s** | 354 / 350 | **+34 / +30** |
| Settings closed, 60 s | 324 / 324 | +4 / +4 |
| Settings closed, 90 s | 326 / 322 | +6 / +2 |
| *Control:* Browse opened, then Settings closed, 30 s (four batches) | 370 / 368, 363 / 361, 365 / 362, 361 / 362 | **+50 / +48, +43 / +41, +45 / +42, +41 / +42** |
| *Control:* same, from 60 s on (three 30 s windows of the first batch) | 361 / 362 / 363 | +41 / +42 / +43 |

Rows with a range (the large pet, Settings open, Settings closed) move by up to 15 MB between readings
of the same state, so read the smaller and larger numbers rather than their average. The per-process
table below rounds to the nearest MB for the same reason.

Private MB per process type, average of the two readings:

| State | main | GPU | network utility | overlay renderer | settings renderer |
|---|---|---|---|---|---|
| Baseline (Pip) | 91 | 101 | 65 | 37 | — |
| Large pet, 4 pets | 96 | 111 | 65 | 48 | — |
| Settings open (4 pets) | 101 | 140 | 65 | 42 | 51 |
| Settings open (Pip only) | 94 | 129 | 66 | 32 | 40 |
| Settings closed, 30 s | 121 | 123 | 65 | 42 | — |
| Settings closed, 60–90 s | 96 | 122 | 65 | 40 | — |
| Browse opened, then closed, 30–90 s | 129 | 129 | 65 | 39 | — |

### 1. A large third-party sheet costs about 26 MB, and most of it is in the renderers

- **+27 and +25 MB for a 2.4 MB sheet**, split main about +5 MB, GPU about +10 MB and overlay
  renderer about +11 MB. The overlay renderer is the bigger half because it decodes the sheet to
  1536×1872 RGBA (11.0 MB), which is the same decoded cost Pip has: the frame size is fixed, so a
  large sheet is cheap, only its compression differs (41 KB for Pip, 2.4 MB here).
- Main holds the file as a `Buffer` and as a base64 string at the same time (2.4 MB + 3.25 MB), and
  the base64 string is what is sent to both renderers. That matches its +5 MB.
- **The re-encode on each Settings open is real but small.** While Settings is open, the main process is
  94 MB with Pip alone and 101 MB with the four pets installed: the **7 MB between them is the four
  pets' base64 strings, about 1.5 to 2 MB each** (the four sheets are 8.5 MB raw and 11.3 MB as base64).
  It is gone as soon as the window closes: main returns to the 96 MB it held with the same pet and no
  Settings open, so the strings are not retained.
- So the cost of a big sheet is paid once, by the overlay that shows it, and the per-open re-encode
  costs about 1.5 MB of transient main memory per installed pet. A few hundred installed pets would
  make that the thing to fix; four do not.

### 2. The ~55 MB after closing Settings: real at 30 s, gone by 60 s

- The like-for-like control is the same pet with Settings never opened: 320 MB (324 / 316).
  **At 30 s after a plain close the total is 352 MB (354 / 350), +30 to +34 MB over that control.**
  Against the Pip baseline of 294 MB it is +56 to +60 MB, which is the ~55 MB the issue reported,
  reproduced.
- **By 60 s it is back to the control's level**: 324 / 324 MB at 60 s and 326 / 322 MB at 90 s, +2 to
  +6 MB over the same pet without Settings. Two separate batches gave the same shape (355 → 324 → 326
  and 350 → 324 → 322 MB), so the fall is not a one-off.
- The 55 MB is real, then, but it is a release in progress, not a leak. At 30 s it is the main process
  that is still high (121 MB against 96 MB for the same pet without Settings); by 60 s main is back to
  96 MB, and what is left is the GPU process at 122 MB against 111 MB. That +11 MB of GPU compositor
  memory, kept once a window has been shown, is the same effect #163 recorded (335 MB after a close,
  and 335 MB on `main` with no Browse code at all). The settings renderer process is gone as soon as
  the window closes (four processes, as at start).
- **Browse is the case that does not come back.** Opening Settings, opening Browse and closing Settings
  leaves the main process at **129 MB, 33 MB above the same pet's 96 MB**, and it is still 128 to 129 MB
  after 90 s: flat across four batches, whereas a plain Settings open and close returns main to 96 MB.
  It is the same whether the Browse tab is closed before Settings or Settings is closed from inside it,
  and the grid with thumbnails was never opened in any of the four batches, so it is not the rows or the
  thumbnails. `petdex.release()` on `closed` does drop the parsed catalogue, and #163 measured that
  catalogue at about 25 MB, so the likeliest cause is V8 holding the freed pages rather than returning
  them to Windows. Not proven.

**Conclusion: noise, for the question as it was asked.** The ~55 MB is not a leak: it is the 30 s
mark of a release that finishes by 60 s, after which the total is the same as with Settings never
opened; the single reading in the issue was simply taken mid-release. A large third-party sheet costs
about 26 MB, and the per-open re-encode costs about 1.5 MB of transient main memory per installed pet,
which is not worth changing at today's pet counts. The one thing found here that is worth an issue is
separate from both: **fix: release what Browse leaves in the main process after Settings closes,
expected saving 33 MB per Settings open**, because that residue is still there after 90 s where the
55 MB has gone.

What was not done: nothing in `src/` or `scripts/` was changed. The Browse-then-close state was driven
with the existing `measure-inject.mjs` actions (`settings`, `browse-open`, `browse-close`,
`settings-close`) during a longer warm-up, because `measure-resources.ps1` has no action that opens
Browse and then closes Settings. The grid with thumbnails (`browse-grid`) was not used for this
question: it drives the live catalogue and scrolls 100 pets, and the interest was in what is left after
a close, not in the grid's own cost. Memory is located by Chromium process role, not by allocation.

## Fix 4 applied: Browse gives main's memory back (#172)

02/12/2026. #157 found about 33 MB of private memory left in the main process after Browse was opened
and Settings closed. A forced garbage collection (`--expose-gc`, two passes) showed the JavaScript heap
was already back to its start (7 MB used, 8 MB total), so nothing was still referenced: the remainder
was native memory from Node's own `fetch` (undici) in the main process. The Petdex module now fetches
through Electron's `net.fetch`, which runs the network work in Chromium's network service.

Main process private memory, one throwaway instance per row (`--user-data-dir` and an empty
`T3PET_PETDEX_DIR`), read 30 s after Settings closed:

| Case | Main before | Main after close |
|---|---|---|
| Node fetch: Settings, Browse | 103 MB | 129 MB |
| net.fetch: Settings only (control) | 104 MB | 92 MB |
| net.fetch: Settings, Browse | 104 MB | 96 MB |
| net.fetch: Settings, Browse, select a pet (preview) | 107 MB | 99 MB |
| net.fetch: Settings, Browse, preview, Install | 104 MB | 130 MB |

While Browse is open, main also peaks lower: 137 MB against 171 MB with Node's fetch.

- **Browse and the preview now leave about 7 MB** above the Settings-only control, down from about 33 MB.
- **An install leaves more,** but it changes the app's state: a new installed pet is listed, gets its
  tile picture and joins the tray menu. Comparing it with a Browse that installed nothing is not like for
  like. It is left as an observation, not a leak.
- **Redirects:** `net.fetch` cancels a redirect under `redirect: 'manual'` rather than returning it, so
  a redirect now fails closed with "redirect not allowed". Petdex served its catalogue and the sheets
  and `pet.json` files checked (four pets) with no redirects.

## #210: the snooze list is read once per poll

Since #111 a poll read the snoozed-thread list three times: once for the snooze state it publishes,
and again inside `computeStatus` and `finishedRuns` (through `asleepThreads`). Each read scans
`payload_json` on every thread for `$.snoozedUntil`. Now `snoozeState` is called once and its
asleep set (`asleepSet` in `src/status/queries.js`) is passed to both, in all three readers
(worker, in-thread and child). `computeStatus` and `finishedRuns` still read the list themselves when
no set is passed, so other callers and the existing tests behave as before.

Measured on 05/12/2026 on the #210 branch, Windows 11, Node 24.15.0, on the owner's Windows 11 PC,
with `node scripts/bench-status-poll.mjs` (a made-up database, never the real one). The fixture is
**1,425 threads** (the owner's count), 14,000 runs, 140,000 messages, each thread's `payload_json`
padded to about 4 KB, and 40 threads asleep. The script times the old three-read poll and the new
one-read poll back to back on the same connection, and the snooze read on its own; two readings per
row. CPU is the process's own user plus system time, % of one core at a 1 s poll.

| Fixture | Snooze read on its own | Poll, before (3 reads) | Poll, after (1 read) | Saving a poll |
|---|---|---|---|---|
| Same, no indexes | 79.4 / 79.4 ms | 403.3 / 410.2 ms | 243.4 / 249.8 ms | **about 160 ms** |
| Same, with indexes | 1.85 / 1.87 ms | 28.9 / 32.1 ms | 26.1 / 26.6 ms | **about 3 ms** |

- **Without indexes the saving is large: about 160 ms a poll, 40% of it.** The three snooze scans
  cost about 240 ms of the 405; one costs about 79. That is a bigger effect than the issue expected,
  because a snooze read here is not only the scan of every thread's `payload_json` but also the
  correlated lookups of each thread's latest run and pending request, and without indexes those
  lookups cost most of the 79 ms. The saving is close to two extra reads (2 × 79 = 158 ms), which is
  what #210 removes.
- **With the indexes T3 Code is likely to have, the saving is small: about 3 ms a poll (about 10%).**
  A snooze read is then under 2 ms, so reading it three times wasted about 4 ms a poll. This is
  probably the closer case: #177 found the 64 MB page cache and the Worker took a real poll from
  about 88 ms to about 15 ms, and this fixture's read sits in that range.
- The fixtures' absolute times are much larger than a real poll (#177: about 15 ms on the owner's
  database with the page cache). Read the before and after columns against each other, not the
  numbers on their own. The gain is real either way: at 1 s it is 0.3% of one core with indexes and
  up to about 16% without.
- The small default fixture (300 threads, small payloads, no snoozes) shows no measurable saving:
  3.17 ms before, 3.09 ms after. There the snooze query returns no rows, so it was already cheap.

The repository's default script output now prints the snooze-read count per poll too (3 before, 1
after), and `test/snooze-once.test.js` asserts it is 1 for a poll.
