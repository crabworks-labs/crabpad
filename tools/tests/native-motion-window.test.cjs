// Counter-log classifier tests are not desktop/visual evidence. The companion
// probe must run the real author CSS in a real window, including a slow RED control.
const test = require('node:test')
const assert = require('node:assert/strict')
const metrics = require('../lib/scaffold-metrics.cjs')
const preparation = require('../prepare-native-live.cjs')

const buildId = 'motion-observation-r1'
function counterLog({ duration = 340, count = 6, endpointsOnly = false, unfinished = false, intervalMs = 20 } = {}) {
  const rows = []
  let time = 300, frames = 3, wakeups = 8, deadlineWakeups = 0
  const push = (active, painted) => {
    if (painted) { frames += painted; deadlineWakeups++ }
    rows.push({ id: rows.length ? `motion-${rows.length}` : 'timing-start', buildId,
      elapsedMs: time, frames, wakeups: ++wakeups, deadlineWakeups,
      nextDeadlineMs: active ? 10 : 500,
      cssDeadlineMs: active ? 10 : null,
      viewport: { width: 960, height: 760, dpi: 1 } })
    time += intervalMs
  }
  for (let index = 0; index < 15; index++) push(false, false)
  for (let cycle = 0; cycle < count; cycle++) {
    const steps = duration / intervalMs
    for (let index = 0; index < steps; index++) {
      const painted = !endpointsOnly || index === 0 || index === steps - 1
      push(true, painted ? Math.max(1, Math.round(intervalMs / 20)) : 0)
    }
    if (!(unfinished && cycle === count - 1)) for (let index = 0; index < 30; index++) push(false, 0)
  }
  return rows
}
function serialize(rows, inputs = []) {
  const last = rows.at(-1)
  const coverage = { schemaVersion: 1, buildId, elapsedMs: 0, diagnostics: true }
  const complete = { schemaVersion: 1, buildId, elapsedMs: last.elapsedMs + 1, inputEvents: inputs.length }
  const snapshots = rows.map(row => ({
    ...row, inputEvents: inputs.filter(input => input.elapsedMs <= row.elapsedMs).length,
  }))
  return `native-measure: input-coverage ${JSON.stringify(coverage)}\n`
    + `native-measure: first-present ms=125 build=${buildId}\n`
    + inputs.map((input, index) => `[pointer-diag] incoming native_event=${input.kind}\n`
      + `native-measure: input ${JSON.stringify({ schemaVersion: 1, buildId, sequence: index + 1, ...input })}\n`).join('')
    + snapshots.map(row => `native-measure: snapshot ${JSON.stringify(row)}\n`).join('')
    + `native-measure: input-complete ${JSON.stringify(complete)}\n`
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

test('fixed 100ms sampling coverage accepts 80ms and 100ms gaps but rejects 101ms', () => {
  for (const [gapMs, expectedPass] of [[80, true], [100, true], [101, false]]) {
    const rows = counterLog()
    for (let index = 1; index < rows.length; index++) rows[index].elapsedMs += gapMs - 20
    const result = summary(serialize(rows))
    assert.equal(result.samplingGapBudgetMs, 100)
    assert.equal(result.maxSampleGapMs, gapMs)
    assert.equal(result.episodes[0].durationMs, 340, 'changing one inactive sampling gap must not change the 300ms transition evidence')
    assert.equal(result.budgetPass, expectedPass)
    assert.equal(result.failures.some(value => value.criterion === 'samplingCoverage'), !expectedPass)
  }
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
  const log = serialize(counterLog(), [{ kind: 'CursorMoved', elapsedMs: 900 }])
  const result = summary(log)
  assert.equal(result.budgetPass, false)
  assert.ok(result.failures.some(value => value.criterion.includes('input')))
  assert.deepEqual(result.inputWindow.byKind, { before: {}, within: { CursorMoved: 1 }, after: {} })
})

test('the focus-loss companion ModifiersChanged is attributed by kind but still invalidates the window', () => {
  // winit sends ModifiersChanged(empty) immediately before Focused(false) on every focus loss.
  const input = { schemaVersion: 1, buildId, sequence: 1, kind: 'ModifiersChanged', elapsedMs: 1500 }
  const focusInput = { schemaVersion: 1, buildId, sequence: 2, kind: 'Focused(false)', elapsedMs: 1500 }
  const log = serialize(counterLog(), [input, focusInput])
    .replace('[pointer-diag] incoming native_event=ModifiersChanged\n',
      '[pointer-diag] incoming native_event=ModifiersChanged(Modifiers { state: ModifiersState(0x0), pressed_mods: ModifiersKeys(0x0) }) x=1\n')
  assert.match(log, /ModifiersChanged\(Modifiers[^\n]*\n[^\n]*\n\[pointer-diag\] incoming native_event=Focused\(false\)/)
  const result = summary(log)
  assert.equal(result.budgetPass, false)
  assert.deepEqual(result.failures.map(value => value.criterion), ['input'])
  assert.deepEqual([result.inputWindow.before, result.inputWindow.within, result.inputWindow.after], [0, 2, 0])
  assert.deepEqual(result.inputWindow.byKind, { before: {}, within: { ModifiersChanged: 1, 'Focused(false)': 1 }, after: {} })
  const clean = summary(serialize(counterLog()))
  assert.equal(clean.budgetPass, true)
  assert.deepEqual(clean.inputWindow.byKind, { before: {}, within: {}, after: {} })
})

test('timing refuses an already active first snapshot instead of certifying a partial setup', () => {
  const rows = counterLog(); rows[0].cssDeadlineMs = 10
  const result = summary(serialize(rows))
  assert.equal(result.budgetPass, false)
  assert.ok(result.failures.some(value => value.criterion === 'setup'))
})

test('roughly 200ms sampling cannot relax the coverage budget and certify motion', () => {
  const result = summary(serialize(counterLog({ duration: 400, intervalMs: 200 })))
  assert.equal(result.budgetPass, false)
  assert.ok(result.failures.some(value => /sampling/i.test(value.criterion)), JSON.stringify(result.failures))
  assert.equal(result.samplingIntervalMs, 200)
})

test('input coverage must agree with the native presentation and completion clocks', () => {
  const log = serialize(counterLog())
  assert.throws(() => summary(log.replace('"elapsedMs":0,"diagnostics"', '"elapsedMs":200,"diagnostics"')), /input.*clock|provenance/i)
  const complete = log.split('\n').find(line => line.startsWith('native-measure: input-complete '))
  const row = JSON.parse(complete.slice('native-measure: input-complete '.length)); row.elapsedMs += 100
  assert.throws(() => summary(log.replace(complete, 'native-measure: input-complete ' + JSON.stringify(row))), /input.*clock|provenance/i)
})

test('undersampled snapshots cannot certify a short animation', () => {
  const rows = counterLog()
  rows.splice(25, 6)
  const result = summary(serialize(rows))
  assert.equal(result.budgetPass, false)
  assert.ok(result.failures.some(value => value.criterion.includes('sampling')))
})

test('transition timing rejects a regressing native input watermark between snapshots', () => {
  const log = serialize(counterLog()).split('\n').map(line => {
    if (!line.startsWith('native-measure: snapshot ')) return line
    const row = JSON.parse(line.slice('native-measure: snapshot '.length))
    if (row.id === 'motion-20') row.inputEvents = 1
    if (row.id === 'motion-21') row.inputEvents = 0
    return 'native-measure: snapshot ' + JSON.stringify(row)
  }).join('\n')
  assert.throws(() => summary(log), /Regressing native transition counter: inputEvents/)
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
