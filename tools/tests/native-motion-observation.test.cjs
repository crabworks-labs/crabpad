const { testTempRoot } = require('./helpers/project-temp.cjs')
const { selectedTarget } = require('./helpers/cargo-target.cjs')
// Real observer/CLI and real classifier with in-memory process/FS/clock adapters.
// Synthetic logs here are unit controls, NOT native, GPU, desktop or CPU evidence.
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { EventEmitter } = require('node:events')
const { createHash } = require('node:crypto')
const { createRequire } = require('node:module')
const metrics = require('../lib/scaffold-metrics.cjs')
const root = path.resolve(__dirname, '../..')
const file = path.join(root, 'tools/native-live-session.cjs')
const buildId = 'motion-observation-unit'
const hash = bytes => createHash('sha256').update(bytes).digest('hex')

function harness(options = {}) {
  const project = path.join(testTempRoot(root), 'motion-observation-unit/作者 project')
  const output = path.join(selectedTarget(), 'tmp/motion-observation-unit/evidence')
  const generation = path.join(project, 'target/dev/generation-unit')
  const runtime = path.join(project, 'native/crabpad-native.exe'), author = path.join(project, 'src/App.vue')
  const disk = new Map(), directories = new Set(), requests = [], messages = []
  const state = { now: 0, frames: 3, wakeups: 8, deadlineWakeups: 0, spawned: 0, closed: 0, killed: 0, watchers: 0, exitCode: 0 }
  disk.set(runtime, Buffer.from('unit process adapter, not a runtime'))
  disk.set(author, Buffer.from('unit author identity, not compiled native input'))
  const identity = name => { const bytes = disk.get(name); return { size: bytes.length, sha256: hash(bytes) } }
  const prepared = { schemaVersion: 1, status: 'PREPARED_NOT_LIVE_ACCEPTED', project, directory: generation, buildId,
    fixture: options.fixture || 'motion', runtime: { path: runtime, ...identity(runtime) }, author: { path: author, ...identity(author) } }
  disk.set(path.join(project, 'live-preparation.json'), Buffer.from(JSON.stringify(prepared)))
  disk.set(path.join(generation, 'assets.manifest.json'), Buffer.from(JSON.stringify({ buildId, assets: [{ path: 'dev.json' }] })))
  if (options.interactive) {
    disk.set(path.join(output, 'commands/00-idle.json'), Buffer.from(JSON.stringify({ op: 'idle', id: 'unit' })))
    disk.set(path.join(output, 'commands/01-close.json'), Buffer.from(JSON.stringify({ op: 'close', id: 'unit-close' })))
  }
  const child = new EventEmitter()
  Object.assign(child, { pid: 321, exitCode: null, stdout: new EventEmitter(), stderr: new EventEmitter(), stdin: new EventEmitter() })
  // Use actual newline bytes for the same line framing as the real runner.
  const send = (value, stderr = false) => child[stderr ? 'stderr' : 'stdout'].emit('data', Buffer.from(value + String.fromCharCode(10)))
  let inputEvents = 0
  const sendInput = (event, elapsedMs = 200 + state.now) => {
    const focus = event.startsWith('Focused(') ? event.slice(0, event.indexOf(')') + 1) : null
    const kind = event.startsWith('Ime(Commit') ? 'ImeCommit'
      : event.startsWith('Ime(Preedit') ? 'ImePreedit' : focus || /^\w+/.exec(event)[0]
    const record = 'native-measure: input ' + JSON.stringify({ schemaVersion: 1, buildId, sequence: ++inputEvents, kind, elapsedMs })
    if (options.delayedDiagnostic) {
      send(record)
      setImmediate(() => send('[pointer-diag] incoming native_event=' + event, true))
      return
    }
    if (options.splicedDiagnostic) {
      // The real runtime writes unbuffered stderr in several pieces per diagnostic line, so a
      // stdout record can arrive between two pieces of one line (observed in a real window).
      const diagnostic = '[pointer-diag] incoming native_event=' + event + ' { device_id: DeviceId(DeviceId(0)) } pointer_inside=true'
      const cut = diagnostic.indexOf(' { device_id')
      child.stderr.emit('data', Buffer.from(diagnostic.slice(0, cut)))
      send(record)
      child.stderr.emit('data', Buffer.from(diagnostic.slice(cut) + String.fromCharCode(10)))
      return
    }
    if (options.splitUtf8) {
      // A pipe chunk boundary can fall inside one multi-byte character of a diagnostic line.
      const bytes = Buffer.from('[pointer-diag] incoming native_event=' + event + String.fromCharCode(10))
      const cut = bytes.findIndex(byte => byte >= 0xe0) + 1
      assert.ok(cut > 1, 'the diagnostic must contain a multi-byte character')
      child.stderr.emit('data', bytes.subarray(0, cut)); child.stderr.emit('data', bytes.subarray(cut))
    } else send('[pointer-diag] incoming native_event=' + event, true)
    send(record)
  }
  const snapshot = id => {
    const elapsedMs = 200 + state.now, phase = elapsedMs % 1000
    const active = !options.interactive && elapsedMs >= 1000 && elapsedMs < 6000 + (options.slow ? 1700 : 340)
      && (options.slow || phase < 340)
    if (active && (!options.endpointsOnly || phase === 0 || phase === 320)) { state.frames++; state.deadlineWakeups++ }
    const row = { id, buildId: options.wrongBuild ? 'wrong-build' : buildId, elapsedMs, frames: state.frames,
      wakeups: ++state.wakeups, deadlineWakeups: state.deadlineWakeups, inputEvents,
      nextDeadlineMs: active ? 10 : options.interactive ? null : 500, cssDeadlineMs: options.timerOnly ? null : active ? 10 : null,
      viewport: { width: 960, height: 760, dpi: 1 } }
    if (options.missingCss) delete row.cssDeadlineMs
    if (Object.hasOwn(options, 'badCss')) row.cssDeadlineMs = options.badCss
    return row
  }
  child.stdin.writable = true
  child.stdin.write = bytes => {
    const request = JSON.parse(bytes); requests.push(request)
    assert.equal(request.op, 'measure', 'observer must never synthesize an author/UI operation')
    if (options.input && (options.interactive ? request.id === 'unit-end' : requests.length === 40)) {
      sendInput(typeof options.input === 'string' ? options.input : 'CursorMoved')
    }
    if (!options.dropSnapshot) send('native-measure: snapshot ' + JSON.stringify(snapshot(request.id)))
    if (options.pipeError && requests.length === 40) child.stdin.emit('error', new Error('Unit broken observation pipe'))
    return true
  }
  child.stdin.end = bytes => {
    assert.deepEqual(JSON.parse(bytes), { op: 'close' })
    state.closed++; child.stdin.writable = false
    const finish = () => {
      if (options.postWindowInput) sendInput('MouseInput', 200.5 + state.now)
      if (!options.noInputTerminal) send('native-measure: input-complete ' + JSON.stringify({ schemaVersion: 1, buildId, inputEvents, elapsedMs: 201 + state.now }))
      if (!options.noTerminal) send('native-measure: complete frames=' + state.frames + ' wakeups=' + state.wakeups
        + ' deadlineWakeups=' + state.deadlineWakeups + ' elapsedMs=' + (201 + state.now))
      child.exitCode = options.exit || 0; child.emit('exit', child.exitCode, null)
      queueMicrotask(() => {
        if (options.lateInput) send('[pointer-diag] incoming native_event=MouseInput', true)
        child.emit('close', child.exitCode, null)
      })
    }
    // The fallback settles a runner without a close timeout, so its RED is an
    // assertion rather than an unresolved promise. It is not native evidence.
    if (options.ignoreClose) setImmediate(() => setImmediate(() => { if (!state.killed) finish() }))
    else queueMicrotask(finish)
  }
  child.kill = () => {
    state.killed++; child.stdin.writable = false
    queueMicrotask(() => { child.exitCode = 1; child.emit('exit', 1, 'SIGTERM'); child.emit('close', 1, 'SIGTERM') })
    return true
  }
  const outputFs = {
    readFileSync(name, encoding) {
      const bytes = disk.get(name)
      if (!bytes) throw new Error('Unit file missing: ' + name)
      return encoding ? bytes.toString(encoding) : Buffer.from(bytes)
    },
    existsSync: name => disk.has(name) || directories.has(name),
    mkdirSync: name => { directories.add(name) },
    writeFileSync(name, bytes, mode) {
      if (mode?.flag === 'wx' && disk.has(name)) throw new Error('Unit overwrite refused')
      disk.set(name, Buffer.from(bytes))
    },
    appendFileSync: (name, bytes) => disk.set(name, Buffer.concat([disk.get(name), Buffer.from(bytes)])),
    readdirSync: () => options.interactive ? ['00-idle.json', '01-close.json'] : [],
    watch() {
      state.watchers++
      // A non-motion implementation must terminate too, so RED is an assertion,
      // not a hanging test. This is explicitly an external process adapter.
      if (!options.interactive) setImmediate(() => { if (child.stdin.writable) child.stdin.end(JSON.stringify({ op: 'close' })) })
      return { close() {} }
    },
  }
  const setTimer = (callback, ms) => {
    if (ms === 10000) {
      const timer = { unit: true, cancelled: false }
      setImmediate(() => { if (!timer.cancelled) { state.now += ms; callback() } })
      return timer
    }
    if (ms <= 20 || ms === 30000 || options.interactive && ms === 5000) {
      const timer = { unit: true, cancelled: false }
      if (ms <= 20 || options.interactive && ms === 5000) state.now += ms
      queueMicrotask(() => { if (!timer.cancelled) callback() })
      return timer
    }
    return setTimeout(callback, ms)
  }
  const clearTimer = timer => { if (timer?.unit) timer.cancelled = true; else clearTimeout(timer) }
  const module = { exports: {} }, nativeRequire = createRequire(file)
  const localRequire = name => name === 'node:fs' ? outputFs
    : name === 'node:child_process' ? { spawn(exe, args) {
      assert.equal(exe, runtime); assert.deepEqual(Array.from(args), ['--root', generation, '--dev-pipe'])
      state.spawned++; queueMicrotask(() => {
        if (!options.noInputCoverage) send('native-measure: input-coverage ' + JSON.stringify({ schemaVersion: 1, buildId, elapsedMs: 0, diagnostics: true }))
        if (options.startupInput) sendInput('CursorMoved', 100)
        send('native-measure: first-present ms=125 build=' + buildId)
      }); return child
    } }
    : name === 'node:perf_hooks' ? { performance: { now: () => state.now } }
    : name === './lib/incremental-evidence.cjs' ? { identity, plain: name => {
      if (!options.interactive) throw new Error('Unexpected command queue use')
      return { isFile: () => disk.has(name), size: disk.get(name)?.length || 0 }
    } }
    : name === './measure-scaffold.cjs' ? options.interactive ? {
      sample: async pid => metrics.processMetrics(JSON.stringify({ pid, cpuSeconds: 0, workingSet: 1000000,
        privateBytes: 500000, timestamp: state.now, inputTick: 1000, foregroundPid: pid,
        responding: true, windowVisible: true, minimized: false })),
      processTree: async pid => metrics.treeVerdict([{ pid, parentPid: 99, name: 'crabpad-native.exe' }], pid),
      waitForIdle: observe => nativeRequire('./measure-scaffold.cjs').waitForIdle(observe, {
        clock: () => state.now, sleep: async ms => { state.now += ms },
      }),
    } : { sample: () => { throw new Error('Unexpected PowerShell process sample') } }
    : nativeRequire(name)
  localRequire.main = options.cli ? module : null
  const process = { env: {}, argv: ['node', file, project, output, ...(options.cli || [])],
    get exitCode() { return state.exitCode }, set exitCode(value) { state.exitCode = value } }
  vm.runInNewContext(options.sourceControl || fs.readFileSync(file, 'utf8'), {
    require: localRequire, module, exports: module.exports, __dirname: path.dirname(file), process,
    setTimeout: setTimer, clearTimeout: clearTimer, performance: { now: () => state.now },
    console: { log: value => messages.push(String(value)), error: value => messages.push(String(value)) },
  }, { filename: file })
  return { api: module.exports, project, output, disk, state, requests, messages, snapshot,
    report() {
      const bytes = disk.get(path.join(output, 'motion.json'))
      assert.ok(bytes, 'motion observation must save the real classifier result or explicit failure')
      return JSON.parse(bytes)
    } }
}

async function observe(options = {}) {
  const h = harness(options)
  await h.api.run(h.project, h.output, { mode: 'motion' })
  assert.equal(h.state.closed, 1, 'automatic observation must request normal close exactly once')
  assert.equal(h.state.watchers, 0, 'automatic timing must not admit concurrent queue operations')
  return h
}

async function interactiveIdle(options = {}) {
  const h = harness({ ...options, interactive: true })
  await h.api.run(h.project, h.output, { mode: 'interactive' })
  assert.equal(h.state.closed, 1)
  assert.equal(h.state.watchers, 1)
  return { h, result: JSON.parse(h.disk.get(path.join(h.output, 'results/00-idle.json')).toString()) }
}
test('interactive idle control executes real settling and idle classifiers before input is inserted', async () => {
  const { result } = await interactiveIdle()
  assert.equal(result.status, 'IDLE_CPU_BUDGET_PASS')
  assert.equal(result.budgetPass, true)
  assert.equal(result.samples.length, 7)
})
for (const input of ['MouseWheel { delta: LineDelta(0.0, 1.0) }', 'Ime(Commit("unit"))',
  'CursorEntered { device_id: unit }', 'CursorLeft { device_id: unit }', 'Focused(true)', 'Focused(false)']) {
  test('interactive idle API refuses zero-input evidence for ' + input.split(/[ ({]/)[0], async () => {
    const { h, result } = await interactiveIdle({ input })
    assert.equal(result.status, 'IDLE_INTERRUPTED_BY_NATIVE_INPUT')
    assert.equal(result.budgetPass, false)
    assert.equal(h.state.exitCode, 1)
  })
}
test('idle input records remain authoritative when their stderr diagnostic arrives after the end snapshot', async () => {
  const { h, result } = await interactiveIdle({
    input: 'MouseInput { state: Pressed }', delayedDiagnostic: true,
  })
  assert.equal(result.nativeInputEvents, 1)
  assert.equal(result.status, 'IDLE_INTERRUPTED_BY_NATIVE_INPUT')
  assert.equal(result.budgetPass, false)
  assert.equal(h.state.exitCode, 1)
})

test('interactive idle criterion rejects a legacy three-family parser counterfactual', async () => {
  const current = fs.readFileSync(file, 'utf8')
  const control = current.replace('const inputs = nativeInputWindowCount(stdout, prepared.buildId, startSnapshot, endSnapshot)',
    'const inputs = (log.match(/\\[pointer-diag\\] incoming native_event=(?:CursorMoved|MouseInput|KeyboardInput)/g) || []).length')
  assert.notEqual(control, current)
  const { result } = await interactiveIdle({ input: 'MouseWheel { delta: LineDelta(0.0, 1.0) }', sourceControl: control })
  assert.throws(() => assert.equal(result.status, 'IDLE_INTERRUPTED_BY_NATIVE_INPUT'), { code: 'ERR_ASSERTION' })
})

test('bounded sampler schedules existing measure requests every 20ms for 8000ms', async () => {
  const h = harness()
  assert.equal(typeof h.api.collectMotionSamples, 'function', 'native motion collection needs a bounded sampler')
  const ids = []
  const result = await h.api.collectMotionSamples(async id => { ids.push(id); return h.snapshot(id) }, buildId)
  assert.equal(ids.length, 401)
  assert.equal(new Set(ids).size, 401)
  assert.equal(result.intervalMs, 20)
  assert.ok(result.durationMs >= 8000)
  assert.equal(result.sampleCount, 401)
  assert.equal(result.firstId, ids[0])
  assert.equal(result.lastId, ids.at(-1))
  assert.equal(result.startMs, 200)
  assert.equal(result.endMs, 8200)
})

for (const [name, options, before, after] of [
  ['startup native input', { startupInput: true }, 1, 0],
  ['post-window native input', { postWindowInput: true }, 0, 1],
]) {
  test('timing classifies but does not discard ' + name, async () => {
    const h = await observe(options), result = h.report()
    assert.equal(result.budgetPass, true)
    assert.deepEqual([result.inputWindow.before, result.inputWindow.within, result.inputWindow.after], [before, 0, after])
    assert.equal(result.nativeInputEvents, 0)
    assert.match(h.disk.get(path.join(h.output, 'native.log')).toString(), /incoming native_event=/)
  })
}

for (const [name, options, expected] of [
  ['startup input', { startupInput: true }, { status: 'TRANSITION_WINDOW_TIMING_PASS', window: [1, 0, 0], failures: [] }],
  ['in-window input', { input: true }, { status: 'TRANSITION_WINDOW_TIMING_FAIL', window: [0, 1, 0], failures: ['input'] }],
]) {
  test('stderr diagnostic pieces around a stdout record cannot splice ' + name + ' evidence', async () => {
    const h = await observe({ ...options, splicedDiagnostic: true }), result = h.report()
    assert.equal(result.status, expected.status, JSON.stringify(result))
    assert.deepEqual([result.inputWindow.before, result.inputWindow.within, result.inputWindow.after], expected.window)
    assert.deepEqual(result.failures.map(row => row.criterion), expected.failures)
    // The saved evidence log is the classifier's input: each record and each diagnostic stays on its own line.
    const saved = h.disk.get(path.join(h.output, 'native.log')).toString()
    assert.equal(saved.split(/\r?\n/).filter(line => line.startsWith('native-measure: input ')).length, 1)
    assert.match(saved, /\[pointer-diag\] incoming native_event=CursorMoved \{ device_id: DeviceId\(DeviceId\(0\)\) \} pointer_inside=true/)
    assert.equal(metrics.transitionTimingSummary(saved, buildId).status, expected.status)
  })
}

test('a multi-byte diagnostic character split across pipe chunks stays intact in the evidence', async () => {
  const h = await observe({ input: 'Ime(Commit("中文"))', splitUtf8: true }), result = h.report()
  assert.deepEqual([result.inputWindow.before, result.inputWindow.within, result.inputWindow.after], [0, 1, 0])
  assert.deepEqual(result.failures.map(row => row.criterion), ['input'])
  const saved = h.disk.get(path.join(h.output, 'native.log')).toString()
  assert.match(saved, /\[pointer-diag\] incoming native_event=Ime\(Commit\("中文"\)\)/)
  assert.doesNotMatch(saved, /\uFFFD/)
})

test('evidence decoding counterfactual: plain per-chunk toString corrupts the split character', async () => {
  const current = fs.readFileSync(file, 'utf8')
  const control = current.replace('outText.write(bytes)', 'bytes.toString()').replace('errText.write(bytes)', 'bytes.toString()')
  assert.notEqual(control, current)
  const h = await observe({ input: 'Ime(Commit("中文"))', splitUtf8: true, sourceControl: control }), result = h.report()
  const saved = h.disk.get(path.join(h.output, 'native.log')).toString()
  assert.match(saved, /\uFFFD/, 'the intact-character assertion must be able to fail')
  assert.deepEqual(result.failures.map(row => row.criterion), ['input'])
})

for (const options of [{ noInputCoverage: true }, { noInputTerminal: true }]) {
  test('timing cannot certify missing native input provenance ' + JSON.stringify(options), async () => {
    const h = await observe(options), result = h.report()
    assert.equal(result.budgetPass, false)
    assert.ok(result.failures.some(row => row.criterion === 'evidence'))
    assert.match(result.error, /input.*coverage|input.*terminal/i)
  })
}

test('motion mode records six classified spans from its actual protocol and closes normally', async () => {
  const h = await observe(), result = h.report()
  assert.equal(result.status, 'TRANSITION_WINDOW_TIMING_PASS')
  assert.equal(result.budgetPass, true)
  assert.deepEqual(result.episodes.map(row => row.durationMs), Array(6).fill(340))
  assert.equal(h.requests.length, 401)
  assert.equal(result.fixture, 'motion')
  assert.match(result.boundaries.join(' '), /not.*desktop|not.*pixel|not.*global/i)
  const raw = h.disk.get(path.join(h.output, 'native.log')).toString()
  assert.equal(metrics.transitionTimingSummary(raw, buildId).budgetPass, true)
})

for (const [name, options, reason] of [
  ['missing CSS provenance', { missingCss: true }, /CSS.*deadline|deadline.*CSS/i],
  ['negative CSS provenance', { badCss: -1 }, /CSS.*deadline|deadline.*CSS/i],
  ['string CSS provenance', { badCss: '10' }, /CSS.*deadline|deadline.*CSS/i],
  ['wrong generation', { wrongBuild: true }, /generation|build/i],
  ['missing actual response', { dropSnapshot: true }, /Missing actual native snapshot/],
]) {
  test('motion collection fails closed for ' + name, async () => {
    const h = await observe(options), result = h.report()
    assert.equal(result.budgetPass, false)
    assert.equal(result.status, 'TRANSITION_WINDOW_TIMING_FAIL')
    assert.match(result.error, reason)
    assert.equal(h.requests.length, 1)
    assert.equal(h.state.exitCode, 1)
    assert.ok(h.disk.has(path.join(h.output, 'native.log')))
  })
}

for (const [name, options, criterion] of [
  ['generic timers only', { timerOnly: true }, 'episodes'],
  ['slow overlapping control', { slow: true, fixture: 'motion-slow' }, 'duration'],
  ['endpoint-only presentation', { endpointsOnly: true }, 'frames'],
  ['stderr native input', { input: true }, 'input'],
  ['unpaired stderr input after process exit', { lateInput: true }, 'evidence'],
  ['broken observation pipe', { pipeError: true }, 'protocol'],
  ['nonzero runtime exit', { exit: 7 }, 'exit'],
]) {
  test('received ' + name + ' cannot publish timing PASS', async () => {
    const h = await observe(options), result = h.report()
    assert.equal(result.budgetPass, false)
    assert.equal(result.status, 'TRANSITION_WINDOW_TIMING_FAIL')
    assert.ok(result.failures.some(row => row.criterion === criterion), JSON.stringify(result))
    assert.equal(h.state.exitCode, 1)
  })
}

test('missing native complete terminal is recorded as failure, never synthesized', async () => {
  const h = harness({ noTerminal: true })
  await assert.rejects(() => h.api.run(h.project, h.output, { mode: 'motion' }), /terminal|counter/i)
  const result = h.report()
  assert.equal(result.budgetPass, false)
  assert.match(result.error, /terminal/i)
  assert.doesNotMatch(h.disk.get(path.join(h.output, 'native.log')).toString(), /native-measure: complete/)
})

test('unacknowledged normal close times out with failure evidence and bounded process cleanup', async () => {
  const h = harness({ ignoreClose: true })
  await assert.rejects(() => h.api.run(h.project, h.output, { mode: 'motion' }), /normal close timeout/i)
  const result = h.report()
  assert.equal(result.budgetPass, false)
  assert.equal(result.status, 'TRANSITION_WINDOW_TIMING_FAIL')
  assert.ok(result.failures.some(row => row.criterion === 'close'))
  assert.equal(h.state.killed, 1)
  assert.equal(h.state.exitCode, 1)
  assert.doesNotMatch(h.disk.get(path.join(h.output, 'native.log')).toString(), /native-measure: complete/)
})

test('default interactive mode keeps its queue watcher and performs no automatic motion sampling', async () => {
  const h = harness({ fixture: 'interactive' })
  await h.api.run(h.project, h.output)
  assert.equal(h.state.watchers, 1)
  assert.equal(h.state.closed, 1)
  assert.equal(h.state.killed, 0)
  assert.equal(h.requests.length, 0)
  assert.equal(h.disk.has(path.join(h.output, 'motion.json')), false)
  assert.equal(h.state.exitCode, 0)
  assert.equal(JSON.parse(h.disk.get(path.join(h.output, 'terminal.json'))).status, 'CLOSED_OBSERVATIONS_NOT_GLOBAL_ACCEPTANCE')
})

for (const options of [null, [], { mode: 'unknown' }, { mode: true }, { mode: 'motion', force: true }]) {
  test('invalid observation options reject before output: ' + JSON.stringify(options), async () => {
    const h = harness()
    await assert.rejects(() => h.api.run(h.project, h.output, options), /Invalid live observation (options|mode)/)
    assert.equal(h.state.spawned, 0)
    assert.equal(h.disk.has(path.join(h.output, 'native.log')), false)
  })
}

test('interactive prepared source cannot masquerade as a timed motion fixture', async () => {
  const h = harness({ fixture: 'interactive' })
  await assert.rejects(() => h.api.run(h.project, h.output, { mode: 'motion' }), /motion.*preparation|preparation.*motion/i)
  assert.equal(h.state.spawned, 0)
})

test('CLI --motion reaches automatic collection and the real classifier', async () => {
  const h = harness({ cli: ['--motion'] })
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(h.state.exitCode, 0, h.messages.join('\n'))
  assert.equal(h.report().budgetPass, true)
  assert.equal(h.requests.length, 401)
})

test('CLI unknown option rejects before any native spawn', async () => {
  const h = harness({ cli: ['--unknown'] })
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(h.state.exitCode, 1)
  assert.equal(h.state.spawned, 0)
  assert.match(h.messages.join(' '), /Usage:/)
})
