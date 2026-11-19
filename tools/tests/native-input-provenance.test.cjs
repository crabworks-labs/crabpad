// These are real classifier behavior controls over synthetic native-counter logs,
// not native device, GUI, foreground or browser observations.
const test = require('node:test')
const assert = require('node:assert/strict')
const { transitionTimingSummary } = require('../lib/scaffold-metrics.cjs')
const buildId = 'input-provenance-unit'
function motionLog() {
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
  const last = rows.at(-1)
  return 'native-measure: first-present ms=125 build=' + buildId + '\n'
    + rows.map(row => 'native-measure: snapshot ' + JSON.stringify(row) + '\n').join('')
    + 'native-measure: complete frames=' + last.frames + ' wakeups=' + last.wakeups
    + ' deadlineWakeups=' + last.deadlineWakeups + ' elapsedMs=' + (last.elapsedMs + 1) + '\n'
}
const inject = event => motionLog().replace('native-measure: snapshot {"id":"motion-20"',
  '[pointer-diag] incoming native_event=' + event + '\nnative-measure: snapshot {"id":"motion-20"')
test('unit motion control really passes before input is inserted', () => {
  assert.equal(transitionTimingSummary(motionLog(), buildId).budgetPass, true)
})
for (const event of [
  'MouseWheel { delta: LineDelta(0.0, 1.0) }',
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
    const result = transitionTimingSummary(inject(event), buildId)
    assert.equal(result.nativeInputEvents, 1, 'each native input diagnostic must be counted')
    assert.equal(result.budgetPass, false)
    assert.equal(result.status, 'TRANSITION_WINDOW_TIMING_FAIL')
    assert.deepEqual(result.failures.filter(f => f.criterion === 'input'),
      [{ criterion: 'input', observed: 1, expected: 0 }])
  })
}
for (const event of ['Ime(Enabled)', 'Ime(Disabled)', 'Focused(true)', 'RedrawRequested',
  'CursorEntered { device_id: unit }', 'CursorLeft { device_id: unit }', 'KeyboardInputNotARealEvent']) {
  test('non-edit/system or unrelated diagnostic is not counted: ' + event, () => {
    const result = transitionTimingSummary(inject(event), buildId)
    assert.equal(result.nativeInputEvents, 0)
    assert.equal(result.budgetPass, true)
  })
}
