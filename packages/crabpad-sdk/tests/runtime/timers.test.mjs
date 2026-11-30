import { test, describe } from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'
import { setImmediate as nextTurn } from 'node:timers/promises'

const requireUi = createRequire(new URL('../../../../ui/package.json', import.meta.url))
const { build } = requireUi('esbuild')

await describe("Timers", async () => {
  const result = await build({ entryPoints: [fileURLToPath(new URL('../../vue-native/runtime/host-shims.js', import.meta.url))],
    bundle: true, format: 'iife', globalName: 'timerModule', platform: 'neutral', target: 'es2020', write: false, logLevel: 'silent' })
  const source = result.outputFiles[0].text

  function clocked() {
    let now = 0
    const errors = []
    const host = { __vlineNowMs: () => now }
    runInNewContext(source, host)
    assert.equal(typeof host.timerModule.installPreviewTimers, 'function', 'preview scheduler installer must be available without activating product timers')
    const timers = host.timerModule.installPreviewTimers((error) => errors.push(error))
    return { host, timers, errors, at: (value) => { now = value } }
  }

  test('preview timer installation is explicit and does not execute legacy interval callbacks', () => {
    const host = {}
    runInNewContext(source, host)
    let ran = 0
    host.setInterval(() => ran++, 1)
    assert.equal(ran, 0)
    assert.equal(host.__vlineTimers.setInterval, 1)
    assert.equal(host.__previewTimers, undefined, 'import alone must not change editor/product policy')
  })

  test('preview timeout is asynchronous, deadline-ordered, FIFO and forwards arguments', () => {
    const { host, timers, at } = clocked()
    const calls = []
    host.setTimeout((a, b) => calls.push(a + b), 20, 'a', 'b')
    host.setTimeout(() => calls.push('second'), 20)
    host.setTimeout(() => calls.push('first'), 10)
    assert.deepEqual(calls, [])
    assert.equal(timers.waitMs(), 10)
    at(9); assert.equal(timers.pump(), 0)
    at(10); assert.equal(timers.pump(), 1)
    assert.deepEqual(calls, ['first'])
    assert.equal(timers.waitMs(), 10)
    at(20); assert.equal(timers.pump(), 2)
    assert.deepEqual(calls, ['first', 'ab', 'second'])
    assert.equal(timers.waitMs(), -1)
    assert.equal(timers.stats().pending, 0)
  })

  test('cancellation removes queued work and can cancel a later callback in the same batch', () => {
    const { host, timers, at } = clocked()
    const calls = []
    const gone = host.setTimeout(() => calls.push('gone'), 1)
    host.clearTimeout(gone)
    let later
    host.setTimeout(() => { calls.push('first'); host.clearInterval(later) }, 5)
    later = host.setTimeout(() => calls.push('later'), 5)
    at(5); assert.equal(timers.pump(), 1)
    assert.deepEqual(calls, ['first'])
    assert.equal(timers.waitMs(), -1)
    host.clearTimeout(999999)
  })

  test('callbacks registered during a pump wait until the next pump and work is bounded', () => {
    const { host, timers } = clocked()
    let calls = 0
    const recurse = () => { calls++; host.setTimeout(recurse, 0) }
    host.setTimeout(recurse, 0)
    assert.equal(timers.pump(), 1)
    assert.equal(calls, 1)
    assert.equal(timers.pump(), 1)
    assert.equal(calls, 2)
    timers.dispose()
    assert.equal(timers.waitMs(), -1)

    const next = clocked()
    for (let i = 0; i < 300; i++) next.host.setTimeout(() => {}, 0)
    assert.equal(next.timers.pump(), 256)
    assert.equal(next.timers.stats().pending, 44)
    assert.equal(next.timers.pump(), 44)
    assert.equal(next.timers.waitMs(), -1)
  })

  test('interval runs once per due pump, skips catch-up bursts and cancels itself', () => {
    const { host, timers, at } = clocked()
    let calls = 0
    const id = host.setInterval(() => { calls++; if (calls === 3) host.clearInterval(id) }, 10)
    at(10); assert.equal(timers.pump(), 1)
    at(100); assert.equal(timers.pump(), 1)
    assert.equal(calls, 2, 'overdue interval must not execute nine callbacks in one pump')
    assert.equal(timers.waitMs(), 10)
    at(110); assert.equal(timers.pump(), 1)
    assert.equal(timers.waitMs(), -1)
    const zero = host.setInterval(() => calls++, 0)
    assert.equal(timers.waitMs(), 1)
    host.clearTimeout(zero)
    assert.equal(timers.waitMs(), -1)
  })

  test('animation frames are deferred, share one timestamp, can cancel and recurse next frame', () => {
    const { host, timers, at } = clocked()
    const timestamps = []
    host.requestAnimationFrame((time) => {
      timestamps.push(time)
      host.requestAnimationFrame((later) => timestamps.push(later))
    })
    host.requestAnimationFrame((time) => timestamps.push(time))
    const gone = host.requestAnimationFrame(() => timestamps.push(-1))
    host.cancelAnimationFrame(gone)
    assert.equal(timers.waitMs(), 16)
    at(15); assert.equal(timers.pump(), 0)
    at(16); assert.equal(timers.pump(), 2)
    assert.deepEqual(timestamps, [16, 16])
    assert.equal(host.performance.now(), 16)
    assert.equal(timers.waitMs(), 16)
    at(32); assert.equal(timers.pump(), 1)
    assert.deepEqual(timestamps, [16, 16, 32])
    assert.equal(timers.waitMs(), -1)
  })

  test('timer errors and rejected callbacks are observable without blocking other callbacks', async () => {
    const { host, timers, errors } = clocked()
    let good = 0
    host.setTimeout(() => { throw new Error('sync timer') }, 0)
    host.setTimeout(async () => { await Promise.resolve(); throw new Error('async timer') }, 0)
    host.setTimeout(() => good++, 0)
    assert.equal(timers.pump(), 3)
    await nextTurn()
    assert.equal(good, 1)
    assert.deepEqual(errors.map((error) => error.message).sort(), ['async timer', 'sync timer'])
    assert.equal(timers.waitMs(), -1)
  })

  test('dispose clears pending callbacks and refuses late async rescheduling', async () => {
    const { host, timers, at } = clocked()
    let after
    const pending = new Promise((resolve) => { after = resolve })
    let calls = 0
    host.setTimeout(async () => { await pending; host.setTimeout(() => calls++, 0) }, 0)
    host.setInterval(() => calls++, 1)
    host.requestAnimationFrame(() => calls++)
    timers.pump()
    timers.dispose()
    after()
    await nextTurn()
    at(100)
    assert.equal(timers.pump(), 0)
    assert.equal(calls, 0)
    assert.equal(timers.waitMs(), -1)
    assert.equal(timers.stats().pending, 0)
  })

  test('timer delay normalization and monotonic clock do not produce NaN deadlines', () => {
    const { host, timers, at } = clocked()
    assert.throws(() => host.setTimeout('unsafe code', 1), /function|callback/i)
    const calls = []
    host.setTimeout(() => calls.push('negative'), -10)
    host.setTimeout(() => calls.push('nan'), Number.NaN)
    host.setTimeout(() => calls.push('infinite'), Number.POSITIVE_INFINITY)
    assert.equal(timers.waitMs(), 0)
    timers.pump()
    assert.deepEqual(calls, ['negative', 'nan', 'infinite'])
    at(30)
    host.setTimeout(() => calls.push('later'), '5')
    at(20)
    assert.equal(host.performance.now(), 30, 'a regressing source cannot move the preview clock backward')
    assert.equal(timers.waitMs(), 5)
    at(35); timers.pump()
    assert.equal(calls.at(-1), 'later')
  })
})
