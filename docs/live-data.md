# Live data: the T3 Code WebSocket and settled threads

Two spikes for the v0.6.0 Live data milestone. Both decide what the pet can do with T3 Code's own
server, as opposed to the read-only SQLite poller in `src/status/`.

- Spike #24: can a T3 Code server client be written, and what does it take?
- Spike #54 (part): what "settled" means for a thread, and can the pet read it?

Checked against T3 Code's server source and a locally running server (default port 3773) on
29/11/2026. T3 Storage and wire protocol are private and can change in any update; this document is
a snapshot, not a contract.

## Decision

| Question | Decision |
|---|---|
| Can a client be written **without** the Effect libraries? | **Yes.** The WebSocket speaks plain newline-delimited JSON: each frame is one `_tag`-discriminated object. No Effect runtime is needed on the wire. |
| Should we depend on the Effect libraries anyway? | **No.** The server's Effect packages are server internals; the wire format is the stable part. A small, dependency-free client in `src/status/` is simpler to ship than pulling `effect` + `@effect/platform-node` into a plain-JS Electron app. |
| Can a local app connect with **no user secret**? | **No, not cleanly.** Every route needs a credential: a session cookie, a bearer access token, or a short-lived WebSocket ticket. Minting the first token is a one-time owner action. Details below. |
| Is there a supported way to **settle** a thread? | **Yes.** The `thread.settle` orchestration command. It needs the same WebSocket connection, so it inherits the auth requirement. The **read** of settled state needs none: it is a column in `statev2.sqlite`. |

Consequences for the milestone:

- **#23 (WebSocket source):** buildable without Effect. But it needs a pairing step the owner runs
  once (mint a bearer token), because there is no secret-free local handshake. Built as an optional
  source, off by default, database poller still the default.
- **#25 (stop a run, send a follow-up):** same WebSocket, same pairing. Both are `dispatchCommand`
  calls (`run.interrupt`, `message.dispatch`). Not built here; it depends on #23 being on.
- **#54 (settled threads leave the card stack):** done as a **read-only** filter in `src/status/`.
  Dismissing a card stays local. Settling from the pet is a swipe to the right on a connected pet
  (#252).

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
`latestRunStopRequested`, `pendingBackgroundTasks`, `pendingGuestMessageCount`, `settledOverride`,
`settledAt`, `unsettledAt`, `snoozedUntil`, `snoozedAt`, `lastVisitedAt`, `archivedAt`, `deletedAt`,
`title`, `pinnedAt`, and more.

`pendingRuntimeRequest` is a summary: `{ id, kind, createdAt, blocking?, userOnly? }`. Its `kind` is a
provider request kind or `dynamic_tool_call | user_input | auth_refresh`; `user_input` is a question,
and anything else that is pending is an approval or other request. A snoozed thread's rules read it
straight from this field (`docs/cards.md` has the full mapping from T3's client fields to this shell).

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

**`thread.snooze`** (request/response, same envelope) — snooze a thread in T3 Code (#253):

```js
{ type: "thread.snooze", commandId, threadId, snoozedUntil }
```

`snoozedUntil` is an ISO timestamp. T3's own client sends `9999-12-31T23:59:59.000Z` for "until I
wake it", and so does the pet. The pet sends it from a finished card's snooze menu. A related `thread.unsnooze` (`reason: "user"`) wakes it; the pet does
not send that, because a snoozed thread has no card to wake it from.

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

The WebSocket path a desktop-style client uses:

1. **Pair once.** Mint a bearer token, a one-time owner action:
   `t3 auth pairing create --ttl 30d` (optionally `--scopes`, `--json`;
   `t3 auth pairing create --token-only` prints just the token). This prints a pairing token and,
   by default, a ready `/pair#token=...` link. **The pet cannot run this itself**: the CLI mints the
   token through an in-process `AuthAccessWriteScope` session, not something a third-party process
   can obtain without a secret.
2. **Keep the token** and send it on every session request.
3. **Mint a short-lived ticket** per connection:
   `POST /api/auth/websocket-ticket/rpc` with `Authorization: Bearer <token>` returns
   `{ ticket, expiresAt }`.
4. **Upgrade** `/ws?orchestrationProtocol=2&wsTicket=<ticket>`.

Scopes: `subscribeShell` needs `orchestration:read`; `dispatchCommand` needs
`orchestration:operate`. The default `t3 auth pairing create` grants `AuthStandardClientScopes`,
which include both, so one default token is enough.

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
reads, through `src/status/queries.js`, so the settled filter lives there too, behind the
`StatusSource` interface:

- `finishedRuns` skips runs on settled threads, so they never become cards.
- `computeStatus` and its helper queries skip settled threads, so a settled thread that happens to
  have a stale `running` row does not show as the live card.

Older T3 builds may not have these keys; `json_extract` returns null, so the filter treats a thread
with no settled state as active. That keeps the SQLite path working across versions.

### Is there a supported way to settle from the pet?

Yes: `thread.settle` through `dispatchCommand` (above), over the WebSocket connection and its bearer
token (#23). Swiping a card to the right sends it with the card's run as `expectedLatestRunId`
(#252). The card is hidden while the answer is on its way, dismissed on success, and brought back
with the reason on a refusal, a timeout or a dropped connection. The x and a swipe to the left stay
local (the `cards.json` dismissed mark).

## Risks

1. **The wire format and method names are unstable.** They are Effect RPC internals and T3 Code's
   private protocol (`ORCHESTRATION_PROTOCOL_VERSION = 2` today). A version bump changes or breaks
   the client. Same class of risk as the SQLite reading, but a wider surface. Keep every method name,
   frame shape and status string in `src/status/`, behind `StatusSource`, so a break is a one-file
   fix; handle `426` by falling back to the database poller.
2. **Auth is the real gate.** A third-party process cannot get a token without an owner action. If
   the owner must paste a token once, #23 is "off by default until a token is set", not "works
   automatically". Tokens can expire (`--ttl`); the app must handle a `401` by falling back, not by
   spinning.
3. **`message.dispatch` has many required fields** (`createdBy`, `creationSource`, `dispatchMode`,
   `messageId`, `attachments`, command envelope). Sending a follow-up is more than a `text` field; #25 must build
   the full command exactly as the desktop client does, and test it against a real server.
4. **Settled state is auto-managed.** Filtering settled threads also hides threads T3 settled by
   itself after inactivity, not only ones you dismissed. That matches "done and moved on", but it
   means the card stack is not purely a record of recent runs.
5. **Read-only boundary holds.** None of the above writes anything under `~/.t3`. The settled filter
   is a SELECT. Settling a thread in T3 Code only happens through the server's own command, never by
   editing the database.

## As built: the optional live source (#23)

`src/status/` now implements this spike:

- **`ws-frames.js`** — the frame shapes above, the ticket reader, and `ShellModel`, which turns the
  `subscribeShell` snapshot and deltas into the pet's status. Pure functions and a model; no socket.
- **`live-source.js`** — `LiveStatusSource`, a second `StatusSource` built on `subscribeShell`. It
  mints a ticket, opens `/ws?orchestrationProtocol=2&wsTicket=…`, subscribes, and reconnects with
  backoff (1 s doubling to 30 s; a refused token backs straight off to 30 s). A 401, a `426`, a
  dropped socket or a failed `Exit` all leave it "not connected".
- **`fallback-source.js`** — `createFallbackSource` runs the database poller and the live source
  together. The poller is the default; the live status wins while the socket is connected, and the
  polled status is what the pet shows whenever the live one is not (no token, refused, dropped,
  reconnecting). A live "idle" never overrides a polled "working", so a gap in the socket's state
  does not make a running thread look idle.
- **Token** — `src/main/token-store.js` stores the pairing token with Electron's `safeStorage`
  (DPAPI on Windows) in `t3-token.bin` in the app's userData folder, never in `settings.json`, never
  in `~/.t3`, never logged, and never sent to a renderer. `T3PET_T3_TOKEN`, for a test run, is used
  when set and never written.
- **Pairing UI** — Settings > Connection: paste a token, see connected / connecting / failed, replace
  or unpair. The window sees only the state, never the token.

## As built: stop and follow-up (#25)

Both are `orchestration.dispatchCommand` calls over the same connection #23 opens. The command
builders are pure functions in `ws-frames.js` (`interruptCommand`, `messageDispatchCommand`, tested
against the recorded shapes); `LiveStatusSource.interrupt` / `.dispatch` wrap them in a Request and
resolve on the `Exit`. The card gets a Stop button (`run.interrupt`, for the thread's active run) and
a follow-up field (`message.dispatch`); both exist only while the socket is connected. The renderer
sends the card's opaque thread token, never an id.

`messageDispatchCommand` checked against T3's contract (#133): `createdBy` and `creationSource`
default to `user` and `web` (the spike's guess of `desktop` is not in the contract's enum), and
`dispatchMode` defaults to `start_immediately`, which is what T3's web client sends for a plain
message (`startThreadTurn` in `packages/client-runtime/src/operations/commands.ts`). The builder also
takes `queue_after_active` and `steer_active` (with `targetRunId`) for #125, and throws a
`RangeError` for anything else, so a bad value fails before it reaches the server.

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

The web client does not send the contract's `steer_active` (it needs a `targetRunId`) for a steer; the
pet follows the web client. `ws-frames.js` has `followUpDispatch('queue' | 'steer')` for the two rows,
and `messageDispatchCommand` takes an optional `deliveryIntent` (`auto`, `steer` or `restart`, as in the
contract). `LiveStatusSource.dispatch({ followUp })` uses them, and refuses unless the shell says the
thread has an active run, so a message is never queued or steered into a thread that has stopped.

T3's own Enter key follows its `followUpBehavior` client setting (`queue` or `steer`; Steer by default
in T3). The pet cannot read that, so it has its own Settings > Keyboard > Follow-up behaviour (`followUp`
in `settings.json`, Queue by default); Ctrl+Enter does the other action.

**Queue count.** The thread shell that `orchestration.subscribeShell` streams (`OrchestrationV2ThreadShell`)
has no queued-message count: only `status`, `activeRunId`, `latestRunId`, `pendingRuntimeRequest` and
similar. T3's web client reads queued runs from the per-thread projection
(`deriveThreadQueueWorkflowState` in `packages/client-runtime/src/state/threadWorkflows.ts`), a separate
subscription the pet does not open. So the live card does not show "N queued". Showing it would need a
thread-detail subscription per live thread.

Not used: `queued-run.cancel`, `queued-run.edit`, `queued-run.reorder` and
`queued-message.promote-to-steer` (the user manages the queue in T3 Code).

## As built: snoozed threads (#111)

T3 Code's client hides a snoozed thread behind the same rules both status paths now use
(`packages/client-runtime/src/state/threadSettled.ts`, ported in `src/shared/snooze.js`). The pet
reads the fields above and treats an asleep thread like a settled one: no card, not unread, never the
live card; a hand-raise wakes it, and a woken thread shows its latest card with a "Woke" chip
(`docs/cards.md` has the rules and the field mapping).

- **Live path.** The shell carries `snoozedUntil`, `snoozedAt` and `lastVisitedAt`. The model keeps
  each snoozed thread's facts and re-reads them at the current time when it is asked, so a timer
  that passes with no frame still wakes the thread. `LiveStatusSource` emits a `snooze` event per
  thread that goes to sleep, wakes or stops being snoozed, and sets one timer for the earliest
  future `snoozedUntil` (`nextWakeIn`), so the wake is noticed without waiting for the shell.
- **Poller path.** The same keys live in `payload_json` (`$.snoozedUntil`, `$.snoozedAt`,
  `$.lastVisitedAt`), the same place as `settledAt`. `snoozeState` reads the snoozed threads (a
  single query, returning nothing when none are snoozed) and filters them out of `computeStatus`
  and `finishedRuns`, with the run failure, the request kind and the guest count mapped from the
  projection tables. The poller emits the same `snooze` events.
- **No subagent signal.** The wire shell has no `pendingSubagentRequest`, and the pet treats a
  listed thread as a top-level one; a subagent waiting on you still shows through its own thread.
