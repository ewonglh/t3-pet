# Using t3-pet

The README has the short version. This page covers everything the pet does. Rules for what a card
shows and when it appears are in [cards.md](cards.md), the keys are in [keyboard.md](keyboard.md),
and pets are in [pets.md](pets.md).

## The status dot and the pill

When nothing needs you, the pill stays hidden. If a thread is working or waiting on you, or a card
is unread, a small dot sits just above the pet's head. It is the accent colour for unread cards and
while a thread works, and amber while a thread waits on you.

Hover the pet and a glass pill appears with three buttons: Open T3 Code, the bell, and the gear for
Settings. Open T3 Code brings the app forward as it is and does not change the thread on screen.
The bell is the status light: a spinner while a thread works, an amber alert while one waits on you,
and the unread count when the stack is closed. Only the bell opens the cards.

## The cards

Each thread whose latest turn has finished gets a card: a green tick or a red cross, the title, the
start of the answer and how long ago it finished. A thread that is working or waiting on you leads
the stack with a live card that says "Needs your input" or "Working…". While it works, the card can
show one short line of what the agent is thinking instead (see [Live data](#live-data)).
Subagents belong to the thread that started them, so that thread stays working while any of them
runs, and its card says how many.

The stack shows recent work you haven't cleared. Threads you have settled in T3 Code get no card.
It holds the 20 most recent threads and draws the newest four: one in front, three peeking out
behind. Step through them with the two chips on the front card's edge, the wheel, or the keys. A
thread that newly finishes, fails or starts waiting on you opens the stack by itself.

A thread you have snoozed in T3 Code gets no card, and isn't counted as unread. When it wakes, its
card returns to the front with a small alarm clock and the word "Woke", and the stack opens.
Opening the card, dismissing it or visiting the thread in T3 Code clears the chip.

To snooze a finished thread from its card, press the small alarm clock beside Reply and pick For 1
hour, Until tomorrow (09:00) or Until I wake it. The card hides until the thread wakes. "Until I
wake it" has no end, so wake that thread in T3 Code. The button needs the pet to be paired with T3
Code and connected.

To dismiss the front card, press its x or swipe it to the left by about 96 px. A shorter drag
springs back. Dismissing hides the card here and keeps it hidden. It does not settle the thread in
T3 Code.

To settle the thread in T3 Code, swipe the card to the right. A small check shows while you hold the
swipe and turns solid when letting go will settle. This needs the pet to be
paired with T3 Code and connected; otherwise a swipe to the right only dismisses the card.

![Pip's nine rows](../assets/animations.png)

## The right-click menu

Right-click the pet or the pill for Open T3 Code, Mark all read, Pet it, Pause or Resume following,
Turn gravity off (or on), Switch pet, Settings… and Quit. Pause following only appears while
gravity is on, because a floating pet has nowhere to walk. The menu works with Up, Down, Enter and
Escape. Switch pet lists Pip and every pet you have installed.

## Keys while you hover

While the pointer is over the open stack, Up and Down step through the cards and stop at the ends,
Enter opens the front card and Delete dismisses it. The keys only exist while you are hovering over
the pet, pill or cards, so every other app keeps them. You can rebind all four in Settings →
Keyboard.

## Gaze

A pet with gaze frames looks at your pointer while it stands still, inside a hover radius (220 px by
default, 80 to 400 in Settings → Pet). While it walks, sleeps or falls, it looks where it is going.
Pip has gaze frames. So does a Petdex v2 pet, which turns in 16 directions. Most other pets don't.

## Gravity

Gravity is off by default. The pet floats in the middle of the screen, drifting and bobbing. It
never lands, so it can't fall or get hurt, and it keeps looking at your pointer.

With gravity on, the pet stands on the bottom edge of the screen, walks after the pointer if
Follow the pointer is on, and falls when you drop it. Throw it hard into an edge, or drop it from
high up, and it is hurt and plays its failed row. Five quick clicks knock it out.

## Display following

The pet lives on one screen at a time. Settings → Pet → Display (or the tray's Display menu) picks
which: stay put until you drag it (the default), the screen your pointer is on, or the screen of
the active window. The active-window option asks Windows for the foreground window. With one
display there is nowhere to move. Dragging the pet to another screen always works.

## Live data

T3 Code can tell the pet about your threads as they run, and the pet can act on them. To pair:

1. In T3 Code, open **Settings → Sharing & access**, turn on **Network access** and create a
   pairing link.
2. In t3-pet, open **Settings → Connection**, paste the token into the field and press **Pair**. A
   token from `t3 auth pairing create` works too, and so does an older pairing link.

The token stays on your computer, encrypted with Windows' own protection. Settings → Connection
shows the state and offers **Replace** and **Unpair**, plus **Retry** if the connection drops.

Once connected, a card gets buttons at its right edge:

- **Stop** (a red button with a white square) stops the run a thread is doing now. It shows a
  spinner until T3 Code answers.
- **Reply** (a blue button with an arrow) on a finished card opens a one-line bar under the front
  card, or above it when the stack sits above the pet. Enter or Send posts the message. Escape or
  the x closes the bar and keeps your draft.
- **Message** (the same blue arrow, left of Stop on a working card) opens the same bar with two
  actions: **Queue** sends the message when the run ends, and **Steer** sends it into the run now.
  Enter does what Settings → Keyboard → Follow-up behaviour says (Queue by default), and
  Ctrl+Enter does the other.

While a thread runs, its card can also show one short line of the agent's latest thought, cut to
about 60 characters, instead of "Working…". It is on by default. Turn it off with **Show agent's
latest thought** in Settings → Cards.

Without a connection, those buttons are absent. Everything else works unpaired, because the pet
reads T3 Code's local database read-only.

## Settings

Open Settings from the gear in the pill, the right-click menu or the tray. The search box at the
top finds a setting by name.

- **General:** launch at login, and the theme (Match system, Light or Dark), which applies at once
  to the pill, cards, menu and the settings window.
- **Pet:** an Installed and Browse switch; the pet itself; Head and eyes follow the pointer;
  Display; Gravity; Size (50% to 200%); Frame rate for the chosen pet; Animation pause; and the
  hover radius for gaze, with a live preview. Browse has its own Refresh for the catalogue.
- **Cards:** how often to check T3 for finished runs (1 s, 5 s or 30 s), and whether live cards show
  the agent's latest thought.
- **Keyboard:** the four card keys, rebindable in a field that refuses clashes; Follow-up behaviour;
  and the opt-in test commands that force a status. Those are off by default because they are
  global shortcuts.
- **Connection:** pairing for live data.
- **About:** the version, **Check for updates**, the pet format and the icon licence.

## Pets

Browse lists the Petdex catalogue. Search by name or creator, filter by kind, switch between list
and grid, choose a pet and press **Install**. It then appears under Installed, and **Use** switches
to it. Browse needs a network connection. Pets you have already installed work offline.

To remove a pet, press the small cross beside it and confirm. This deletes only that pet's folder.
Pip is built in and can't be removed. A Codex pet lives in `~/.codex/pets`, which Codex uses too, so
removing one removes it from Codex as well. The dialog says so first.

The format, folders and gaze frames are in [pets.md](pets.md).
