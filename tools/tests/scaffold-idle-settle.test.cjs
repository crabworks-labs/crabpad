const test = require('node:test')
const assert = require('node:assert/strict')
const { waitForIdle } = require('../measure-scaffold.cjs')

const snapshot = (id, elapsedMs, changes = {}) => ({ id, buildId: 'actual-generation', elapsedMs,
  frames: 1, wakeups: 4, deadlineWakeups: 0, nextDeadlineMs: null,
  viewport: { width: 2000, height: 1400, dpi: 2 }, ...changes })

function run(values) {
  let index = 0, now = 0
  const sleeps = []
  return { sleeps, get observed() { return index }, result: waitForIdle(async id => {
    const value = values[Math.min(index++, values.length - 1)]
    return { ...value, id }
  }, { clock: () => now, sleep: async ms => { sleeps.push(ms); now += ms } }) }
}

test('idle observation waits for actual startup tasks and two stable frame snapshots', async () => {
  const start = snapshot('before', 1500, { nextDeadlineMs: 900 })
  const pumped = snapshot('pumped', 2500, { frames: 2, deadlineWakeups: 1 })
  const stable = snapshot('stable', 2750, { frames: 2, deadlineWakeups: 1 })
  const fixture = run([start, pumped, stable])
  const result = await fixture.result
  assert.equal(fixture.observed, 3)
  assert.deepEqual(result.snapshots.map(value => value.frames), [1, 2, 2])
  assert.equal(result.status, 'SETTLED_BEFORE_IDLE_INTERVAL')
  assert.equal(result.snapshots[0].nextDeadlineMs, 900)
  assert.ok(fixture.sleeps.every(ms => ms >= 250 && ms <= 1000))
})

test('idle settling does not accept changing frames as stable despite absent timers', async () => {
  const fixture = run([snapshot('one', 1000), snapshot('two', 1250, { frames: 2 }), snapshot('three', 1500, { frames: 2 })])
  const result = await fixture.result
  assert.equal(result.snapshots.length, 3)
  assert.equal(fixture.observed, 3)
})

test('continuing startup tasks fail at the fixed 30 second bound without starting the CPU interval', async () => {
  const fixture = run([snapshot('pending', 1000, { nextDeadlineMs: 1000 })])
  await assert.rejects(fixture.result, /30|settle|startup/i)
  assert.ok(fixture.observed <= 121)
})

test('missing or invalid native settling observations fail rather than implying idle', async () => {
  for (const value of [null, { frames: 1 }, snapshot('bad', 1, { nextDeadlineMs: -1 }), snapshot('bad', 1, { frames: -1 })]) {
    const fixture = run([value])
    await assert.rejects(fixture.result, /snapshot|observation|settle/i)
  }
})
