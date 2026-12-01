'use strict'

const { spawnSync } = require('node:child_process')
const { withResourceLockSync } = require('../../testing/resource-lock.cjs')

// The gpu-renderer lock serializes whole processes because some GPU runs (windowed/--shot)
// were never proven safe side by side. Offscreen example matrices were: three concurrent
// notification+overlays pairs matched three serial runs byte for byte with no device lost
// (.tmp/test-evidence/2026-11-30-sdk-test-speed/impl-runtime-source/3-gpu), so those callers pass
// lock:false and only their CPU phases overlap.
function runGpuSync(command, args, options, { lock = 'gpu-renderer' } = {}) {
  return lock === false ? spawnSync(command, args, options) : withResourceLockSync(lock, () => spawnSync(command, args, options))
}

module.exports = { runGpuSync }
