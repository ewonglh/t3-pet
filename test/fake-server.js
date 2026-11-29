'use strict';
// A tiny fake of T3 Code's orchestration server, for tests: the ticket endpoint over HTTP and a
// WebSocket upgrade on /ws that speaks the frame shapes docs/live-data.md records. It implements
// just enough of RFC 6455 for text frames (no extensions, no fragmentation), so the live source can
// be checked end to end without T3 Code, a socket library or a token.
const http = require('node:http');
const crypto = require('node:crypto');

const GUID = '258EAFA5-E914-47DA-95CA-C5AB0DC85B11';

// One text frame, server to client (unmasked).
function encodeText(text) {
  const payload = Buffer.from(text, 'utf8');
  const len = payload.length;
  let head;
  if (len < 126) { head = Buffer.from([0x81, len]); }
  else if (len < 65536) { head = Buffer.alloc(4); head[0] = 0x81; head[1] = 126; head.writeUInt16BE(len, 2); }
  else { head = Buffer.alloc(10); head[0] = 0x81; head[1] = 127; head.writeBigUInt64BE(BigInt(len), 2); }
  return Buffer.concat([head, payload]);
}

// Reads masked client frames off a socket and calls onText for each.
function frameReader(socket, onText) {
  let buf = Buffer.alloc(0);
  socket.on('data', (chunk) => {
    buf = Buffer.concat([buf, chunk]);
    for (;;) {
      if (buf.length < 2) return;
      const opcode = buf[0] & 0x0f;
      const masked = (buf[1] & 0x80) !== 0;
      let len = buf[1] & 0x7f;
      let off = 2;
      if (len === 126) { if (buf.length < 4) return; len = buf.readUInt16BE(2); off = 4; }
      else if (len === 127) { if (buf.length < 10) return; len = Number(buf.readBigUInt64BE(2)); off = 10; }
      const maskLen = masked ? 4 : 0;
      if (buf.length < off + maskLen + len) return;
      const mask = masked ? buf.subarray(off, off + 4) : null;
      const data = Buffer.from(buf.subarray(off + maskLen, off + maskLen + len));
      if (mask) for (let i = 0; i < data.length; i += 1) data[i] ^= mask[i % 4];
      buf = buf.subarray(off + maskLen + len);
      if (opcode === 0x8) { socket.end(); return; }
      if (opcode === 0x1) onText(data.toString('utf8'));
    }
  });
}

// opts.ticket: what the ticket endpoint returns (a token string). opts.bearer: the only
// Authorization token accepted; anything else gets 401, as docs/live-data.md records.
// opts.onSocket(socket, api): the test's script for each connection; api.send(text) writes a
// frame, api.close() ends the socket.
// Returns { url, ticket, stop, sockets, requests }.
async function startFakeServer({ ticket = 'test-ticket', bearer = null, onSocket = () => {} } = {}) {
  const sockets = [];
  const requests = [];
  const server = http.createServer((req, res) => {
    requests.push({ method: req.method, url: req.url, auth: req.headers.authorization || '' });
    if (req.method === 'POST' && req.url === '/api/auth/websocket-ticket/rpc') {
      const auth = req.headers.authorization || '';
      const ok = bearer ? auth === `Bearer ${bearer}` : /^Bearer \S+/.test(auth);
      if (!ok) {
        res.writeHead(401, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ _tag: 'EnvironmentAuthInvalidError', code: 'auth_invalid', reason: 'missing_credential' }));
        return;
      }
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ticket, expiresAt: new Date(Date.now() + 60000).toISOString() }));
      return;
    }
    res.writeHead(404);
    res.end();
  });

  server.on('upgrade', (req, socket) => {
    requests.push({ method: 'GET', url: req.url, auth: '' });
    const url = new URL(req.url, 'http://127.0.0.1');
    const key = req.headers['sec-websocket-key'];
    if (!key || url.searchParams.get('orchestrationProtocol') !== '2' || url.searchParams.get('wsTicket') !== ticket) {
      socket.write('HTTP/1.1 426 Upgrade Required\r\nConnection: close\r\n\r\n');
      socket.destroy();
      return;
    }
    const accept = crypto.createHash('sha1').update(key + GUID).digest('base64');
    socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
    const api = { send: (text) => socket.write(encodeText(typeof text === 'string' ? text : JSON.stringify(text))), close: () => socket.destroy() };
    sockets.push(api);
    frameReader(socket, (text) => {
      let frame = null;
      try { frame = JSON.parse(text); } catch { /* ignore */ }
      api.received = api.received || [];
      if (frame) api.received.push(frame);
      if (api.onFrame) api.onFrame(frame);
    });
    onSocket(api, req);
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  return {
    url: `http://127.0.0.1:${port}`,
    ticket,
    sockets,
    requests,
    stop: () => new Promise((resolve) => {
      for (const s of sockets) { try { s.close(); } catch { /* gone */ } }
      server.closeAllConnections?.();
      server.close(() => resolve());
    }),
  };
}

module.exports = { startFakeServer, encodeText };
