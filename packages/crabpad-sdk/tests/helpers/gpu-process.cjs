'use strict'

const { spawnSync } = require('node:child_process')
const { withResourceLockSync } = require('../../testing/resource-lock.cjs')

function runGpuSync(command, args, options) {
  return withResourceLockSync('gpu-renderer', () => spawnSync(command, args, options))
}

module.exports = { runGpuSync }
