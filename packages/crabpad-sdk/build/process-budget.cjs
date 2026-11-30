'use strict'
const os = require('node:os')
const { spawnSync } = require('node:child_process')

const MAX_RUN_MS = 40 * 60 * 1000
const MIN_FREE_MEMORY_MB = 4096
const MIB = 1024 * 1024

function terminateTree(pid, timeout = 10_000) {
  if (!Number.isInteger(pid) || pid <= 0) return
  if (process.platform === 'win32') {
    spawnSync('taskkill.exe', ['/PID', String(pid), '/T', '/F'], { windowsHide: true, stdio: 'ignore', timeout })
  } else {
    try { process.kill(-pid, 'SIGKILL') } catch { try { process.kill(pid, 'SIGKILL') } catch {} }
  }
}

function watchProcessBudget(pid, { timeoutMs, minimumFreeMb, freeBefore }) {
  let minimumFree = freeBefore
  let reason = null
  function breach(cause) {
    if (reason !== null) return
    reason = cause
    terminateTree(pid)
  }
  const timer = timeoutMs === null ? null : setTimeout(() => breach('deadline'), timeoutMs)
  const monitor = setInterval(() => {
    const free = os.freemem()
    minimumFree = Math.min(minimumFree, free)
    if (free < minimumFreeMb * MIB) breach('memory')
  }, 1000)
  return {
    stop() {
      clearTimeout(timer)
      clearInterval(monitor)
      return { reason, minimumFree }
    },
  }
}

module.exports = { MAX_RUN_MS, MIN_FREE_MEMORY_MB, terminateTree, watchProcessBudget }
