# Live data: the T3 Code WebSocket and settled threads

What the pet can do with T3 Code's own server, as opposed to the read-only SQLite poller. It began as
two spikes, both now shipped in the Rust app:

- Spike #24: can a T3 Code server client be written, and what does it take?
- Spike #54 (part): what "settled" means for a thread, and can the pet read it?

Checked against T3 Code's server source and a locally running server (default port 3773) on
29/11/2026. T3 Storage and wire protocol are private and can change in any update; this document is
a snapshot, not a contract. The protocol notes are still useful; findings written for the Electron
port are labelled historical.

The Rust build lives in `crates/t3pet-status` (`live/`, `fallback.rs`, `pairing.rs`, `token.rs`),
`crates/t3pet-ui` (the Connection pane and the reply bar) and `crates/t3pet-app` (`live_service.rs`).
The token is encrypted with DPAPI in `%APPDATA%/t3-pet/t3-token.bin`, never under `~/.t3` and never
in `settings.json`.

## Decision

| Question | Decision |
|---|---|
| Can a client be written **without** the Effect libraries? | **Yes.** The WebSocket speaks plain newline-delimited JSON: each frame is one `_tag`-discriminated object. No Effect runtime is needed on the wire. |
| Should we depend on the Effect libraries anyway? | **No.** The server's Effect packages are server internals; the wire format is the stable part. Small clients in `crates/t3pet-status/src/live/` are simpler to ship than pulling `effect` + `@effect/platform-node` into the app. |
| Can a local app connect with **no user secret**? | **No, not cleanly.** Every route needs a credential: a session cookie, a bearer access token, or a short-lived WebSocket ticket. Minting the first token is a one-time owner action. Details below. |
| Is there a supported way to **settle** a thread? | **Yes.** The `thread.settle` orchestration command. It needs the same WebSocket connection, so it inherits the auth requirement. The **read** of settled state needs none: it is a column in `statev2.sqlite`. |

Consequences, as built:

- **WebSocket source:** built as an optional source in `crates/t3pet-status/src/live/`, after the
  owner pastes a bearer session token once. The database poller stays the default and keeps working
  without it; `fallback.rs` combines the two.
- **Stop a run, send a follow-up:** built on the same WebSocket as `dispatchCommand` calls
  (`run.interrupt`, `message.dispatch`), with the Connection pane, Stop button and reply/follow-up
  bar in the Rust app.
- **Settled threads leave the card stack:** a **read-only** filter in `crates/t3pet-status`. The pet
  does not call `thread.settle`: dismissing a card still only hides it locally. The command is
  available on the same socket if that is wired up later.


## The protocol

### Endpoint and handshake

```
GET /ws?orchestrationProtocol=2&wsTicket=<ticket>
Upgrade: websocket
```

- `/ws` requires the query parameter `orchestrationProtocol=2`. Without it the server answers
  `426` with `orchestration_protocol_incompatible` (verified against the local server).
- The upgrade must be authenticated. With no credential the server answers `401`
  `{"_tag":"EnvironmentAuthInvalidError","code":"auth_invalid","reason":"missing_credential"}`
  (verified).
- After the upgrade, both sides exchange JSON frames. Each frame is a single JSON object with a
  `_tag` field. `RpcSerialization.layerJson` is used, so a frame is exactly one JSON value; the
  WebSocket message boundary is the frame boundary (no newline framing needed).

### Frames (Effect RPC wire format)

Client to server:

| `_tag` | Shape | Meaning |
|---|---|---|
| `Request` | `{ _tag, id, tag, payload, headers }` | Call a method. `tag` is the method name. |
| `Ack` | `{ _tag, requestId }` | Acknowledge a stream message. |
| `Interrupt` | `{ _tag, requestId }` | Cancel an in-flight request (including a stream). |
| `Eof` | `{ _tag }` | No more messages. |
| `Ping` | `{ _tag }` | Keepalive. |

Server to client:

| `_tag` | Shape | Meaning |
|---|---|---|
| `Chunk` | `{ _tag, requestId, values: [...] }` | Stream values (the answer to a `stream: true` method). |
| `Exit` | `{ _tag, requestId, exit }` | Request finished. `exit` is `{_tag:"Success", value}` or `{_tag:"Failure", cause:[...]}`. |
| `Defect` | `{ _tag, ... }` | A defect that fails in-flight requests. |
| `Pong` | `{ _tag }` | Keepalive reply. |
| `Request` | as above | The server can call the client too (rare; not needed for the pet). |

A plain request/response method sends `Request`, receives one `Exit`. A streaming method
(`stream: true`) sends `Request`, receives zero or more `Chunk`s, then one `Exit`.

### The three calls the pet needs

**`orchestration.subscribeShell`** (streaming) — the whole thread list as a snapshot, then deltas.

Input (all optional): `{ afterSequence?, httpSnapshotFallback?, knownProjectIdentities?,
requestCompletionMarker?, omitIdleSubagents?, omitOlderSettled? }`. Send `{}`.

Stream items (each has `kind`):

| `kind` | Carries |
|---|---|
| `snapshot` | `snapshot: { schemaVersion, snapshotSequence, threads: [ThreadShell], archivedThreads: [ThreadShell], projects: [...] }` |
| `thread.updated` | `sequence, location: "active" \| "archive", thread: ThreadShell` |
| `thread.removed` | `sequence, location, threadId` |
| `project.updated` / `project.removed` | project changes (not needed) |
| `synchronized` | end of the initial catch-up |
| `snapshot-required` | load the HTTP snapshot, then resubscribe (only if `httpSnapshotFallback` was set) |

A `ThreadShell` carries the live state directly, so the pet can build its status from these items
without reading the database:
`status` (`"idle"` or a run status), `activityRunStatus` (`preparing | starting | running | waiting`
or null), `activeRunId`, `latestRunId`, `latestRunCompletedAt`, `pendingRuntimeRequest`,
`latestRunStopRequested`, `pendingBackgroundTasks`, `settledOverride`, `settledAt`, `unsettledAt`,
`archivedAt`, `deletedAt`, `title`, `pinnedAt`, `snoozedUntil`, and more.

**`orchestration.dispatchCommand`** (request/response) — the one mutating call.

Input is the `OrchestrationV2Command` union. The pet needs two variants:

```js
// Stop a run (#25)
{ type: "run.interrupt", commandId, threadId, runId, reason?, holdQueue? }
//   commandId: a fresh UUID; runId: the run to stop (e.g. ThreadShell.activeRunId)

// Send a follow-up message (#25)
{ type: "message.dispatch", commandId, threadId, messageId, text, attachments,
  createdBy, creationSource, dispatchMode, ... }
//   messageId: a fresh UUID; attachments: [] when there are none;
//   createdBy ("user" | "agent" | "system") and creationSource ("web" | "mobile" | "mcp" |
//   "provider" | "server") are required; dispatchMode is required too: { type: "start_immediately" }
//   for an idle thread (what T3's web client sends), { type: "queue_after_active" }, or
//   { type: "steer_active", targetRunId }. The pet sends "user" and "web".
```

Output: `{ sequence }`. Every command needs a client-generated `commandId`, used to deduplicate and
to correlate the events it causes.

**`thread.settle`** (request/response, same `dispatchCommand` envelope) — settle a thread in T3 Code:

```js
{ type: "thread.settle", commandId, threadId, settledAt?, expectedLatestRunId? }
```

A related `thread.unsettle` (`reason: "user"`, optional `restoreUnsettledAt`) exists too.

### Run status values

`OrchestrationV2RunStatus`:
`preparing`, `queued`, `starting`, `running`, `waiting`, `completed`, `interrupted`, `failed`,
`cancelled`, `rolled_back`.

A `ThreadShell.status` is `"idle"` plus those run statuses. The "live" ones are
`queued`, `preparing`, `starting`, `running`, `waiting`; the pet's "working" maps to the first four,
"waiting" to `waiting` with a `pendingRuntimeRequest`. Terminal ones that mean a finished turn are
`completed` and `failed` (matching what the SQLite poller already treats as cards); `interrupted`,
`cancelled` and `rolled_back` end a run without producing a card today.

## Authentication

No route on the server accepts an unauthenticated local connection; loopback is not a trust
boundary. The accepted credential is one of:

- a **session cookie** (browser sessions, same-origin only), or
- a **bearer access token** (`Authorization: Bearer <token>`), or
- a **WebSocket ticket** in the query string, minted over authenticated HTTP.

The supported path for the pet is a **bearer session token**. T3 Code 0.1.14 and later advertise
only `authorization_code` at `/oauth/mcp/token`, and refuse the old `/oauth/token` token exchange and
their `/pair` links. On such a server:

1. **Get a bearer session token once.**
   `t3 auth session issue --token-only --ttl 30d --scope orchestration:read --scope orchestration:operate`,
   then paste the printed token into Settings > Connection. **The pet cannot run this itself:** the
   CLI mints the token through an in-process `AuthAccessWriteScope` session, not something a
   third-party process can obtain without a secret.
2. **Keep the token** and send it on every session request. The Rust app stores it DPAPI-encrypted in
   `%APPDATA%/t3-pet/t3-token.bin`; the Electron build used its `safeStorage` wrapper for the same
   file. It is never in `settings.json`, never under `~/.t3` and never logged.
3. **Mint a short-lived ticket** per connection:
   `POST /api/auth/websocket-ticket/rpc` with `Authorization: Bearer <token>` returns
   `{ ticket, expiresAt }`.
4. **Upgrade** `/ws?orchestrationProtocol=2&wsTicket=<ticket>`.

Older T3 Code instead printed a pairing token and a ready `/pair#token=...` link from
`t3 auth pairing create`. The client keeps that fallback: it exchanges such a token once and then
probes the ticket endpoint. It refuses the old exchange with HTTP 400 on 0.1.14 and later, so a
`/pair` link from an older server only works against that older server.

Scopes: `subscribeShell` needs `orchestration:read`; `dispatchCommand` needs
`orchestration:operate`. The command above requests both, so one token is enough.

Storage note: `auth_sessions` (in `statev2.sqlite`) stores no token column, so a valid session
token cannot be harvested from the database. `auth_pairing_links` holds one-time pairing credentials
that can be redeemed; reading one from the database would mean writing a test that walks T3 storage
looking for secrets. The pet will not do that; the owner supplies a token explicitly.

## Settled threads (#54)

### What "settled" means

A thread is **settled** when its T3 Code state says so. T3 Code moves a thread to the "settled" side
of the list when it is done and you have moved on; it is the sidebar's "done, not active" bucket. On
this machine 1161 of 1228 threads are settled, so most are.

Two pieces of state, per thread, in `payload_json`:

- `settledOverride`: `"settled"` or `"active"` (or null for old threads).
- `settledAt` / `unsettledAt`: ISO timestamps of the last settle and the last un-settle.

A thread is **effectively settled** when it was settled more recently than it was last un-settled:
`settledAt` is set and (`unsettledAt` is null or `settledAt > unsettledAt`). Un-settling
(`thread.unsettle`) sets `settledOverride` to `"active"`.

T3 Code sets most of these itself by **auto-settle** (a rule that settles a thread some days after
its last activity; `autoSettleDisabledAt` opts a thread out). Auto-settle values are indistinguishable
from a manual settle in the stored data, and for the pet's purpose they are the same thing: the user
is done with the thread.

### Where it is stored, and how the pet reads it

In `statev2.sqlite`, `orchestration_v2_projection_threads.payload_json`, as the JSON keys above
(`settledOverride`, `settledAt`, `unsettledAt`). Read with
`json_extract(payload_json, '$.settledAt')` etc. This is the same table and file the poller already
reads, through `crates/t3pet-status/src/queries.rs`, so the settled filter lives there too, behind
the `StatusSource` interface:

- `finishedRuns` skips runs on settled threads, so they never become cards.
- `computeStatus` and its helper queries skip settled threads, so a settled thread that happens to
  have a stale `running` row does not show as the live card.

Older T3 builds may not have these keys; `json_extract` returns null, so the filter treats a thread
with no settled state as active. That keeps the SQLite path working across versions.

### Is there a supported way to settle from the pet?

Yes: `thread.settle` through `dispatchCommand` (above). It needs the WebSocket connection and its
bearer token, both shipped. The pet does not use it yet: **dismissing a card stays local** (the
`cards.json` dismissed mark). It hides the card; it does not settle the thread in T3 Code. The
command is available on the same socket if the x is wired to it later.

## Risks

1. **The wire format and method names are unstable.** They are Effect RPC internals and T3 Code's
   private protocol (`ORCHESTRATION_PROTOCOL_VERSION = 2` today). A version bump changes or breaks
   the client. Same class of risk as the SQLite reading, but a wider surface. Keep every method name,
   frame shape and status string in `crates/t3pet-status/src/live/`, behind `StatusSource`, so a
   break is a one-file fix; handle `426` by falling back to the database poller.
2. **Auth is the real gate.** A third-party process cannot get a token without an owner action. The
   live source is off by default until a token is set, not "works automatically". Tokens can expire
   (`--ttl`); the app handles a `401` by falling back, not by spinning.
3. **`message.dispatch` has many required fields** (`createdBy`, `creationSource`, `dispatchMode`,
   `messageId`, `attachments`, command envelope). Sending a follow-up is more than a `text` field;
   the builder must send the full command exactly as the desktop client does. It does, and the
   shapes are tested, but only against a real server does that prove useful.
4. **Settled state is auto-managed.** Filtering settled threads also hides threads T3 settled by
   itself after inactivity, not only ones you dismissed. That matches "done and moved on", but it
   means the card stack is not purely a record of recent runs.
5. **Read-only boundary holds.** None of the above writes anything under `~/.t3`. The settled filter
   is a SELECT. Settling a thread in T3 Code only happens through the server's own command, never by
   editing the database.

## As built: the optional live source (#23)

The Rust port implements this spike in `crates/t3pet-status`:

- **`live/frames.rs`** — the frame shapes above, the ticket reader, and the command builders. Pure
  functions and values; no socket.
- **`live/shell.rs`** — `ShellModel`, which turns the `subscribeShell` snapshot and deltas into the
  pet's status.
- **`live/source.rs` and `live/transport.rs`** — `LiveStatusSource`, a second `StatusSource` built on
  `subscribeShell`. It mints a ticket, opens `/ws?orchestrationProtocol=2&wsTicket=…`, subscribes,
  and reconnects with backoff (1 s doubling to 30 s; a refused token backs straight off to 30 s). A
  401, a `426`, a dropped socket or a failed `Exit` all leave it "not connected".
- **`fallback.rs`** — `FallbackStatusSource` runs the database poller and the live source together.
  The poller is the default; the live status wins while the socket is connected, and the polled
  status is what the pet shows whenever the live one is not (no token, refused, dropped,
  reconnecting). A live "idle" never overrides a polled "working", so a gap in the socket's state
  does not make a running thread look idle.
- **`token.rs` and `pairing.rs`** — `TokenStore` saves the pairing token with DPAPI in `t3-token.bin`
  in `%APPDATA%/t3-pet`, never in `settings.json`, never in `~/.t3`, never logged, and never sent to
  the UI. `T3PET_T3_TOKEN`, for a test run, is used when set and never written.
- **`crates/t3pet-app/src/live_service.rs`** — wires the poller, the live source and the saved
  pairing together, and rebuilds the live source when the pairing changes.
- **Pairing UI** — Settings > Connection in `crates/t3pet-ui`: paste a bearer session token, or an
  older pairing link. A bare token is probed against the ticket endpoint first, and a link is
  exchanged first (the old grant), then probed. The pane shows connected / connecting / failed,
  replace or unpair, and never sees the token.

## As built: stop and follow-up (#25)

Both are `orchestration.dispatchCommand` calls over the same connection #23 opens. The command
builders are pure functions in `live/frames.rs` (`interrupt_command`, `message_dispatch_command`,
tested against the recorded shapes); `LiveStatusSource::interrupt` / `::dispatch` wrap them in a
Request and resolve on the `Exit`. The card gets a Stop button (`run.interrupt`, for the thread's
active run) and a follow-up bar (`message.dispatch`) in `crates/t3pet-ui`; both exist only while the
socket is connected. The overlay gets the card's opaque thread token, never an id.

`message_dispatch_command` checked against T3's contract (#133): `createdBy` and `creationSource`
default to `user` and `web` (the spike's guess of `desktop` is not in the contract's enum), and
`dispatchMode` defaults to `start_immediately`, which is what T3's web client sends for a plain
message (`startThreadTurn` in `packages/client-runtime/src/operations/commands.ts`). The builder also
takes `queue_after_active` and `steer_active` (with `targetRunId`) for #125, and returns a
`CommandError` for anything else, so a bad value fails before it reaches the server.

## As built: queue and steer on the live card (#125)

What T3 Code's own web client sends for a message to a thread whose run is going, read from
`pingdotgg/t3code` (`packages/client-runtime/src/operations/commands.ts`, `startThreadTurn`, with the
contract in `packages/contracts/src/orchestrationV2.ts`, the `message.dispatch` struct; the choice of
mode in `apps/web/src/components/ChatView.logic.ts` and `apps/web/src/components/chat/composerCommandKey.ts`):

| Action | `dispatchMode` | `deliveryIntent` |
|---|---|---|
| Queue | `{ type: "queue_after_active" }` | left out |
| Steer | `{ type: "start_immediately" }` | `"steer"` |
| Reply on an idle thread (unchanged) | `{ type: "start_immediately" }` | left out |

The Electron pet followed the web client: `ws-frames.js` had `followUpDispatch('queue' | 'steer')` for
the two rows, `messageDispatchCommand` took an optional `deliveryIntent` (`auto`, `steer` or
`restart`, as in the contract), and `LiveStatusSource.dispatch({ followUp })` refused unless the
shell said the thread had an active run, so a message was never queued or steered into a stopped
thread. The Rust pet makes the same refusal check but sends the contract's `steer_active` with the
active run (see below), not `start_immediately` + `deliveryIntent`.

T3's own Enter key follows its `followUpBehavior` client setting (`queue` or `steer`; Steer by default
in T3). The pet cannot read that. The Electron app had its own Settings > Keyboard > Follow-up
behaviour; the Rust app does not expose that choice yet: Enter queues on a live card, Ctrl+Enter
steers, and Escape closes the bar.

**Queue count.** The thread shell that `orchestration.subscribeShell` streams (`OrchestrationV2ThreadShell`)
has no queued-message count: only `status`, `activeRunId`, `latestRunId`, `pendingRuntimeRequest` and
similar. T3's web client reads queued runs from the per-thread projection
(`deriveThreadQueueWorkflowState` in `packages/client-runtime/src/state/threadWorkflows.ts`), a separate
subscription the pet does not open. So the live card does not show "N queued". Showing it would need a
thread-detail subscription per live thread.

Not used: `queued-run.cancel`, `queued-run.edit`, `queued-run.reorder` and
`queued-message.promote-to-steer` (the user manages the queue in T3 Code).

## As built in Rust (milestone 8c)

The port keeps the wire shapes above and the same one-socket rule:

- **Builders.** `crates/t3pet-status/src/live/frames.rs` has `interrupt_command` and
  `message_dispatch_command` next to the frame shapes. A fresh UUID is made per command by the
  live source. `dispatch_mode` rejects `steer_active` without its run and refuses a mode the
  contract does not have (`CommandError`), so a bad value never reaches the socket.
- **Requests and answers.** `LiveStatusSource` queues a Stop or a send to the thread that owns
  the socket. That thread sends a `Request` and matches the `Exit` by request id, with a 5 s
  timeout (`LiveConfig::request_timeout_ms`); a dropped socket fails everything in flight. The
  answer arrives as `StatusEvent::Command`, and the streaming `subscribeShell` path (chunks,
  `Ack`, `Ping`/`Pong`) is untouched by a request in flight.
- **Who may write.** `LiveStatusSource::interrupt(thread, run)` and
  `dispatch(thread, text, FollowUp, target)` refuse unless the shell has synchronised.
  `FallbackStatusSource` and `LiveService` forward that refusal; the database poller still
  cannot write anything.
- **The card's run.** `LiveCard` carries the active run id (from the shell's `activeRunId`,
  else its latest run), so Stop and a Steer name the run without a second status shape. A thread
  that has ended has no live card, so no old run id leaks out.
- **The overlay.** The live card has Stop and, while it works, Message; a completed card has
  Reply. The bar's field is the app's `TextEdit` reached through a lens, so typing and the
  caret never live in the view's copy. Enter sends the card's primary action (Reply, or Queue on a
  live card), Ctrl+Enter steers, Escape closes. The overlay takes the keyboard only while the bar
  is open (`KeyPolicy::OnDemand` with `request_keys` / `release_keys`), and the hover-scoped
  card shortcuts step aside until it closes.
- **Steer shape.** This milestone follows the task: Steer sends the contract's
  `{ type: "steer_active", targetRunId }`, with the active run the shell gave the card. The
  Electron app sent `start_immediately` + `deliveryIntent: "steer"` instead (above); both are
  in the contract's union, and the Rust port uses the one that names the run it steers.