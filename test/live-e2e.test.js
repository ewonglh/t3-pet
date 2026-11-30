'use strict';
// End to end over a real socket: the live source against a local fake of T3 Code's server
// (test/fake-server.js), which speaks the same ticket, upgrade and frame shapes. No token of the
// owner's, no T3 Code, nothing under ~/.t3.
const test = require('node:test');
const assert = require('node:assert/strict');
const { startFakeServer } = require('./fake-server');
const { LiveStatusSource } = require('../src/status/live-source');
const F = require('../src/status/ws-frames');

function waitFor(check, { ms = 2000, step = 10 } = {}) {
  return new Promise((resolve, reject) => {
    const start = Date.now();
    const tick = () => {
      if (check()) return resolve();
      if (Date.now() - start > ms) return reject(new Error('timed out waiting'));
      setTimeout(tick, step);
    };
    tick();
  });
}

// T3 Code sends the synchronized marker only to a client that asks for it (requestCompletionMarker).
const completionMarker = (frame) => (frame.payload && frame.payload.requestCompletionMarker === true ? [{ kind: 'synchronized' }] : []);

// The script every connection runs: answer the subscribe request with a snapshot, then send
// whatever `script` pushes. Mirrors subscribeShell: one Chunk with the snapshot, then synchronized.
function serveShell(api, { threads = [], then = [] } = {}) {
  api.onFrame = (frame) => {
    if (frame && frame._tag === 'Request' && frame.tag === F.TAGS.subscribeShell) {
      api.send({ _tag: 'Chunk', requestId: frame.id, values: [{ kind: 'snapshot', snapshot: { snapshotSequence: 1, threads, archivedThreads: [] } }, ...completionMarker(frame)] });
      for (const value of then) api.send({ _tag: 'Chunk', requestId: frame.id, values: [value] });
    }
  };
}

test('connect, take the shell, and report live activity over a real socket', async () => {
  const server = await startFakeServer({
    onSocket: (api) => serveShell(api, {
      threads: [{ threadId: 'a', title: 'Build it', status: 'running', activeRunId: 'r1' }],
      then: [{ kind: 'thread.updated', sequence: 2, thread: { threadId: 'a', title: 'Build it', status: 'completed', latestRunId: 'r1', latestRunCompletedAt: new Date().toISOString() } }],
    }),
  });
  const src = new LiveStatusSource({ token: 'anything', baseUrl: server.url, log: () => {} });
  const activities = [];
  const runs = [];
  src.onActivityChange((s) => activities.push(s.state));
  src.onRunCompleted((r) => runs.push(r.runId));
  try {
    src.start();
    await waitFor(() => src.mode === 'live');
    await waitFor(() => runs.length === 1);
    assert.equal(server.requests[0].url, '/api/auth/websocket-ticket/rpc');
    assert.match(server.requests[0].auth, /^Bearer /);
    assert.ok(server.requests.some((r) => r.url.includes('orchestrationProtocol=2') && r.url.includes('wsTicket=test-ticket')));
    assert.deepEqual(activities.slice(0, 2), ['working', 'done']);
    assert.deepEqual(runs, ['r1']);
  } finally {
    src.stop();
    await server.stop();
  }
});

test('a token the server refuses (401 at the ticket) goes to error and backs off, not live', async () => {
  const server = await startFakeServer({ bearer: 'the-right-token' });
  const src = new LiveStatusSource({ token: 'the-wrong-token', baseUrl: server.url, log: () => {} });
  const modes = [];
  src.onModeChange((m) => modes.push(m));
  try {
    src.start();
    await waitFor(() => modes.includes('error'));
    assert.equal(src.connected, false);
    assert.equal(server.sockets.length, 0, 'no socket was opened');
  } finally {
    src.stop();
    await server.stop();
  }
});

test('a dropped connection reconnects and picks the shell up again', async () => {
  let connections = 0;
  const server = await startFakeServer({
    onSocket: (api) => {
      connections += 1;
      serveShell(api, { threads: [{ threadId: 'a', title: 'Work', status: 'running', activeRunId: 'r1' }] });
      if (connections === 1) setTimeout(() => api.close(), 50); // drop the first connection
    },
  });
  const src = new LiveStatusSource({ token: 'anything', baseUrl: server.url, log: () => {} });
  try {
    src.start();
    await waitFor(() => connections >= 2, { ms: 4000 });
    await waitFor(() => src.ready, { ms: 4000 });
    assert.equal(src.connected, true);
  } finally {
    src.stop();
    await server.stop();
  }
});

test('Stop and a follow-up go over the socket as dispatchCommand requests', async () => {
  const commands = [];
  const server = await startFakeServer({
    onSocket: (api) => {
      const shellThread = { threadId: 'a', title: 'Work', status: 'running', activeRunId: 'r1' };
      api.onFrame = (frame) => {
        if (!frame || frame._tag !== 'Request') return;
        if (frame.tag === F.TAGS.subscribeShell) {
          api.send({ _tag: 'Chunk', requestId: frame.id, values: [{ kind: 'snapshot', snapshot: { snapshotSequence: 1, threads: [shellThread], archivedThreads: [] } }, ...completionMarker(frame)] });
        } else if (frame.tag === F.TAGS.dispatchCommand) {
          commands.push(frame.payload);
          api.send({ _tag: 'Exit', requestId: frame.id, exit: { _tag: 'Success', value: { sequence: 42 } } });
        }
      };
    },
  });
  const src = new LiveStatusSource({ token: 'anything', baseUrl: server.url, log: () => {} });
  try {
    src.start();
    await waitFor(() => src.ready);
    const res = await src.interrupt({ threadId: 'a' });
    assert.deepEqual(res, { sequence: 42 });
    const sendRes = await src.dispatch({ threadId: 'a', text: 'keep going' });
    assert.deepEqual(sendRes, { sequence: 42 });
    assert.equal(commands.length, 2);
    assert.equal(commands[0].type, 'run.interrupt');
    assert.equal(commands[0].runId, 'r1');
    assert.equal(commands[1].type, 'message.dispatch');
    assert.equal(commands[1].text, 'keep going');
    assert.deepEqual(commands[1].attachments, []);
  } finally {
    src.stop();
    await server.stop();
  }
});
