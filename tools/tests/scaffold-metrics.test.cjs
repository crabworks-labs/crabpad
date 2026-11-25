const test = require('node:test')
const assert = require('node:assert/strict')
const { processMetrics, runtimeCounters, idleSummary, treeVerdict, intervalCounters, nativeInputWindowCount } = require('../lib/scaffold-metrics.cjs')

const observation = (id, elapsedMs, changes = {}) => ({ id, buildId: 'actual-generation', elapsedMs,
  frames: 3, wakeups: 8, deadlineWakeups: 0, inputEvents: 0, nextDeadlineMs: null,
  viewport: { width: 1500, height: 1050, dpi: 1.5 }, ...changes })

test('idle counter interval reads exact snapshots instead of borrowing lifetime totals', () => {
  const first = observation('idle-start', 1500)
  const last = observation('idle-end', 32500, { wakeups: 10 })
  const log = `native-measure: snapshot ${JSON.stringify(first)}\nnative-measure: snapshot ${JSON.stringify(last)}\n`
  assert.deepEqual(intervalCounters(log, 'idle-start', 'idle-end', 'actual-generation'), {
    buildId: 'actual-generation', elapsedMs: 31000, frames: 0, wakeups: 2, deadlineWakeups: 0,
    start: first, end: last,
  })
})

for (const [name, first, last] of [
  ['wrong generation', observation('idle-start', 1500), observation('idle-end', 32500, { buildId: 'stale-generation' })],
  ['regressing frames', observation('idle-start', 1500), observation('idle-end', 32500, { frames: 2 })],
  ['regressing wakeups', observation('idle-start', 1500), observation('idle-end', 32500, { wakeups: 7 })],
  ['regressing time', observation('idle-start', 1500), observation('idle-end', 1400)],
  ['impossible deadline delta', observation('idle-start', 1500), observation('idle-end', 32500, { deadlineWakeups: 1 })],
  ['missing real viewport', observation('idle-start', 1500), observation('idle-end', 32500, { viewport: undefined })],
  ['changed live viewport', observation('idle-start', 1500), observation('idle-end', 32500, { viewport: { width: 1000, height: 700, dpi: 1 } })],
]) {
  test(`idle counter interval rejects ${name}`, () => {
    const log = `native-measure: snapshot ${JSON.stringify(first)}\nnative-measure: snapshot ${JSON.stringify(last)}\n`
    assert.throws(() => intervalCounters(log, 'idle-start', 'idle-end', 'actual-generation'), /snapshot|counter|interval|viewport|generation/i)
  })
}

test('idle counter interval rejects regressing input-record watermarks in intermediate snapshots', () => {
  const first = observation('idle-start', 1500, { inputEvents: 0 })
  const middle = observation('settling', 8000, { inputEvents: 1 })
  const last = observation('idle-end', 32500, { inputEvents: 0 })
  const log = [first, middle, last].map(row => `native-measure: snapshot ${JSON.stringify(row)}\n`).join('')
  assert.throws(() => intervalCounters(log, 'idle-start', 'idle-end', 'actual-generation'), /input watermark/i)
})

test('idle input window counts only sequenced stdout records bounded by native snapshots', () => {
  const start = observation('idle-start', 1000, { inputEvents: 1 })
  const end = observation('idle-end', 2000, { inputEvents: 2 })
  const coverage = { schemaVersion: 1, buildId: 'actual-generation', elapsedMs: 10, diagnostics: true }
  const rows = [
    { schemaVersion: 1, buildId: 'actual-generation', sequence: 1, kind: 'CursorMoved', elapsedMs: 900 },
    { schemaVersion: 1, buildId: 'actual-generation', sequence: 2, kind: 'Focused(false)', elapsedMs: 1500 },
    { schemaVersion: 1, buildId: 'actual-generation', sequence: 3, kind: 'MouseInput', elapsedMs: 2100 },
  ]
  const stdout = `native-measure: input-coverage ${JSON.stringify(coverage)}\n`
    + rows.map(row => `native-measure: input ${JSON.stringify(row)}\n`).join('')
  const log = stdout + '[pointer-diag] incoming native_event=MouseInput\n'
  assert.equal(nativeInputWindowCount(log, 'actual-generation', start, end), 1)
  const missing = stdout.replace('"sequence":2', '"sequence":3')
  assert.throws(() => nativeInputWindowCount(missing, 'actual-generation', start, end), /sequence/i)
})

test('idle counter interval rejects duplicate, malformed or missing snapshots', () => {
  const first = `native-measure: snapshot ${JSON.stringify(observation('idle-start', 1500))}\n`
  const last = `native-measure: snapshot ${JSON.stringify(observation('idle-end', 32500))}\n`
  for (const log of [first, first + first + last, first + 'native-measure: snapshot not-json\n' + last]) {
    assert.throws(() => intervalCounters(log, 'idle-start', 'idle-end', 'actual-generation'), /snapshot|counter|interval/i)
  }
  assert.throws(() => intervalCounters(`native-measure: snapshot ${JSON.stringify(observation('idle-start', 1))}\nnative-measure: snapshot ${JSON.stringify(observation('idle-end', 2, { viewport: { width: 0, height: 0, dpi: 1.5 } }))}\n`, 'idle-start', 'idle-end', 'actual-generation'), /viewport/i)
})

const sample = (timestamp, cpuSeconds, inputTick = 10) => ({ timestamp, cpuSeconds, inputTick, foregroundPid: 42,
  windowVisible: true, minimized: false, workingSet: 100, privateBytes: 80, responding: true })

test('idle measurement rejects global input even when native pointer logs are empty', () => {
  const interrupted = idleSummary([sample(0, 1), sample(30000, 1.1, 11)], 0)
  assert.equal(interrupted.status, 'IDLE_INTERRUPTED_BY_GLOBAL_INPUT')
  assert.equal(interrupted.globalInputChanges, 1)
  assert.equal(interrupted.budgetPass, false)
})

test('idle measurement uses observed time and one-core CPU budget without selecting the best sample', () => {
  const good = idleSummary([sample(0, 1), sample(15000, 1.03), sample(30000, 1.06)], 0)
  assert.equal(good.status, 'IDLE_CPU_BUDGET_PASS')
  assert.ok(Math.abs(good.idleSingleCorePercent - 0.2) < 1e-12)
  assert.equal(good.elapsedSeconds, 30)
  const bad = idleSummary([sample(0, 1), sample(30000, 1.2)], 0)
  assert.equal(bad.status, 'IDLE_CPU_BUDGET_FAIL')
  assert.equal(bad.budgetPass, false)
})

for (const [name, samples, reason] of [
  ['too short interval', [sample(0, 1), sample(29000, 1.1)], /at least 30/],
  ['regressing time', [sample(30000, 1), sample(0, 1.1)], /timestamp|time/],
  ['regressing CPU', [sample(0, 1), sample(30000, 0)], /CPU|cpu/],
  ['missing global input observation', [sample(0, 1), { ...sample(30000, 1.1), inputTick: undefined }], /input/],
]) {
  test(`idle measurement fails closed for ${name}`, () => assert.throws(() => idleSummary(samples, 0), reason))
}

test('low CPU cannot certify idle when native frames, timer wakeups or deadlines continue', () => {
  const start = observation('idle-start', 1500)
  const end = observation('idle-end', 32500, { wakeups: 10 })
  const quiet = { elapsedMs: 31000, frames: 0, wakeups: 2, deadlineWakeups: 0, start, end }
  const samples = [sample(0, 1), sample(30000, 1.01)]
  assert.equal(idleSummary(samples, 0, quiet).status, 'IDLE_CPU_BUDGET_PASS')
  for (const interval of [
    { ...quiet, frames: 1 },
    { ...quiet, deadlineWakeups: 1 },
    { ...quiet, start: { ...start, nextDeadlineMs: 1 } },
    { ...quiet, end: { ...end, nextDeadlineMs: 100 } },
  ]) {
    const result = idleSummary(samples, 0, interval)
    assert.equal(result.status, 'IDLE_NOT_QUIESCENT')
    assert.equal(result.budgetPass, false)
  }
  for (const interval of [{ ...quiet, elapsedMs: 29999 }, { ...quiet, frames: undefined }, { ...quiet, frames: -1 }]) {
    assert.throws(() => idleSummary(samples, 0, interval), /counter|interval/i)
  }
})

test('native input and window visibility invalidate idle certification separately from low CPU', () => {
  assert.equal(idleSummary([sample(0, 1), sample(30000, 1.01)], 1).status, 'IDLE_INTERRUPTED_BY_NATIVE_INPUT')
  assert.equal(idleSummary([sample(0, 1), { ...sample(30000, 1.01), windowVisible: false }], 0).status, 'IDLE_WINDOW_NOT_VISIBLE')
  assert.equal(idleSummary([sample(0, 1), { ...sample(30000, 1.01), minimized: true }], 0).status, 'IDLE_WINDOW_NOT_VISIBLE')
})

test('runtime counters require real complete frames and all wakeup counts, not missing-number defaults', () => {
  const counters = runtimeCounters('native-measure: first-present ms=123.5 build=id\nnative-measure: complete frames=3 wakeups=9 deadlineWakeups=2 elapsedMs=34000\n')
  assert.deepEqual(counters, { firstPresentMs: 123.5, frames: 3, wakeups: 9, deadlineWakeups: 2, elapsedMs: 34000 })
  assert.throws(() => runtimeCounters('native-measure: complete frames=3 elapsedMs=34000'), /first|counter|complete/)
  assert.throws(() => runtimeCounters('native-measure: first-present ms=1\nnative-measure: complete frames=1 wakeups=1 deadlineWakeups=2 elapsedMs=1'), /counter|wake/)
})

test('runtime measurement rejects duplicate terminal counters and impossible presentation order', () => {
  const valid = 'native-measure: first-present ms=10 build=id\nnative-measure: complete frames=3 wakeups=9 deadlineWakeups=2 elapsedMs=34000\n'
  assert.throws(() => runtimeCounters(valid + 'native-measure: complete frames=1 wakeups=1 deadlineWakeups=0 elapsedMs=5\n'), /duplicate|terminal|counter/)
  assert.throws(() => runtimeCounters(valid.replace('elapsedMs=34000', 'elapsedMs=5')), /elapsed|order|counter/)
})

test('process metrics parse real WS/private/CPU fields and reject missing process observations', () => {
  const input = { pid: 42, cpuSeconds: 1.5, workingSet: 100, privateBytes: 70, responding: true,
    timestamp: 123, inputTick: 17, foregroundPid: 42, windowVisible: true, minimized: false }
  assert.deepEqual(processMetrics(JSON.stringify(input)), input)
  assert.throws(() => processMetrics(JSON.stringify({ ...input, workingSet: -1 })), /working|metric/)
})

test('child process inventory rejects Chromium/WebView descendants instead of declaring a lightweight native tree', () => {
  const root = { pid: 42, parentPid: 1, name: 'crabpad-native.exe' }
  assert.equal(treeVerdict([root], 42).ok, true)
  const leaked = treeVerdict([root, { pid: 43, parentPid: 42, name: 'helper.exe' },
    { pid: 44, parentPid: 43, name: 'msedgewebview2.exe' }], 42)
  assert.equal(leaked.ok, false)
  assert.deepEqual(leaked.unexpected.map(p => p.pid), [44])
  assert.throws(() => treeVerdict([], 42), /missing|root/)
})
