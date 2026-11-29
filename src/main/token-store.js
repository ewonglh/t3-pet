// The pairing token for the live source (#23), encrypted with Electron's safeStorage (DPAPI on
// Windows) and written beside settings.json in Electron's userData folder, never under ~/.t3 and
// never in settings.json itself (which is JSON other code reads and the settings window sees).
//
// safeStorage is only available in the main process, and only after the app is ready, so this
// module takes the crypto functions in rather than requiring Electron itself: that keeps it
// testable under plain Node, using a stand-in cipher.
//
// The token is never logged and never sent to a renderer. What a renderer may see is a status
// ('connected', 'failed', 'not paired'), never any part of the token.
'use strict';
const fs = require('node:fs');

const TOKEN_FILE = 't3-token.bin';
const MAX_BYTES = 4096;

// crypto: { available(), encrypt(text) -> Buffer, decrypt(buffer) -> string }. Electron's
// safeStorage fits directly: encryptString returns a Buffer, decryptString takes one.
function createTokenStore({ file, crypto }) {
  return {
    // The saved token, or ''. A file that cannot be decrypted (a different Windows account, or a
    // corrupt write) is treated as no token, and removed so it cannot keep failing.
    read() {
      try {
        const buf = fs.readFileSync(file);
        if (buf.length > MAX_BYTES) { this.remove(); return ''; }
        const text = crypto.decrypt(buf);
        return typeof text === 'string' ? text.trim() : '';
      } catch {
        return '';
      }
    },

    // Save a token encrypted. Returns false when it could not be saved (no encryption available),
    // which the settings window shows as a failure rather than pretending it worked.
    write(token) {
      const text = typeof token === 'string' ? token.trim() : '';
      if (!text) { this.remove(); return true; }
      try {
        if (!crypto.available()) return false;
        const buf = crypto.encrypt(text);
        const tmp = `${file}.tmp`;
        fs.writeFileSync(tmp, buf, { mode: 0o600 });
        fs.renameSync(tmp, file);
        return true;
      } catch {
        return false;
      }
    },

    remove() {
      try { fs.unlinkSync(file); return true; } catch { return false; }
    },

    get file() { return file; },
  };
}

module.exports = { createTokenStore, TOKEN_FILE };
