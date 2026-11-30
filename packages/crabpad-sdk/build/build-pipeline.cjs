'use strict'
const os = require('node:os')
const { spawn } = require('node:child_process')
const { createInterface } = require('node:readline')
const { MAX_RUN_MS, MIN_FREE_MEMORY_MB, watchProcessBudget } = require('./process-budget.cjs')

function codedError(message, code) {
  const error = new Error(message)
  error.code = code
  return error
}

function createRunner(root, env, maxRunMs = MAX_RUN_MS, minFreeMemoryMb = MIN_FREE_MEMORY_MB) {
  const startedAt = Date.now()
  const deadline = maxRunMs === null ? null : startedAt + maxRunMs
  const minimumFreeBytes = minFreeMemoryMb * 1024 * 1024
  function remainingMs() { return deadline === null ? null : Math.max(0, deadline - Date.now()) }
  function check(name) {
    if (remainingMs() === 0) throw codedError(`overall build/test deadline reached before ${name} (limit: ${maxRunMs / 60000} minutes)`, 'RUN_DEADLINE')
    const freeBefore = os.freemem()
    if (freeBefore < minimumFreeBytes) {
      throw codedError(`Not starting ${name}: available system memory ${Math.round(freeBefore / 1048576)} MiB is below safety reserve ${minFreeMemoryMb} MiB`, 'MEMORY_BUDGET')
    }
    return freeBefore
  }
  async function run(name, file, args, { onStdoutLine, env: extraEnv } = {}) {
    const freeBefore = check(name)
    const timeout = remainingMs()
    const t0 = Date.now()
    console.log(`\n=== [${name}] ===`)
    return new Promise((resolve, reject) => {
      const child = spawn(file, args, {
        cwd: root, env: extraEnv ? { ...env, ...extraEnv } : env, windowsHide: true,
        stdio: onStdoutLine ? ['inherit', 'pipe', 'inherit'] : 'inherit', detached: process.platform !== 'win32',
      })
      let spawnError = null
      let outputError = null
      if (onStdoutLine) {
        child.stdout.pipe(process.stdout, { end: false })
        createInterface({ input: child.stdout, crlfDelay: Infinity }).on('line', line => {
          if (outputError) return
          try { onStdoutLine(line) } catch (error) { outputError = error }
        })
      }
      const budget = watchProcessBudget(child.pid, { timeoutMs: timeout, minimumFreeMb: minFreeMemoryMb, freeBefore })
      child.once('error', error => { spawnError = error })
      child.once('close', (status, signal) => {
        const { reason, minimumFree } = budget.stop()
        const elapsed = (Date.now() - t0) / 1000
        if (reason === 'deadline') {
          return reject(codedError(`${name} reached the overall deadline (${maxRunMs / 60000} minutes); remaining steps stopped`, 'RUN_DEADLINE'))
        }
        if (reason === 'memory') {
          return reject(codedError(`${name} stopped to protect system memory: available ${Math.round(minimumFree / 1048576)} MiB < reserve ${minFreeMemoryMb} MiB`, 'MEMORY_BUDGET'))
        }
        if (spawnError) return reject(new Error(`${name} could not start: ${spawnError.message}`))
        if (status === 124) return reject(codedError(`${name} exceeded its time budget`, 'RUN_DEADLINE'))
        if (status === 125) return reject(codedError(`${name} reached the system memory reserve`, 'MEMORY_BUDGET'))
        if (status !== 0) return reject(new Error(`${name} failed (exit=${status ?? signal ?? 'unknown'})`))
        if (outputError) return reject(outputError)
        console.log(`--- [${name}] ${elapsed.toFixed(1)}s; min-free=${Math.round(minimumFree / 1048576)}MiB`)
        resolve({ elapsed, remainingMs: remainingMs() })
      })
    })
  }
  return { check, run, remainingMs, elapsedMs: () => Date.now() - startedAt }
}

// A thrown error or an explicit false result from a project check stops later steps.
async function runBuildPipeline(steps, runner) {
  for (const step of steps) {
    if (typeof step === 'function') {
      runner?.check?.(step.name || 'local stage')
      if (await step() === false) return false
    } else {
      await runner.run(step.name, step.command, step.args)
    }
  }
  return true
}

module.exports = { createRunner, runBuildPipeline }
