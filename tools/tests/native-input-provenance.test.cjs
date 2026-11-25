// These are real classifier behavior controls over synthetic native-counter logs,
// not native device, GUI, foreground or browser observations. Since the observation-window
// change an input is classified from the runtime's own record (kind + clock) between the first
// and last snapshot; a stderr diagnostic line without coverage is incomplete evidence.
const test = require('node:test')
const assert = require('node:assert/strict')
const { transitionTimingSummary } = require('../lib/scaffold-metrics.cjs')
const buildId = 'input-provenance-unit'
function recordKind(event) {
  const focus = event.startsWith('Focused(') ? event.slice(0, event.indexOf(')') + 1) : null
  return event.startsWith('Ime(Commit') ? 'ImeCommit'
    : event.startsWith('Ime(Preedit') ? 'ImePreedit' : focus || /^\w+/.exec(event)[0]
}
function motionLog(events = [], { coverage = true } = {}) {
  const rows = []
  let elapsedMs = 300, frames = 3, wakeups = 8, deadlineWakeups = 0
  const push = active => {
    if (active) { frames++; deadlineWakeups++ }
    rows.push({ id: 'motion-' + rows.length, buildId, elapsedMs, frames, wakeups: ++wakeups,
      deadlineWakeups, nextDeadlineMs: active ? 10 : 500, cssDeadlineMs: active ? 10 : null,
      viewport: { width: 960, height: 760, dpi: 1 } })
    elapsedMs += 20
  }
  for (let i = 0; i < 15; i++) push(false)
  for (let cycle = 0; cycle < 6; cycle++) {
    for (let i = 0; i < 17; i++) push(true)
    for (let i = 0; i < 30; i++) push(false)
  }
  const last = rows.at(-1), inputMs = rows[20].elapsedMs
  // One stdout record per input and one unbuffered stderr diagnostic per event, as the runtime writes them.
  let sequence = 0
  const injected = events.flatMap(({ event, kind }) => [
    ...(kind ? ['native-measure: input ' + JSON.stringify({ schemaVersion: 1, buildId, sequence: ++sequence, kind, elapsedMs: inputMs })] : []),
    '[pointer-diag] incoming native_event=' + event,
  ]).map(line => line + '\n').join('')
  for (const row of rows) row.inputEvents = row.elapsedMs >= inputMs ? sequence : 0
  const snapshot = row => 'native-measure: snapshot ' + JSON.stringify(row) + '\n'
  return (coverage ? 'native-measure: input-coverage '
    + JSON.stringify({ schemaVersion: 1, buildId, elapsedMs: 0, diagnostics: true }) + '\n' : '')
    + 'native-measure: first-present ms=125 build=' + buildId + '\n'
    + rows.slice(0, 20).map(snapshot).join('')
    + injected
    + rows.slice(20).map(snapshot).join('')
    + 'native-measure: input-complete '
    + JSON.stringify({ schemaVersion: 1, buildId, inputEvents: sequence, elapsedMs: last.elapsedMs + 1 }) + '\n'
    + 'native-measure: complete frames=' + last.frames + ' wakeups=' + last.wakeups
    + ' deadlineWakeups=' + last.deadlineWakeups + ' elapsedMs=' + (last.elapsedMs + 1) + '\n'
}
test('unit motion control really passes before input is inserted', () => {
  const result = transitionTimingSummary(motionLog(), buildId)
  assert.equal(result.budgetPass, true)
  assert.equal(result.nativeInputEvents, 0)
})
for (const event of [
  'MouseWheel { delta: LineDelta(0.0, 1.0) }',
  'CursorEntered { device_id: unit }', 'CursorLeft { device_id: unit }',
  'Focused(true)', 'Focused(false)',
  'Touch(Touch { phase: Moved })',
  'Ime(Commit("unit"))', 'Ime(Preedit("unit", Some((0, 4))))',
  'ModifiersChanged(Modifiers { state: SHIFT })',
  'PinchGesture { delta: 0.1 }', 'PanGesture { delta: PhysicalPosition { x: 1.0, y: 0.0 } }',
  'RotationGesture { delta: 1.0 }', 'DoubleTapGesture { device_id: unit }',
  'TouchpadPressure { pressure: 0.5, stage: 1 }',
  'HoveredFile("unit.txt")', 'HoveredFileCancelled', 'DroppedFile("unit.txt")',
  'CursorMoved { position: unit }', 'MouseInput { state: Pressed }', 'KeyboardInput { event: unit }',
]) {
  test('native input invalidates otherwise valid timing: ' + event.split(/[ ({]/)[0], () => {
    const result = transitionTimingSummary(motionLog([{ event, kind: recordKind(event) }]), buildId)
    assert.equal(result.nativeInputEvents, 1, 'each native input inside the window must be counted')
    assert.equal(result.budgetPass, false)
    assert.equal(result.status, 'TRANSITION_WINDOW_TIMING_FAIL')
    assert.deepEqual(result.failures.filter(f => f.criterion === 'input'),
      [{ criterion: 'input', observed: 1, expected: 0 }])
    assert.deepEqual(result.inputWindow.byKind, { before: {}, within: { [recordKind(event)]: 1 }, after: {} })
  })
}
for (const event of ['Ime(Enabled)', 'Ime(Disabled)', 'RedrawRequested', 'KeyboardInputNotARealEvent']) {
  test('non-edit/system or unrelated diagnostic is not counted: ' + event, () => {
    const result = transitionTimingSummary(motionLog([{ event, kind: null }]), buildId)
    assert.equal(result.nativeInputEvents, 0)
    assert.equal(result.budgetPass, true)
  })
}
test('IME text resembling a native diagnostic is counted only as the one real IME input', () => {
  const event = 'Ime(Commit("incoming native_event=MouseInput"))'
  const result = transitionTimingSummary(motionLog([{ event, kind: recordKind(event) }]), buildId)
  assert.equal(result.nativeInputEvents, 1)
  assert.deepEqual(result.inputWindow.byKind, { before: {}, within: { ImeCommit: 1 }, after: {} })
  assert.deepEqual(result.failures.map(row => row.criterion), ['input'])
})

test('a diagnostic line without runtime coverage is incomplete evidence, not a counted input', () => {
  const legacy = motionLog([{ event: 'MouseWheel { delta: LineDelta(0.0, 1.0) }', kind: null }], { coverage: false })
  assert.match(legacy, /incoming native_event=MouseWheel/)
  assert.throws(() => transitionTimingSummary(legacy, buildId), /coverage/)
})
