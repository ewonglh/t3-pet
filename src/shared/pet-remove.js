// Removing an installed pet (#164, #165): the parts that run without Electron. That is the check
// that a pet's folder sits directly inside the pets folder, and the plan for the chosen pet and its
// saved settings once the folder is gone. The delete itself is in src/main/pets.js, which does the
// fs.realpathSync() calls whose answers this file is given, so a symlink or junction pointing out
// of ~/.petdex/pets or ~/.codex/pets can never pass.
'use strict';
const path = require('node:path');

// True when petReal names a folder directly inside rootReal, and not rootReal itself. Both are real
// paths (fs.realpathSync), so '..', a sibling, a folder one level deeper and another drive are all
// refused, and so is the pets root. Windows paths are compared without case, as the file system does.
function isDirectChild(rootReal, petReal) {
  if (typeof rootReal !== 'string' || typeof petReal !== 'string') return false;
  if (!rootReal || !petReal) return false;
  const lower = (v) => (process.platform === 'win32' ? v.toLowerCase() : v);
  const rel = path.relative(lower(rootReal), lower(petReal));
  if (!rel || path.isAbsolute(rel)) return false;
  if (rel === '..' || rel.startsWith('..' + path.sep) || rel.startsWith('../')) return false;
  return !rel.includes('/') && !rel.includes('\\'); // one segment: the pet's own folder
}

// What happens to settings after `key` is removed. switchToPip is true when it was the chosen pet.
// Its saved frame rate is dropped unless another installed pet still uses the same key: #130 keys
// frame rates by display name, and two pets can share a name. fpsKey is fpsKeyFor(name) for the pet
// being removed; otherFpsKeys is the same for every pet that stays. petFps is returned as a copy,
// so the caller can save it as it is. Returns { switchToPip, petFps, cleared }.
function planRemoval({ current, key, fpsKey, otherFpsKeys, petFps } = {}) {
  const switchToPip = !!key && current === key;
  const next = petFps && typeof petFps === 'object' ? { ...petFps } : {};
  const shared = Array.isArray(otherFpsKeys) && otherFpsKeys.includes(fpsKey);
  let cleared = false;
  if (fpsKey && !shared && Object.hasOwn(next, fpsKey)) {
    delete next[fpsKey];
    cleared = true;
  }
  return { switchToPip, petFps: next, cleared };
}

module.exports = { isDirectChild, planRemoval };
