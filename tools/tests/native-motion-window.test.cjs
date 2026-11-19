// Counter-log classifier tests are not desktop/visual evidence. The companion
// probe must run the real author CSS in a real window, including a slow RED control.
const test = require('node:test')
const assert = require('node:assert/strict')
const metrics = require('../lib/scaffold-metrics.cjs')
const preparation = require('../prepare-native-live.cjs')

const buildId = 'motion-observation-r1'
function counterLog({ duration = 340, count = 6, endpointsOnly = false, unfinished = false } = {}) {
  const rows = []
  let time = 300, frames = 3, wakeups = 8, deadlineWakeups = 0
  const push = (active, painted) => {
    if (painted) { frames++; deadlineWakeups++ }
    rows.push({ id: rows.length ? `motion-${rows.length}` : 'timing-start', buildId,
      elapsedMs: time, frames, wakeups: ++wakeups, deadlineWakeups,
      nextDeadlineMs: active ? 10 : 500,
      cssDeadlineMs: active ? 10 : null,
      viewport: { width: 960, height: 760, dpi: 1 } })
    time += 20
  }
  for (let index = 0; index < 15; index++) push(false, false)
  for (let cycle = 0; cycle < count; cycle++) {
    const steps = duration / 20
    for (let index = 0; index < steps; index++) push(true, !endpointsOnly || index === 0 || index === steps - 1)
    if (!(unfinished && cycle === count - 1)) for (let index = 0; index < 30; index++) push(false, false)
  }
  return rows
}
function serialize(rows) {
  const last = rows.at(-1)
  return `native-measure: first-present ms=125 build=${buildId}\n`
    + rows.map(row => `native-measure: snapshot ${JSON.stringify(row)}\n`).join('')
    + `native-measure: complete frames=${last.frames} wakeups=${last.wakeups} deadlineWakeups=${last.deadlineWakeups} elapsedMs=${last.elapsedMs + 1}\n`
}
function summary(log) {
  assert.equal(typeof metrics.transitionTimingSummary, 'function', 'real native deadline timing must have an evidence classifier')
  return metrics.transitionTimingSummary(log, buildId)
}

test('motion timing reads six complete native deadline spans and multiple presented frames', () => {
  const result = summary(serialize(counterLog()))
  assert.equal(result.status, 'TRANSITION_WINDOW_TIMING_PASS')
  assert.equal(result.budgetPass, true)
  assert.equal(result.expectedEpisodes, 6)
  assert.equal(result.episodes.length, 6)
  assert.deepEqual(result.episodes.map(value => value.durationMs), Array(6).fill(340))
  assert.ok(result.episodes.every(value => value.frames >= 4))
  assert.equal(result.nominalMs, 300)
  assert.deepEqual(result.durationBudgetMs, [260, 420])
  assert.deepEqual(result.failures, [])
})

for (const [name, options, reason] of [
  ['seconds-long activity', { duration: 1700 }, 'duration'],
  ['immediate transition completion', { duration: 40 }, 'duration'],
  ['only start and end presentation', { endpointsOnly: true }, 'frames'],
  ['missing sixth transition', { count: 5 }, 'episodes'],
  ['an unclosed active deadline', { unfinished: true }, 'unfinished'],
]) {
  test(`motion timing refuses ${name}`, () => {
    const result = summary(serialize(counterLog(options)))
    assert.equal(result.status, 'TRANSITION_WINDOW_TIMING_FAIL')
    assert.equal(result.budgetPass, false)
    assert.ok(result.failures.some(value => value.criterion.includes(reason)), JSON.stringify(result.failures))
  })
}

test('combined scheduler deadlines alone are not CSS timing provenance', () => {
  const rows = counterLog()
  for (const row of rows) delete row.cssDeadlineMs
  assert.throws(() => summary(serialize(rows)), /css.*deadline|deadline.*css/i)
})

test('six timer-only activity spans with enough presented frames cannot certify CSS motion', () => {
  const rows = counterLog()
  for (const row of rows) row.cssDeadlineMs = null
  const result = summary(serialize(rows))
  assert.equal(result.budgetPass, false, 'generic timer activity must not be counted as CSS motion')
  assert.ok(result.failures.some(value => value.criterion === 'episodes'))
})

test('an imminent author interval does not extend the observed CSS transition window', () => {
  const rows = counterLog()
  for (let index = 1; index < rows.length; index++) {
    if (rows[index].cssDeadlineMs !== null && rows[index - 1].cssDeadlineMs === null) {
      for (let before = index - 5; before < index; before++) rows[before].nextDeadlineMs = 10
    }
  }
  const result = summary(serialize(rows))
  assert.deepEqual(result.episodes.map(value => value.durationMs), Array(6).fill(340), 'CSS timing must not include the last 100ms of an unrelated timer countdown')
  assert.equal(result.budgetPass, true)
})

for (const value of [-1, '10']) {
  test(`motion timing rejects malformed CSS-source deadline ${JSON.stringify(value)}`, () => {
    const rows = counterLog(); rows[20].cssDeadlineMs = value
    assert.throws(() => summary(serialize(rows)), /css.*deadline|deadline.*css/i)
  })
}

test('native input during the sampled interval invalidates timing instead of being discarded', () => {
  const log = serialize(counterLog()).replace('native-measure: snapshot {"id":"motion-20"', 'incoming native_event=CursorMoved\nnative-measure: snapshot {"id":"motion-20"')
  const result = summary(log)
  assert.equal(result.budgetPass, false)
  assert.ok(result.failures.some(value => value.criterion.includes('input')))
})

test('undersampled snapshots cannot certify a short animation', () => {
  const rows = counterLog()
  rows.splice(25, 6)
  const result = summary(serialize(rows))
  assert.equal(result.budgetPass, false)
  assert.ok(result.failures.some(value => value.criterion.includes('sampling')))
})

for (const [name, change] of [
  ['intermediate generation switch', rows => { rows[20].buildId = 'another-generation' }],
  ['intermediate viewport drift', rows => { rows[20].viewport.dpi = 2 }],
  ['intermediate clock regression', rows => { rows[20].elapsedMs = rows[19].elapsedMs - 1 }],
  ['intermediate frame regression', rows => { rows[20].frames = rows[19].frames - 1 }],
  ['duplicate snapshot identities', rows => { rows[20].id = rows[19].id }],
]) {
  test(`motion timing fails closed for ${name}`, () => {
    const rows = counterLog(); change(rows)
    assert.throws(() => summary(serialize(rows)), /generation|viewport|regress|counter|snapshot/i)
  })
}

test('aggregate totals and duplicate terminals cannot stand in for the motion interval', () => {
  assert.throws(() => summary('native-measure: first-present ms=125 build=motion-observation-r1\nnative-measure: complete frames=100 wakeups=300 deadlineWakeups=99 elapsedMs=8000\n'), /snapshot|interval|evidence/i)
  const log = serialize(counterLog())
  assert.throws(() => summary(log + 'native-measure: complete frames=1 wakeups=1 deadlineWakeups=0 elapsedMs=10\n'), /duplicate|terminal|counter/i)
})

const css = '.motion-box { padding:12px; }\n'
  + '.motion-enter-active,.motion-leave-active { transition:opacity 300ms ease,transform 300ms ease; }\n'
  + '.motion-enter-from,.motion-leave-to { opacity:0; transform:translateX(80px); }\n'
  + '.motion-enter-to,.motion-leave-from { opacity:1; transform:translateX(0); }'
const author = `<template><div class="motion-box">Original author</div></template>\n<style scoped>${css}</style>`
function motionSource(source, slow = false) {
  assert.equal(typeof preparation.motionSource, 'function', 'motion fixture must consume the real author stylesheet')
  return preparation.motionSource(source, slow)
}

test('motion probe copies the exact author stylesheet and uses ordinary Vue state and timers', () => {
  const source = motionSource(author)
  const { parse } = require('../../ui/node_modules/@vue/compiler-sfc')
  const result = parse(source)
  assert.deepEqual(result.errors, [])
  assert.ok(result.descriptor.styles[0].content.includes(css))
  assert.match(result.descriptor.scriptSetup.content, /from ['"]vue['"]/)
  assert.match(result.descriptor.scriptSetup.content, /setInterval/)
  assert.match(result.descriptor.scriptSetup.content, /clearInterval/)
  assert.match(result.descriptor.template.content, /<Transition name="motion">/)
  assert.doesNotMatch(source, /VLINE|__vline|\.click\(|dispatchEvent|KernelBridge/)
})

test('slow negative control keeps the author 300ms declaration but overrides its real CSS duration', () => {
  const source = motionSource(author, true)
  assert.ok(source.includes(css))
  assert.match(source, /transition-duration:\s*3000ms\s*!important/)
  assert.doesNotMatch(motionSource(author), /transition-duration:\s*3000ms/)
})

for (const [name, source] of [
  ['missing author transition', '<template><div/></template><style scoped>.motion-box{color:red}</style>'],
  ['duplicate author transition', author.replace('</style>', css + '</style>')],
  ['a different nominal duration', author.replaceAll('300ms', '600ms')],
]) {
  test(`motion source rejects ${name}`, () => assert.throws(() => motionSource(source), /motion.*transition|author.*transition/i))
}
