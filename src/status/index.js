// The only entry point the rest of the app should import from src/status/.
// createStatusSource is the database poller on its own (the default). createLiveStatusSource builds
// the optional WebSocket source (#23); the main process pairs it with the poller through
// createFallbackSource, so the poller remains the source whenever the socket is not connected.
'use strict';
const { PollingStatusSource } = require('./t3-status');
const { LiveStatusSource } = require('./live-source');
const { createFallbackSource } = require('./fallback-source');

function createStatusSource(options) {
  return new PollingStatusSource(options);
}

function createLiveStatusSource(options) {
  return new LiveStatusSource(options);
}

// poller plus an optional live source (null when no token is paired).
function createPairedStatusSource({ poller, live, log } = {}) {
  return createFallbackSource({ poller, live, log });
}

module.exports = { createStatusSource, createLiveStatusSource, createPairedStatusSource };
