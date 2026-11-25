// Input-clock classifiers are not real desktop or transition timing acceptance.
const test = require('node:test')
const assert = require('node:assert/strict')
const metrics = require('../lib/scaffold-metrics.cjs')
const { normalCloseIdleInputCount } = require('../measure-scaffold.cjs')

const buildId = 'motion-input-window-r1'
const start = { elapsedMs: 300 }
const end = { elapsedMs: 900 }
test.beforeEach(() => assert.equal(typeof metrics.inputWindowSummary, 'function'))
function inputLog(events = []) {
  const coverage = { schemaVersion: 1, buildId, elapsedMs: 0, diagnostics: true }
  const complete = { schemaVersion: 1, buildId, elapsedMs: 1500, inputEvents: events.length }
  return `native-measure: input-coverage ${JSON.stringify(coverage)}\n`
    + events.map((event, index) => `[pointer-diag] incoming native_event=${event.kind}\n`
      + `native-measure: input ${JSON.stringify({ schemaVersion: 1, buildId, sequence: index + 1, ...event })}\n`).join('')
    + `native-measure: input-complete ${JSON.stringify(complete)}\n`
}
function summary(log) {
  const inputs = log.split(/\r?\n/).filter(line => line.startsWith('native-measure: input '))
    .map(line => JSON.parse(line.slice('native-measure: input '.length)))
  const startEvents = inputs.filter(row => row.elapsedMs <= start.elapsedMs).length
  const endEvents = inputs.filter(row => row.elapsedMs <= end.elapsedMs).length
  assert.equal(typeof metrics.inputWindowSummary, 'function', 'motion input must use actual native snapshot clock boundaries')
  return metrics.inputWindowSummary(log, buildId,
    { ...start, buildId, inputEvents: startEvents }, { ...end, buildId, inputEvents: endEvents })
}

test('normal-close idle counts sequenced stdout records without waiting for stderr diagnostics', () => {
  const coverage = { schemaVersion: 1, buildId, elapsedMs: 0, diagnostics: true }
  const input = { schemaVersion: 1, buildId, sequence: 1, kind: 'Focused(false)', elapsedMs: 500 }
  const stdout = `native-measure: input-coverage ${JSON.stringify(coverage)}\n`
    + `native-measure: input ${JSON.stringify(input)}\n`
  assert.equal(normalCloseIdleInputCount(stdout, buildId,
    { buildId, elapsedMs: 400, inputEvents: 0 }, { buildId, elapsedMs: 600, inputEvents: 1 }), 1)
})

test('normal-close idle includes input exactly at either snapshot boundary', () => {
  const coverage = { schemaVersion: 1, buildId, elapsedMs: 0, diagnostics: true }
  for (const elapsedMs of [400, 600]) {
    const input = { schemaVersion: 1, buildId, sequence: 1, kind: 'CursorMoved', elapsedMs }
    const stdout = `native-measure: input-coverage ${JSON.stringify(coverage)}\n`
      + `native-measure: input ${JSON.stringify(input)}\n`
    assert.equal(normalCloseIdleInputCount(stdout, buildId,
      { buildId, elapsedMs: 400, inputEvents: 0 }, { buildId, elapsedMs: 600, inputEvents: 1 }), 1)
  }
})

test('normal-close idle rejects sequence/clock disagreement on both snapshot boundaries', () => {
  const coverage = { schemaVersion: 1, buildId, elapsedMs: 0, diagnostics: true }
  for (const [elapsedMs, startEvents, endEvents] of [
    [399.9995, 0, 1], [400.0005, 1, 1], [600.0005, 0, 1], [599.9995, 0, 0],
  ]) {
    const input = { schemaVersion: 1, buildId, sequence: 1, kind: 'CursorMoved', elapsedMs }
    const stdout = `native-measure: input-coverage ${JSON.stringify(coverage)}\n`
      + `native-measure: input ${JSON.stringify(input)}\n`
    assert.throws(() => normalCloseIdleInputCount(stdout, buildId,
      { buildId, elapsedMs: 400, inputEvents: startEvents }, { buildId, elapsedMs: 600, inputEvents: endEvents }),
    /sequence\/clock.*snapshot watermark/)
  }
})

test('normal-close idle rejects a missing input row when the end snapshot watermark advanced', () => {
  const coverage = { schemaVersion: 1, buildId, elapsedMs: 0, diagnostics: true }
  const stdout = `native-measure: input-coverage ${JSON.stringify(coverage)}\n`
  assert.throws(() => normalCloseIdleInputCount(stdout, buildId,
    { buildId, elapsedMs: 400, inputEvents: 0 }, { buildId, elapsedMs: 600, inputEvents: 1 }),
  /Missing native input records through end snapshot watermark/)
})

test('motion classifier rejects an input row missing before its snapshot watermark', () => {
  const log = inputLog().replace('"inputEvents":0', '"inputEvents":1')
  assert.throws(() => metrics.inputWindowSummary(log, buildId,
    { ...start, buildId, inputEvents: 0 }, { ...end, buildId, inputEvents: 1 }),
  /snapshot watermark|input records/)
})

test('motion classifier rejects sequence/clock disagreement on both snapshot boundaries', () => {
  for (const [elapsedMs, startEvents, endEvents] of [
    [299.9995, 0, 1], [300.0005, 1, 1], [900.0005, 0, 1], [899.9995, 0, 0],
  ]) {
    const log = inputLog([{ kind: 'CursorMoved', elapsedMs }])
    assert.throws(() => metrics.inputWindowSummary(log, buildId,
      { ...start, buildId, inputEvents: startEvents }, { ...end, buildId, inputEvents: endEvents }),
    /sequence\/clock.*snapshot watermark/)
  }
})

test('focus changes are counted with the runtime wire labels', () => {
  const result = summary(inputLog([
    { kind: 'Focused(true)', elapsedMs: 500 },
    { kind: 'Focused(false)', elapsedMs: 600 },
  ]))
  assert.equal(result.within, 2)
  assert.deepEqual(result.byKind, { before: {}, within: { 'Focused(true)': 1, 'Focused(false)': 1 }, after: {} })
})

test('startup CursorMoved remains recorded but does not invalidate a later motion window', () => {
  const result = summary(inputLog([{ kind: 'CursorMoved', elapsedMs: 100 }]))
  assert.deepEqual({ before: result.before, within: result.within, after: result.after, total: result.total },
    { before: 1, within: 0, after: 0, total: 1 })
  assert.deepEqual(result.interval, { startMs: 300, endMs: 900 })
})

test('native input inside the motion window is not discarded', () => {
  const result = summary(inputLog([{ kind: 'CursorMoved', elapsedMs: 500 }]))
  assert.equal(result.within, 1)
  assert.equal(result.total, 1)
})

test('post-window input stays in the receipt without contaminating sampled motion', () => {
  const result = summary(inputLog([{ kind: 'MouseInput', elapsedMs: 1000 }]))
  assert.deepEqual([result.before, result.within, result.after], [0, 0, 1])
})

test('inputs on either native snapshot boundary are conservatively inside', () => {
  const result = summary(inputLog([{ kind: 'KeyboardInput', elapsedMs: 300 }, { kind: 'MouseInput', elapsedMs: 900 }]))
  assert.equal(result.within, 2)
  assert.deepEqual(result.byKind, { before: {}, within: { KeyboardInput: 1, MouseInput: 1 }, after: {} })
})

test('zero input requires explicit coverage and a matching terminal', () => {
  assert.equal(summary(inputLog()).total, 0)
  assert.throws(() => summary(''), /coverage|terminal|input/i)
  assert.throws(() => summary(inputLog().split('\n').slice(1).join('\n')), /coverage/i)
  assert.throws(() => summary(inputLog().split('\n').slice(0, -2).join('\n')), /complete|terminal/i)
  assert.throws(() => summary(inputLog() + '[pointer-diag] incoming native_event=CursorMoved\n'), /record|count|input/i)
})

for (const [name, change] of [
  ['a missing event clock', row => { delete row.elapsedMs }],
  ['a negative event clock', row => { row.elapsedMs = -1 }],
  ['a generation switch', row => { row.buildId = 'another-generation' }],
  ['a missing input sequence', row => { row.sequence = 2 }],
  ['an unknown input kind', row => { row.kind = 'IgnoredCursor' }],
]) {
  test(`motion input provenance refuses ${name}`, () => {
    const original = inputLog([{ kind: 'CursorMoved', elapsedMs: 100 }])
    const log = original.split('\n').map(line => {
      if (!line.startsWith('native-measure: input ')) return line
      const row = JSON.parse(line.slice('native-measure: input '.length)); change(row)
      return 'native-measure: input ' + JSON.stringify(row)
    }).join('\n')
    assert.throws(() => summary(log), /clock|generation|sequence|kind|input/i)
  })
}

test('regressing native input timestamps and mismatched totals cannot certify an interval', () => {
  assert.throws(() => summary(inputLog([{ kind: 'CursorMoved', elapsedMs: 800 }, { kind: 'MouseInput', elapsedMs: 100 }])), /clock|regress|input/i)
  assert.throws(() => summary(inputLog([{ kind: 'CursorMoved', elapsedMs: 100 }]).replace('"inputEvents":1', '"inputEvents":0')), /count|input/i)
})

test('coverage and terminal must bound the actual native snapshot interval', () => {
  assert.throws(() => summary(inputLog().replace('"elapsedMs":1500', '"elapsedMs":800')), /interval|clock|terminal/i)
  assert.throws(() => metrics.inputWindowSummary(inputLog(), buildId, { elapsedMs: 900 }, { elapsedMs: 300 }), /interval|clock/i)
})
