'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const path = require('node:path')
const { safeJournal } = require('../../testing/test-runner.cjs')
const { selectedTarget } = require('../helpers/project-temp.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const TARGET = selectedTarget(ROOT)

test('test runner accepts only absolute receipt paths inside selected target', () => {
  const inside = path.join(TARGET, 'tmp', `receipt-${process.pid}.jsonl`)
  assert.equal(safeJournal(TARGET, inside), inside)
  assert.throws(() => safeJournal(TARGET, 'relative-receipt.jsonl'), /absolute/i)
  assert.throws(() => safeJournal(TARGET, 'D:/cache/code_agent/.tmp/te/outside.jsonl'), /inside selected target/i)
})

function loadBudget(before, samples = []) {
  const fs = require('node:fs')
  const vm = require('node:vm')
  const module = { exports: {} }
  const callbacks = new Map(), killed = []
  const set = (kind, callback) => { callbacks.set(kind, callback); return kind }
  vm.runInNewContext(fs.readFileSync(require.resolve('../../build/process-budget.cjs'), 'utf8'), {
    module,
    process: { platform: 'win32' },
    require(name) {
      if (name === 'node:os') return { freemem: () => samples.shift() ?? before }
      if (name === 'node:child_process') return { spawnSync: (file, args) => killed.push([file, [...args]]) }
      throw Error(`Unexpected dependency ${name}`)
    },
    setTimeout: callback => set('deadline', callback),
    setInterval: callback => set('sample', callback),
    clearTimeout: kind => callbacks.delete(kind),
    clearInterval: kind => callbacks.delete(kind),
  })
  return { budget: module.exports, callbacks, killed }
}

test('build and test runners use SDK deadlines and system-memory defaults', () => {
  const { MAX_RUN_MS, MIN_FREE_MEMORY_MB } = require('../../build/process-budget.cjs')
  assert.equal(MAX_RUN_MS, 40 * 60 * 1000)
  assert.equal(MIN_FREE_MEMORY_MB, 4096)
  const build = require('../../cli/build-crabpad.cjs')
  const runner = require('../../testing/test-runner.cjs')
  assert.equal(build.MAX_RUN_MS, 10 * 60 * 1000)
  assert.equal(runner.DEFAULT_TIMEOUT_MS, MAX_RUN_MS)
  assert.equal(build.DEFAULT_MIN_FREE_MEMORY_MB, runner.MIN_FREE_MEMORY_MB)
})

test('shared budget stops the process tree on the first breach and records the low point', () => {
  const mib = 1024 * 1024
  const { budget, callbacks, killed } = loadBudget(8192 * mib, [4096 * mib, 4095 * mib, 4000 * mib])
  const watch = budget.watchProcessBudget(42, { timeoutMs: 2000, minimumFreeMb: 4096, freeBefore: 8192 * mib })
  callbacks.get('sample')()
  assert.equal(killed.length, 0, 'equal to the threshold is allowed')
  callbacks.get('sample')()
  callbacks.get('deadline')()
  callbacks.get('sample')()
  const result = watch.stop()
  assert.equal(result.reason, 'memory')
  assert.equal(result.minimumFree, 4000 * mib)
  assert.deepEqual(killed, [['taskkill.exe', ['/PID', '42', '/T', '/F']]])
  assert.equal(callbacks.size, 0)
})

test('shared budget stops the process tree on the deadline when memory remains available', () => {
  const { budget, callbacks, killed } = loadBudget(8 * 1024 ** 3)
  const watch = budget.watchProcessBudget(42, { timeoutMs: 2000, minimumFreeMb: 4096, freeBefore: 8 * 1024 ** 3 })
  callbacks.get('deadline')()
  assert.equal(watch.stop().reason, 'deadline')
  assert.deepEqual(killed, [['taskkill.exe', ['/PID', '42', '/T', '/F']]])
})
