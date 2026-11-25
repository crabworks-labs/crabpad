const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { EventEmitter } = require('node:events')
const { createHash } = require('node:crypto')

// Execute real measure + metric classifiers. These explicit boundary adapters
// are NOT a real native executable, PowerShell sample, GUI or CPU certificate.
const tools = path.resolve(__dirname, '..')
const root = path.resolve(tools, '..')
const code = fs.readFileSync(path.join(tools, 'measure-scaffold.cjs'), 'utf8')
const digest = bytes => createHash('sha256').update(bytes).digest('hex')
const selected = path.join(root, 'target', 'unit-selected')

function fixture(settings = {}) {
  const selectedExe = path.join(selected, 'release/crabpad-native.exe')
  const defaultExe = path.join(root, 'target/release/crabpad-native.exe')
  const generation = path.join(root, 'target', 'unit-generation')
  const output = path.join(root, 'target', 'unit-measurement.json')
  const selectedBytes = Buffer.from('current boundary-adapter bytes; NOT a native executable')
  const defaultBytes = Buffer.from('stale boundary-adapter bytes; NOT a native executable')
  const memory = new Map([
    [selectedExe, selectedBytes], [defaultExe, defaultBytes],
    [path.join(generation, 'assets.manifest.json'), Buffer.from(JSON.stringify({
      buildId: 'unit-generation', assets: [{ path: 'dev.json' }]
    }))]
  ])
  const writes = [], reads = [], launches = [], messages = [], denied = new Set()
  const processState = { env: { ...(settings.env || {}) }, exitCode: 0 }
  let now = 0, snapshots = 0, sampleCount = 0, frames = 2
  let buildId = 'unit-generation', native, closeDone
  const fullyClosed = new Promise(resolve => { closeDone = resolve })
  const normalize = file => path.resolve(file)
  const io = {
    existsSync: file => memory.has(normalize(file)),
    readFileSync(file, encoding) {
      const key = normalize(file)
      reads.push(key)
      if (denied.has(key)) throw Object.assign(new Error('EACCES: ' + file), { code: 'EACCES' })
      const value = memory.get(key)
      if (value === undefined) throw Object.assign(new Error('ENOENT: ' + file), { code: 'ENOENT' })
      return encoding ? value.toString(encoding) : Buffer.from(value)
    },
    writeFileSync(file, data, options) {
      const key = normalize(file)
      if (options && options.flag === 'wx' && memory.has(key)) {
        throw Object.assign(new Error('EEXIST: ' + file), { code: 'EEXIST' })
      }
      writes.push(key); memory.set(key, Buffer.from(data))
    },
    appendFileSync(file, data) {
      const key = normalize(file)
      if (!memory.has(key)) throw Object.assign(new Error('ENOENT: ' + file), { code: 'ENOENT' })
      memory.set(key, Buffer.concat([memory.get(key), Buffer.from(data)]))
    }
  }
  const fakeTimeout = (callback, ms) => {
    const token = { cancelled: false }
    const fire = () => { if (!token.cancelled) { now += ms; callback() } }
    if (ms >= 30000) setImmediate(() => setImmediate(fire))
    else queueMicrotask(fire)
    return token
  }
  const spawn = (file, args, options) => {
    launches.push({ file, args, options })
    if (file === 'powershell.exe') {
      const child = new EventEmitter()
      child.stdout = new EventEmitter(); child.stderr = new EventEmitter()
      const tree = args.includes('-Command')
      const packet = tree ? [{ pid: 15001, parentPid: 999, name: 'crabpad-native.exe' }] : {
        pid: 15001, cpuSeconds: sampleCount++ * (settings.cpuPerSample || 0),
        workingSet: 1000000, privateBytes: 500000, timestamp: now, inputTick: 1000,
        foregroundPid: 15001, responding: true, windowVisible: true, minimized: false
      }
      queueMicrotask(() => {
        child.stdout.emit('data', Buffer.from(JSON.stringify(packet)))
        child.emit('exit', 0, null); child.emit('close', 0, null)
      })
      return child
    }
    if (!settings.lifecycle) throw new Error('STOP_AT_REAL_PROCESS_BOUNDARY')
    native = new EventEmitter()
    native.pid = 15001; native.exitCode = null; native.closed = false
    native.stdout = new EventEmitter(); native.stderr = new EventEmitter()
    let closing = false, inputSequence = 0, delayedDiagnostic = null
    const send = text => native.stdout.emit('data', Buffer.from(text))
    const command = line => {
      const value = JSON.parse(line)
      if (value.op === 'measure') {
        if (settings.nativeInput && value.id === 'idle-end') {
          const event = typeof settings.nativeInput === 'string' ? settings.nativeInput : 'CursorMoved unit-input'
          const focus = event.startsWith('Focused(') ? event.slice(0, event.indexOf(')') + 1) : null
          const kind = event.startsWith('Ime(Commit') ? 'ImeCommit'
            : event.startsWith('Ime(Preedit') ? 'ImePreedit' : focus || event.split(/[ ({]/, 1)[0]
          send('native-measure: input ' + JSON.stringify({ schemaVersion: 1, buildId, sequence: ++inputSequence, kind, elapsedMs: now }) + '\n')
          delayedDiagnostic = '[pointer-diag] incoming native_event=' + event + '\n'
          if (!settings.lateDiagnostic) native.stderr.emit('data', Buffer.from(delayedDiagnostic))
        }
        send('native-measure: snapshot ' + JSON.stringify({
          id: value.id, buildId, elapsedMs: now, frames, wakeups: ++snapshots,
          deadlineWakeups: 0, inputEvents: inputSequence, nextDeadlineMs: null, cssDeadlineMs: null,
          viewport: { width: 2000, height: 1400, dpi: 2 },
          resources: { jsUsedBytes: 4096, jsAllocatedBytes: 8192, jsObjects: 10, nodes: 2 }
        }) + '\n')
      } else if (value.op === 'update') {
        buildId = path.basename(value.root); frames++
        send('dev: APPLY build=' + buildId + '\n')
      } else if (value.op === 'close' && !closing) {
        closing = true
        if (settings.lateDiagnostic && delayedDiagnostic) native.stderr.emit('data', Buffer.from(delayedDiagnostic))
        queueMicrotask(() => {
          send('native-measure: complete frames=' + frames + ' wakeups=' + (snapshots + 1) +
            ' deadlineWakeups=0 elapsedMs=' + now + '\n')
          const closeCode = settings.closeCode === undefined ? 0 : settings.closeCode
          const closeSignal = settings.closeSignal || null
          native.exitCode = closeCode; native.emit('exit', closeCode, closeSignal)
          setImmediate(() => {
            if (settings.changeOnClose) memory.set(normalize(file), Buffer.from('changed invocation bytes'))
            if (settings.selectDefaultOnClose) processState.env.CARGO_TARGET_DIR = path.join(root, 'target')
            if (settings.deleteOnClose) memory.delete(normalize(file))
            if (settings.denyOnClose) denied.add(normalize(file))
            if (settings.trailing) {
              send('unit stdout drained after exit before close\n')
              native.stderr.emit('data', Buffer.from('unit stderr drained after exit before close\n'))
            }
            native.closed = true; native.emit('close', closeCode, closeSignal); closeDone()
          })
        })
      }
    }
    native.stdin = { write: command, end: command }
    queueMicrotask(() => {
      send('native-measure: input-coverage ' + JSON.stringify({ schemaVersion: 1, buildId, elapsedMs: 0, diagnostics: true }) + '\n')
      now += 1
      send('native-measure: first-present ms=1 build=unit-generation\n')
    })
    return native
  }
  const lookup = name => name === 'node:fs' ? io
    : name === 'node:child_process' ? { spawn }
    : name === 'node:path' && settings.cwd ? { ...path, resolve: (...values) => path.resolve(settings.cwd, ...values) }
    : require(name.startsWith('./') ? path.resolve(tools, name) : name)
  const module = { exports: {} }
  // Only explicitly named counterfactual cases supply sourceControl; normal cases execute current source.
  vm.compileFunction(settings.sourceControl || code, ['require', 'module', '__dirname', 'process', 'setTimeout',
    'clearTimeout', 'Date', 'performance', 'console'])(lookup, module, tools, processState,
    fakeTimeout, token => { token.cancelled = true }, { now: () => now },
    { now: () => now }, { log: text => messages.push(text) })
  return {
    selectedExe, defaultExe, generation, output, memory, writes, reads, launches, denied,
    expected: digest(selectedBytes), defaultExpected: digest(defaultBytes), processState, messages,
    get native() { return native }, api: module.exports,
    run: (options, resultPath = output) => module.exports.measure(generation, resultPath, options),
    drain: () => native ? fullyClosed : Promise.resolve()
  }
}

const chosen = settings => fixture({ ...settings, env: { CARGO_TARGET_DIR: selected } })

async function selectorReevaluates(sourceControl) {
  const f = fixture({ sourceControl })
  await assert.rejects(f.run(), /STOP_AT_REAL_PROCESS_BOUNDARY/)
  f.processState.env.CARGO_TARGET_DIR = selected
  await assert.rejects(f.run(undefined, f.output + '.second.json'), /STOP_AT_REAL_PROCESS_BOUNDARY/)
  assert.equal(f.launches[0].file, f.defaultExe)
  assert.equal(f.launches[1].file, f.selectedExe)
}
async function closePathStaysFrozen(sourceControl) {
  const f = chosen({ lifecycle: true, selectDefaultOnClose: true, sourceControl })
  try {
    const result = await f.run({ runtimeSha256: f.expected })
    assert.equal(f.processState.env.CARGO_TARGET_DIR, path.join(root, 'target'))
    assert.deepEqual(result.runtime, { path: f.selectedExe, sha256: f.expected, expectedSha256: f.expected })
    assert.equal(f.reads.at(-1), f.selectedExe)
    assert.equal(f.native.closed, true)
  } finally { await f.drain() }
}

test('default runtime selection remains repository target when CARGO_TARGET_DIR is absent', async () => {
  const f = fixture()
  await assert.rejects(f.run(), /STOP_AT_REAL_PROCESS_BOUNDARY/)
  assert.equal(f.launches[0].file, f.defaultExe)
})
test('absolute CARGO_TARGET_DIR measures selected current bytes instead of stale default', async () => {
  const f = chosen()
  await assert.rejects(f.run(), /STOP_AT_REAL_PROCESS_BOUNDARY/)
  assert.equal(f.launches[0].file, f.selectedExe)
})
test('relative CARGO_TARGET_DIR resolves before selecting the native executable', async () => {
  for (const cwd of [root, path.join(root, 'backend'), path.dirname(root)]) {
    const f = fixture({ cwd, env: { CARGO_TARGET_DIR: path.join('target', 'unit-selected') } })
    await assert.rejects(f.run(), /STOP_AT_REAL_PROCESS_BOUNDARY/)
    assert.equal(f.launches[0].file, f.selectedExe, cwd)
  }
})
test('relative runtime selection rejects the caller-cwd counterfactual', async () => {
  const control = code.replace("  const target=path.resolve(root,process.env.CARGO_TARGET_DIR||'target')",
    "  const target=path.resolve(process.env.CARGO_TARGET_DIR||path.join(root,'target'))")
  assert.notEqual(control, code, 'counterfactual must change the executed selector')
  const f = fixture({ cwd: path.join(root, 'backend'), sourceControl: control,
    env: { CARGO_TARGET_DIR: path.join('target', 'unit-selected') } })
  await assert.rejects(f.run(), error => error.code === 'ENOENT')
  assert.equal(f.launches.length, 0)
})
test('missing selected runtime fails before any raw output and never falls back', async () => {
  const f = chosen(); f.memory.delete(f.selectedExe)
  await assert.rejects(f.run(), error => error.code === 'ENOENT')
  assert.equal(f.launches.length, 0); assert.equal(f.writes.length, 0)
})
test('unreadable selected runtime fails before any raw output and never falls back', async () => {
  const f = chosen(); f.denied.add(f.selectedExe)
  await assert.rejects(f.run(), error => error.code === 'EACCES')
  assert.equal(f.launches.length, 0); assert.equal(f.writes.length, 0)
})
test('expected SHA-256 mismatch fails before raw evidence or native launch', async () => {
  const f = chosen()
  await assert.rejects(f.run({ runtimeSha256: '0'.repeat(64) }), /runtime.*hash.*mismatch/i)
  assert.equal(f.launches.length, 0); assert.equal(f.writes.length, 0)
})
test('matching expected SHA-256 reaches the selected native process boundary', async () => {
  const f = chosen()
  await assert.rejects(f.run({ runtimeSha256: f.expected }), /STOP_AT_REAL_PROCESS_BOUNDARY/)
  assert.equal(f.launches[0].file, f.selectedExe)
})
for (const value of [null, 1, {}, 'A'.repeat(64), 'a'.repeat(63), '']) {
  test('invalid expected runtime SHA-256 fails before launch: ' + JSON.stringify(value), async () => {
    const f = chosen()
    await assert.rejects(f.run({ runtimeSha256: value }), /invalid.*expected.*sha-?256/i)
    assert.equal(f.launches.length, 0); assert.equal(f.writes.length, 0)
  })
}
test('complete invocation records selected file bytes and explicit expected identity', async t => {
  const f = chosen({ lifecycle: true }); t.after(() => f.drain())
  const result = await f.run({ runtimeSha256: f.expected })
  assert.deepEqual(result.runtime, { path: f.selectedExe, sha256: f.expected, expectedSha256: f.expected })
  assert.deepEqual(JSON.parse(f.memory.get(f.output).toString()).runtime, result.runtime)
  assert.equal(result.budgetPass, true); assert.equal(f.native.closed, true)
})
test('unconstrained default invocation still records actual file identity with null expectation', async t => {
  const f = fixture({ lifecycle: true }); t.after(() => f.drain())
  const result = await f.run()
  assert.deepEqual(result.runtime, { path: f.defaultExe, sha256: f.defaultExpected, expectedSha256: null })
})
test('runtime byte mutation before close rejects and cannot publish a result', async t => {
  const f = chosen({ lifecycle: true, changeOnClose: true }); t.after(() => f.drain())
  await assert.rejects(f.run({ runtimeSha256: f.expected }), /runtime.*changed.*observation/i)
  assert.equal(f.memory.has(f.output), false)
})
test('post-exit stdio is collected through actual close before report publication', async t => {
  const f = chosen({ lifecycle: true, trailing: true }); t.after(() => f.drain())
  const result = await f.run({ runtimeSha256: f.expected })
  assert.match(result.log, /unit stderr drained after exit before close/)
  assert.match(result.protocolLog, /unit stdout drained after exit before close/)
  assert.equal(f.native.closed, true)
})
async function idleInputControl(event, sourceControl) {
  const f = chosen({ lifecycle: true, nativeInput: event, sourceControl })
  try {
    const result = await f.run({ runtimeSha256: f.expected })
    assert.equal(result.status, 'IDLE_INTERRUPTED_BY_NATIVE_INPUT')
    assert.equal(result.budgetPass, false)
    assert.equal(f.processState.exitCode, 1)
  } finally { await f.drain() }
}
for (const event of ['MouseWheel { delta: LineDelta(0.0, 1.0) }', 'Ime(Preedit("unit", Some((0, 4))))',
  'CursorEntered { device_id: unit }', 'CursorLeft { device_id: unit }', 'Focused(true)', 'Focused(false)']) {
  test('real measurement API refuses zero-input idle for ' + event.split(/[ ({]/)[0], async () => {
    await idleInputControl(event)
  })
}
test('normal-close idle remains interrupted when stderr diagnostic arrives after the final snapshot', async t => {
  const f = chosen({ lifecycle: true, nativeInput: 'Focused(false)', lateDiagnostic: true }); t.after(() => f.drain())
  const result = await f.run({ runtimeSha256: f.expected })
  assert.equal(result.status, 'IDLE_INTERRUPTED_BY_NATIVE_INPUT')
  assert.equal(result.nativeInputEvents, 1)
  assert.ok(result.log.includes('Focused(false)'))
})

test('idle measurement behavior rejects a legacy three-family counterfactual', async () => {
  const control = code.replace('    const pointerEvents=normalCloseIdleInputCount(stdout,manifest.buildId,idleCounters.start,idleCounters.end)',
    '    const pointerEvents=(log.match(/CursorMoved|MouseInput|KeyboardInput/g)||[]).length')
  assert.notEqual(control, code)
  await assert.rejects(idleInputControl('MouseWheel { delta: LineDelta(0.0, 1.0) }', control), { code: 'ERR_ASSERTION' })
})

test('runtime identity never masks the existing native-input failure decision', async t => {
  const f = chosen({ lifecycle: true, nativeInput: true }); t.after(() => f.drain())
  const result = await f.run({ runtimeSha256: f.expected })
  assert.equal(result.status, 'IDLE_INTERRUPTED_BY_NATIVE_INPUT')
  assert.equal(result.budgetPass, false); assert.equal(f.processState.exitCode, 1)
  assert.equal(result.runtime?.sha256, f.expected)
})
test('runtime identity never masks the existing single-core CPU budget failure', async t => {
  const f = chosen({ lifecycle: true, cpuPerSample: 0.2 }); t.after(() => f.drain())
  const result = await f.run({ runtimeSha256: f.expected })
  assert.equal(result.status, 'IDLE_CPU_BUDGET_FAIL')
  assert.equal(result.budgetPass, false); assert.equal(f.processState.exitCode, 1)
  assert.equal(result.runtime?.sha256, f.expected)
})
test('existing HMR options and snapshot helpers retain their public behavior', async t => {
  const f = chosen({ lifecycle: true }); t.after(() => f.drain())
  const update = path.join(path.dirname(f.generation), 'unit-update')
  const result = await f.run({ runtimeSha256: f.expected, updates: [update] })
  assert.equal(result.hotUpdates.length, 1)
  assert.equal(result.hotUpdates[0].runtime.buildId, 'unit-update')
  assert.equal(result.runtime?.sha256, f.expected)
  assert.deepEqual(Object.keys(f.api).sort(), ['measure', 'normalCloseIdleInputCount', 'processTree', 'sample', 'waitForIdle'])
})
test('development local-pipe prerequisite still rejects before evidence creation', async () => {
  const f = chosen()
  f.memory.set(path.join(f.generation, 'assets.manifest.json'), Buffer.from(JSON.stringify({
    buildId: 'unit-generation', assets: [{ path: 'app.cjs' }]
  })))
  await assert.rejects(f.run(), /development generation|parent pipe/)
  assert.equal(f.launches.length, 0); assert.equal(f.writes.length, 0)
})
test('existing evidence cannot be overwritten', async () => {
  const f = chosen(); f.memory.set(f.output, Buffer.from('previous evidence'))
  await assert.rejects(f.run(), /overwrite measurement evidence/)
  assert.equal(f.memory.get(f.output).toString(), 'previous evidence')
  assert.equal(f.launches.length, 0)
})
test('result location remains restricted to target', async () => {
  const f = chosen()
  await assert.rejects(f.run({}, path.join(root, 'outside-measurement.json')), /under target/)
  assert.equal(f.launches.length, 0); assert.equal(f.writes.length, 0)
})

test('one module instance reevaluates the selected runtime on each call', async () => {
  await selectorReevaluates()
})
test('same-instance behavior criterion rejects a module-load cached selector', async () => {
  // Named counterfactual executes changed real JS logic; no source file is edited.
  // The CARGO_TARGET_DIR expression stays present, so a literal-presence lock misses it.
  const declaration = "async function measure(generation,output,{updates=[],runtimeSha256}={}){"
  const selection = "  const target=path.resolve(root,process.env.CARGO_TARGET_DIR||'target')"
  const control = code.replace(declaration,
    "const invocationCachedTarget=path.resolve(root,process.env.CARGO_TARGET_DIR||'target')\n" + declaration)
    .replace(selection, '  const target=invocationCachedTarget')
  assert.notEqual(control, code, 'counterfactual setup must actually change the executed program')
  await assert.rejects(selectorReevaluates(control), { code: 'ERR_ASSERTION' })
})
test('close-time CARGO_TARGET_DIR changes cannot reselect the frozen measured file', async () => {
  await closePathStaysFrozen()
})
test('frozen-path behavior criterion rejects post-close target reselection', async () => {
  const original = "      const finalSha256=crypto.createHash('sha256').update(fs.readFileSync(exe)).digest('hex')"
  const control = code.replace(original,
    "      const finalSha256=crypto.createHash('sha256').update(fs.readFileSync(path.join(path.resolve(root,process.env.CARGO_TARGET_DIR||'target'),'release/crabpad-native.exe'))).digest('hex')")
  assert.notEqual(control, code, 'counterfactual setup must actually change the executed program')
  await assert.rejects(closePathStaysFrozen(control), /Runtime measurement binary changed during observation/)
})
for (const [action, code] of [['deleteOnClose', 'ENOENT'], ['denyOnClose', 'EACCES']]) {
  test('close-time ' + action + ' rejects without publishing result evidence', async t => {
    const f = chosen({ lifecycle: true, [action]: true }); t.after(() => f.drain())
    await assert.rejects(f.run({ runtimeSha256: f.expected }), error => error.code === code)
    assert.equal(f.memory.has(f.output), false)
    assert.equal(f.native.closed, true)
  })
}
for (const [closeCode, closeSignal] of [[3, null], [null, 'SIGTERM']]) {
  test('inherited abnormal exit cannot be called successful from saved leaf CPU PASS: ' +
    JSON.stringify([closeCode, closeSignal]), async t => {
    const f = chosen({ lifecycle: true, closeCode, closeSignal }); t.after(() => f.drain())
    await assert.rejects(f.run({ runtimeSha256: f.expected }),
      new RegExp('Runtime measurement exit=' + closeCode + ' signal=' + closeSignal))
    assert.equal(f.memory.has(f.output), true, 'the explicitly preserved legacy JSON-before-exit-rejection order')
    const saved = JSON.parse(f.memory.get(f.output).toString())
    assert.equal(saved.status, 'IDLE_CPU_BUDGET_PASS')
    assert.equal(saved.budgetPass, true, 'this is only the saved idle subcriterion')
    assert.deepEqual(saved.exit, { code: closeCode, signal: closeSignal })
    assert.equal(saved.runtime.sha256, f.expected)
    assert.equal(saved.exit.code === 0 && saved.exit.signal === null, false)
  })
}
