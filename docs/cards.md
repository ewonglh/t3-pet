# Thread cards

Each T3 thread with a finished turn gets one card in the stack beyond the pill, showing its latest turn. A thread that is working or waiting on you gets a live card at the front. The pill and cards replace the speech bubble the pet used to have.

## When the pill and cards show

- **At rest** (not hovering, stack closed): no pill (#141). While a thread is running or waiting, or a card is unread, a small **status dot** sits just above the pet's head: the accent colour for unread, the same dot breathing slowly while a thread works (a ring, held still, with reduced motion), amber while a thread waits on you. It takes no clicks, and its meaning is the stage's `aria-label` ("Working, 2 unread"). With nothing running and nothing unread there is no dot and the pet stands alone.
- On **hover** the pill comes up as before, with its bell showing the state (an amber alert while a thread waits on you, a spinner while one is working (it keeps spinning with reduced motion), otherwise the bell) and the unread count on it.
- **Hovering** the pet shows the pill. Hovering never opens the stack, and never closes one.
- **The bell** opens the stack beyond the pill and closes it again. Open or closed stays as you left it: move the pointer off the pet and come back and it is still open; close it and hovering leaves it closed (#101). The pill sits next to the pet and does not move; the cards grow away from it (upwards when the stack is above the pet, downwards when it is below).
- **An important update opens the stack on its own**: a thread that newly completes or fails, or that newly starts waiting on you, opens it with that thread's card at the front, with no hover. A working thread does not. Only what happens while the pet is running counts: the runs replayed at start-up (the last 24 hours) and a thread that was already waiting when it started never open it. Close it with the bell and it stays closed until the next such update.
- Only the pill's Open button and the cards open T3 Code. Clicking the pet is a poke, nothing more. Open T3 Code brings the app forward as it is, without changing the thread on screen.
- While the pet is **carried** (#60), the stack folds away and the pill comes along, staying in reach next to the pet and on screen at the edges. It comes back as it was when the pet is put down: open stays open. Its buttons ignore clicks until the pet is put down, the release included, so a drag never presses one by accident.

## The live card

- Working: a spinning icon (it keeps spinning with reduced motion, the one sign the thread is still working), the title, "Working…". Waiting: an amber icon, the title, "Needs your input". The spinner keeps its phase across updates: a card rebuilt mid-run picks the turn up where it was rather than starting from the top, so it never looks stuck.
- **The agent's latest thought (#195).** A working card shows one short line of the agent's latest reasoning step in place of "Working…", when Settings > Cards > "Show the agent's latest thought on live cards" is on (the default). It is the newest `reasoning` item of the run the thread is doing now: code fences removed, markdown marks stripped, whitespace collapsed, cut to about 60 characters with "…". It falls back to "Working…" when the setting is off, when the run has written no reasoning step yet (common in the first few seconds), or when the newest one is more than 60 seconds old (a long tool call between steps). Looking at the agent's own words is privacy-sensitive, since the pet sits in screenshots: the line is cut hard, never copied, and the change can be turned off in Settings. The text is rendered with `textContent` only.
- With more than one thread running or waiting, the card shows the latest (waiting first) and "+N more".
- Subagents are part of the thread that started them. That thread counts as working while any of its subagents runs, and its live card says how many ("2 subagents"). A subagent never gets a card of its own, and its finishing is not a "done" for the pet. The exception is a subagent waiting on you: it shows as the live card, because the question has to be answered in its thread.
- Clicking it opens that thread. It has no dismiss button; it goes away by itself.
- While a thread is running or waiting, its older completed card is hidden, so it never shows its previous turn as completed. This covers every active thread, including the ones counted in "+N more".
- When one of those threads finishes, its old card stays hidden for up to 2.5 seconds while its new card arrives, so the previous turn does not flash back in between.
- When the run finishes, the live card turns into the thread's completed or failed card in place. It waits up to 2.5 seconds for that card to arrive.
- A state forced from the tray State menu has no thread: the card shows the state with no title, and clicking it does nothing.

## One card per thread

- A newer turn on a thread replaces that thread's card and moves it to the front. It counts as unread again, even if you had opened or dismissed the older card.
- An older turn that arrives later (for example while the last 24 hours are replayed at start-up) is ignored.
- If you dismissed a thread's latest turn, its older turns stay away after a restart too.

## Settled threads

- A thread that is settled in T3 Code gets no card. T3 Code settles a thread when you have moved on from it, mostly by itself after some days of inactivity, and sometimes when you clear it. The pet reads that state from T3's data and skips those threads.
- This is why the stack is recent work you have not cleared away, not a log of every finished run. Settling is T3 Code's own idea of "done and moved on", so a thread it settled on its own also drops out.
- Dismissing a card (the x, or a swipe to the left) hides the card and saves that in `cards.json`; it does **not** settle the thread in T3 Code. When the pet is paired and connected, **swipe the card to the right to settle its thread** (#252, below). Without that connection, settle it in T3 Code.

## Snoozed threads (#111)

T3 Code lets you snooze a thread: it is put to sleep until a time you pick, or until you wake it by hand (T3 writes `9999-12-31T23:59:59.000Z`, "indefinite"). The pet follows the same rules as T3 Code's own client (`packages/client-runtime/src/state/threadSettled.ts`, ported in `src/shared/snooze.js`), on both status paths.

- **Snoozing from a card (#253).** While the pet is paired and connected, the front finished card has a small alarm clock button beside Reply. It opens a menu with **For 1 hour**, **Until tomorrow** (09:00 on the next local day, T3 Code's default) and **Until I wake it**. The card hides at once. If T3 Code refuses, or does not answer, it comes back with the reason in red. The button is not there while the reply bar is open.
- **Asleep: hidden, like a settled thread.** No card, not counted as unread, and never the live card even while it works in the background.
- **A hand-raise wakes it early.** Any one of these ends the snooze before its timer:
  - a pending approval or other runtime request (`pendingRuntimeRequest.kind` other than `user_input`, which covers `auth_refresh` too);
  - a question newer than the snooze (a `user_input` request created after `snoozedAt`). A question that was already there when you snoozed means "ask me later", so it does not wake it;
  - a message waiting from a guest (`pendingGuestMessageCount` above zero);
  - a run that failed after the snooze (`status` `failed` and `latestRunCompletedAt` after `snoozedAt`).
  - A **completed** run does not wake it: a long-running snoozed thread keeps finishing background work and stays hidden until its timer.
- **Woke: the card comes back, with a chip.** The thread's latest card returns to the front of the stack, unread even if you had read or dismissed it before the snooze, and shows a small alarm clock and the word **Woke**.
- **A wake while the pet is running opens the stack**, the same way a newly finished run does. The last 24 hours are replayed at start-up, so a wake from before the pet started restores the card without opening the stack.
- **The chip clears** when you open or dismiss the card, when Mark all read runs, or when you visit the thread in T3 Code (`lastVisitedAt` at or after the wake time). A wake T3 Code was already visited for comes back quietly, with no chip, and a card you had dismissed stays dismissed.
- **Timing.** T3 Code sends nothing when a timer passes, so the pet sets a timer for the earliest future `snoozedUntil` and re-checks then. An indefinite snooze is left alone until a hand-raise or a visit.

**Which T3 field the rules read.** T3 Code's client works from its own `EnvironmentThreadShell`, which has a few fields the v2 wire shell (`OrchestrationV2ThreadShell`) and the projection table do not. The pet maps each from what is actually there:

| Rule needs | Live v2 shell | `payload_json` / projection row |
|---|---|---|
| a pending approval | `pendingRuntimeRequest.kind` is set and is not `user_input` (so `auth_refresh` counts too) | latest `pending` row of `orchestration_v2_projection_runtime_requests`, its `kind` |
| a pending question, and when | `pendingRuntimeRequest.kind === 'user_input'`, `pendingRuntimeRequest.createdAt` | same row's `kind` and `created_at` |
| a subagent request | not on the wire shape; subagent shells are not listed, so the pet leaves it false and the child's own request shows | not read (the child thread is its own row) |
| a guest message | `pendingGuestMessageCount` | `$.pendingGuestMessageCount` |
| a run failure, and when | `status === 'failed'`, `latestRunCompletedAt` (a run that is no longer failing reads `idle`/`completed`, so it is not a failure) | latest run by `requested_at`: `status` and `completed_at` |
| a completed run | `status === 'completed'`, `latestRunCompletedAt` (never a wake) | latest run: `status`, `completed_at` |
| the snooze itself | `snoozedUntil`, `snoozedAt` | `$.snoozedUntil`, `$.snoozedAt` |
| the visit that clears the chip | `lastVisitedAt` | `$.lastVisitedAt` |

`hasPendingApprovals`, `hasPendingUserInput`, `pendingUserInputAt`, `pendingSubagentRequest`, and the `runtime`/`latestRun` objects from T3's client type are not on the wire shell; the table's left swap is the replacement. The shell has no "subagent request" signal the pet can see, and the projection table carries no guest count in a column, only inside `payload_json`.

## What a card shows

- A green tick (completed) or a red cross (failed).
- The thread title in bold, followed by the start of the latest answer, over up to two lines and then an ellipsis. Failed cards put a red "Failed" between the two.
- How long ago it finished: "now", "5m", "3h", "2d". Times refresh every 30 seconds.

Provider and project names from the mockups are not shown yet, because the data layer does not report them.

## Using the stack

- The newest card is at the front. Up to three more peek out behind it.
- Once the bell is pressed, up and down arrows and "n / total" appear in two small round **chips on the front card's edge** (the deck's right edge, or its left when the screen leaves no room there), centred on the card. They never join the pill, so the pill keeps its width and the bell stays put (#61). They show only when there are two or more cards. Clicking a card's peeking edge brings that card to the front.
- Up and Down (the keys, the arrows and the wheel all the same) step to newer and older cards and **stop at the ends**; they do not wrap. The arrow that cannot go further fades. The keys are live only while the pointer is over the open stack; see `docs/keyboard.md`.
- Scrolling over the open stack or pill also steps through the cards: down for older, up for newer. One mouse-wheel notch is one card; trackpad scrolling adds up to a step and is paced so a fling does not race through the deck.
- Clicking the front card opens its thread in T3 Code, brings T3 Code to the front, and marks the card read. (On Windows the overlay takes focus for a moment so T3 Code is allowed to come forward; see `lendForeground` in `src/main.js`.)
- Known limit: T3 Code switches to the thread only once its window becomes the active window. A tiling window manager such as GlazeWM can stop that, so the click shows T3 Code but leaves it on the old thread. With the window manager turned off, every click opens the right thread. If you use one, let T3 Code take focus when another app asks (#55).
- The x on the front card dismisses it. You can also **swipe the front card sideways** past about 96px (or with a quick flick); a short drag springs back. The x stays for anyone who prefers a click. Dismissing is local: it hides the card and keeps it hidden after a restart, but it does not settle the thread in T3 Code.
  - **Left** always dismisses, like the x.
  - **Right settles the thread in T3 Code** while the pet is paired and connected (#252). A small check shows in the space the card leaves and turns solid once letting go will settle. The card hides at once and is dismissed for good when T3 Code accepts. If T3 Code refuses, or does not answer, the card comes back with the reason in red.
  - Not connected, right dismisses like left, with no check.
  - The settle names the run on the card, so T3 Code can refuse it if the thread has moved on since.
- A new run arriving while the stack is open goes to the front, and an important update opens the stack with its card in front (see "When the pill and cards show").

## Unread count

The bell's badge counts cards that have not been opened. Dismissing a card also removes it from the count. While the stack is open the badge is hidden; the "n / total" control shows where you are instead.

**Mark all read** clears the count in one go, from the right-click menu on the pet or the pill (and from the tray). It marks every card in the list read, as if each had been opened; the badge disappears. New completions are unread again as usual.

## How many cards, and for how long

- The stack holds the **20 most recent** threads. When a new one arrives and there are already 20, the oldest drops off. A run older than all 20 is not added.
- At start-up the pet asks for runs from the last 24 hours, so work finished while it was closed still shows up.
- Opened and dismissed marks are saved in `cards.json` in the app data folder (next to `settings.json`), so a restart does not bring dismissed cards back or reset the count. Marks older than 25 hours are dropped the next time the file is written, since those runs will never be reported again. A woken card is the exception: its marks are dated by the wake, and opening or dismissing it is kept for 30 days, because T3 Code reports the same wake at every start-up until you visit the thread. So a woken card you opened or dismissed stays answered after a restart. Nothing is written under `~/.t3`.

## Where the code is

- `src/main/cards.js`: the list, the cap, read and dismissed marks, and saving them. Thread ids stay in the main process.
- `src/renderer/cards.js`: draws the stack. It sends back only the run id of a card that was clicked or dismissed.
- `src/shared/card-view.js`: relative times, each card's depth in the deck, putting the live card in front, and hiding active threads' older cards.
- `src/shared/overlay-shell.js`: what shows (nothing, the pill, or the pill and stack) and where.
- `src/status/queries.js`: which thread is live (`live` in the status). The main process (`src/main.js`) gives the renderer a token per thread instead of its id, used only to match a live card to its completed card.

## Live data: stop and follow-up (#25)

While the optional live connection to T3 Code is up (Settings > Connection, see `docs/live-data.md`), two more actions appear on the cards. With no connection they are absent, not disabled.

- **Stop, on the live card.** A round button with a square icon where a completed card has its x. It stops the run the thread is doing now (`run.interrupt`), through the live connection. The icon turns into a spinner until T3 Code answers. It is only there while a thread is working or waiting *and* the socket is connected.
- **Follow-up, on a completed card.** A speech-bubble icon top-right opens the **follow-up bar** (#137): its own pill, as wide as the card and one line tall, directly below the front card, or directly above it when the stack is above the pet. It holds the text input, a round Send button and a round close (X) button. Enter or Send sends the text (`message.dispatch`) and the bar closes. Escape, the X, or the Reply button again closes it and keeps the draft (per card) for next time. A refused send puts the text back and reopens the bar with the error inside it. The bar belongs to the front card: it closes when the stack folds (the bell, or the pet being carried), when the live socket drops, and when the window loses focus. Its room is always reserved with the deck, so opening it moves neither the pill nor the pet.

  **Keyboard.** The overlay is click-through and `focusable: false`, so it never gets keys. While the bar is up, the main process makes the window clickable, focusable and focused (`reply-focus` on, the same pattern as the right-click menu), and the card shortcuts step aside so Enter, Delete and the arrows reach the input. Every way out of the bar puts the window back to `focusable: false` and click-through, and the main process also does so itself when the window blurs, the menu opens, the socket drops or the renderer reloads. The pet stays still while the bar is up.

- **Message, Queue and Steer, on the live card (#125).** A working thread's live card has a round message button (the Reply icon) left of Stop, so the right edge reads `[message] [Stop]`. It opens the same follow-up bar, with a round Queue button and a round Steer button instead of Send. **Queue** sends the message when the run ends; **Steer** sends it into the run now. Enter does what Settings > Keyboard > Follow-up behaviour says (Queue by default), and Ctrl+Enter does the other. After a send the bar closes and the status reads "Queued" or "Steered" for about 2 s. A refused send keeps the text and shows T3's error in the bar (Steer is offered for every thread, so a refused steer can be sent as a Queue). A thread waiting on you (an approval or a question) has no message button; Stop stays, and clicking the card opens T3 Code. Only the front card, and only while connected, like Stop. The card does not show how many messages are queued: the shell stream has no such count (`docs/live-data.md`).

**Round card buttons (#136).** Every control on a card is the same round, icon-only button (`.round-btn`, 24px, `--round-btn-size`): Stop, Reply, dismiss, the browse chips and the follow-up Send. Each has an `aria-label` and a `title` tooltip. Hover adds the pill buttons' tint (`--pill-hover`); the border does not change, nothing is outlined and Stop does not go red. Keyboard focus shows the ring (`:focus-visible` only). There is no "Open" text on a completed card: the whole card is the click target, so the time just stays. Controls on cards that are not in front take no pointer.

Both are gated on the connection and go through the main process. The renderer never sees a thread or run id: it sends the card's opaque thread token, and the main process maps it back (the same token `card-open` uses). A command issued while the connection drops simply fails and does not fall back to the database, which cannot write.
