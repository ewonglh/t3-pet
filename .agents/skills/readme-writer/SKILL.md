---
name: readme-writer
description: Write or revise a README so it reads like a person wrote it. Use when drafting, restructuring or reviewing a README.md, a release note or a docs landing page for this project.
---

# README writer

Built from a study of 30 popular repos (10 CLI tools, 10 desktop or self-hosted apps, 10 libraries) and an audit of what in them sounds machine-made. British spelling, colons instead of dashes, plain words.

## Before you write

Collect facts first. Do not invent any of these:

- What it is, in one sentence, and who it is for.
- The exact install steps, and what the user will see (for example, a SmartScreen warning).
- What does not work yet.
- One sentence of the author's own voice: why it exists, or one opinion. If you do not have it, ask for it. Never make one up.

## Order

1. **Title, then 3 to 5 badges at most.** Release, platform, licence, build. Skip vanity badges.
2. **One plain sentence saying what it is**, before any heading, image or disclaimer. 29 of 30 repos do this.
3. **A short list of what happens** (2 to 4 bullets), with the main caveat in it (for example "Windows only").
4. **One picture or GIF.** Then the install steps straight after it. The best READMEs put the demo directly above the download.
5. **Install** as numbered steps. Name the one thing that will surprise people.
6. **What it does**, as bullets with a bold lead word. Link to a longer doc for the full tour.
7. **What doesn't work yet.** Blunt, with issue links. This is what builds trust.
8. **Everything else a newcomer rarely needs:** upgrade notes, uninstall, build from source, credits, licence. One short section each.
9. Disclaimers and trademark lines go in one italic line under the demo, with the full text in credits.

Keep the README a doorway. If a section needs more than about 10 lines, move it to `docs/` and link it.

## Shape

- Prefer bullets, numbered steps and short tables to paragraphs. A paragraph is fine when it is one or two sentences that lead into a list.
- One idea per section. Do not pile updates, migration and uninstall into Install.
- Short sentences. An occasional fragment is good ("Not using linear loops. Fast.").
- Say "you" for the reader and "I" or "we" for the author. Use the one the project really is.

## Sound human, not generated

The real tell is vagueness, not punctuation. In the 30 READMEs, em dashes and "not just X, but Y" were almost absent; the lines that sounded generated were puffery.

Do:

- Replace an adjective with a number, a name or a mechanism. "Under 12kB" beats "ultrafast".
- Put the caveat next to the claim. "Should work out of the box" plus the firewall table three lines down.
- Admit a weakness early. "A few missing features and bugs to be fixed."
- Keep one odd, checkable detail only a user would know.
- Let the author show: one opinion, one aside, one "I have only tested this on Windows 11".

Don't:

- Stack adjectives: "minimal, blazing-fast and infinitely customisable".
- Write benefit-only lines that could head any product: "Optimised for efficiency."
- Open with "Whether you're X or Y".
- Use "seamless", "powerful", "robust", "effortless", "leverage", "streamline", "elevate", "supercharge".
- Use "It's not just X, it's Y".
- Pad a list to three items for rhythm. Three is fine when there are three things.
- Use em dashes. Use a colon, a comma or two sentences.
- End with a summary or a closing flourish.

## Check pass

Before you hand it back, run through this and fix what it finds:

1. Is the first sentence a plain statement of what it is? No disclaimer, badge wall or story before it.
2. Count the lines of unbroken prose longer than three sentences. Turn them into bullets or steps.
3. Search for the banned words above, for em dashes, and for "not just".
4. For every adjective, ask whether a fact could replace it. If not, cut it.
5. Does each claim have its limit nearby?
6. Are the install steps copy-pasteable and in the order a person does them?
7. Is there at least one line that sounds like a specific person wrote it? If not, ask for one.
8. Do the links, versions and file names still match the repo?

Report what you changed and what you could not check. Never invent features, numbers, quotes or reasons.

## Sources

The study notes live outside the repo while the project decides where to keep them: structure (`readme-study-cli.md`, `-apps.md`, `-libs.md`) and tells (`readme-aitells-cli.md`, `-apps.md`, `-libs.md`).
