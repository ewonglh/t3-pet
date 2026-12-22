# Voice replies: plan

Status (22/12/2026): plan only, issue #236. Nothing here is built. Facts marked "to test" have not been checked on a real machine.

## Recommendation

1. **First, test what the operating system already offers.** Windows has voice typing (Win+H), and macOS has Dictation. Both type into the focused text field of any app that supports it. If the reply bar accepts them, a line in `docs/usage.md` covers most of the need with no microphone code in the pet.
2. **If a button is still wanted, use an on-device Whisper model**, downloaded only when the user turns voice on. It is the one option that behaves the same on Windows, macOS and Linux, and no audio leaves the computer.
3. **Do not use an online speech service.** It needs an account or a key and sends audio off the machine, which the pet has never done.

## Where the speech-to-text runs

| Option | Audio leaves the machine | Cost to us | Main problem |
|---|---|---|---|
| OS voice typing (Win+H, macOS Dictation) | Depends on the user's OS settings | None | The reply bar must accept it (to test). No Linux equivalent |
| `Windows.Media.SpeechRecognition` | Yes for dictation, which uses Microsoft's online speech | Small | Microsoft documents it as needing package identity. The pet ships as a plain NSIS installer, so it has none |
| Apple Speech framework | No, if on-device recognition is required and the language supports it | Medium, Mac only | A second engine to maintain for one platform |
| Whisper on the device (whisper.cpp) | No | Largest | A model download, more CPU and memory while transcribing, and a C++ build on three systems |
| Online service | Yes | Medium | Account, key, running cost and a privacy change |

Whisper model downloads, from the whisper.cpp model listing: `base.en` is 142 MiB, or 57 MiB quantised (q5_1); `small.en` is 466 MiB, or 181 MiB quantised. Start the spike with `base.en-q5_1` and move up only if the text is poor. The English-only models are smaller in scope; other languages need the multilingual ones.

## Behaviour, if the button is built

- **Reply bar only**, not the card. It is where the text goes.
- **Tap to start, tap to stop.** Hold-to-talk is harder with a trackpad and keyboard. Stop by itself after 2 minutes.
- **The text goes into the field for review.** It is never sent by itself: a misheard reply to an agent can do real work.
- **While recording, the bar shows** a cancel X, a red dot with a timer, a level meter and a check, in place of the field, as T3 Code does. Text already typed is kept, and the new words are added after it.
- **Escape cancels** and throws the audio away. With reduced motion on, the level meter does not animate.
- **Empty or failed recording:** the field comes back as it was, with one line saying "Didn't catch that" or the reason.
- **No microphone, or access denied:** say so in the bar and offer to open the system's microphone settings. Do not ask again until the button is pressed.

## Privacy

- Voice is off until the user turns it on in Settings. Turning it on says the model's size and that audio stays on the computer.
- Audio is held in memory, never written to disk or a log, and dropped after transcription.
- The model is fetched over HTTPS from one fixed address and checked against a SHA-256 in the app, the same care as an update.
- The microphone is open only between start and stop.

## Spike, before any build

One day at most, ending with a decision written here:

1. Win+H and macOS Dictation in the reply bar: does the text arrive, and does the bar keep focus?
2. `base.en-q5_1` on a typical Windows laptop: time to transcribe 10 seconds of speech, peak memory, and how much bigger the installer gets.
3. Ten real replies, with names of files and commands in them: how many need fixing by hand?

Go ahead with the button only if step 1 fails or is awkward, a 10-second clip takes under 3 seconds, and most replies need no more than one fix. These limits are proposals.

## Decisions for the owner

- Is Win+H enough, if it works in the reply bar?
- Is a download of about 60 MB acceptable for an optional feature?
- English only at first, or other languages from the start?

## Sources

- Microsoft, speech recognition for Windows apps: <https://learn.microsoft.com/en-us/windows/apps/develop/input/speech-recognition>
- Apple, `requiresOnDeviceRecognition`: <https://developer.apple.com/documentation/speech/sfspeechrecognitionrequest/requiresondevicerecognition>
- whisper.cpp models: <https://huggingface.co/ggerganov/whisper.cpp>
