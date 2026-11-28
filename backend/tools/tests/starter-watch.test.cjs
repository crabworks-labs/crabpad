const { testTempRoot } = require('../../../tools/tests/helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { EventEmitter } = require('node:events')
const { spawn } = require('node:child_process')
const { performance } = require('node:perf_hooks')
const root = path.resolve(__dirname, '../../..')
const implementation = path.join(root, 'backend/tools/lib/scaffold-watch.cjs')
const createSourceWatcher = fs.existsSync(implementation) ? require(implementation).createSourceWatcher : undefined
const missingApi = 'API_MISSING: scaffold-watch.cjs must export createSourceWatcher; filesystem semantics have not run'
const waitMs = 5000
const quietMs = 250

function behavior(name, run) {
  test(name, { skip: typeof createSourceWatcher !== 'function' && missingApi, timeout: 20000 }, run)
}

function fixture(t) {
  const temporary = testTempRoot(root)
  fs.mkdirSync(temporary, { recursive: true })
  const directory = fs.mkdtempSync(path.join(temporary, 'starter-watch-'))
  const project = path.join(directory, '作者 project')
  const outside = path.join(directory, 'shared outside')
  fs.mkdirSync(project)
  fs.mkdirSync(outside)
  const releases = []
  t.after(() => {
    for (const release of releases.reverse()) release()
    fs.rmSync(directory, { recursive: true, force: true })
  })
  const write = (file, text = 'export default 1\n') => {
    fs.mkdirSync(path.dirname(file), { recursive: true })
    fs.writeFileSync(file, text)
    return file
  }
  return { project, outside, write, release: fn => releases.push(fn) }
}

function observe(t, f) {
  const events = new EventEmitter()
  const errors = []
  const watcher = createSourceWatcher({
    root: f.project,
    onChange: (file, type) => events.emit('change', file, type),
    onError: error => errors.push(error),
  })
  f.release(() => watcher.close())
  t.after(() => assert.deepEqual(errors, [], 'ordinary edits must not conceal watcher errors'))
  return { watcher, events }
}

function nextEvent(emitter, predicate, label) {
  let timer, listener
  const cancel = () => { clearTimeout(timer); emitter.off('change', listener) }
  const promise = new Promise((resolve, reject) => {
    listener = (...args) => {
      if (!predicate(...args)) return
      cancel()
      resolve(args)
    }
    emitter.on('change', listener)
    timer = setTimeout(() => {
      cancel()
      reject(new Error(`WATCH_TIMEOUT: ${label}; no matching fs.watch event within ${waitMs}ms`))
    }, waitMs)
  })
  return { promise, cancel }
}

async function changed(events, file, action) {
  const event = nextEvent(events, actual => actual === file, `change for ${file}`)
  try {
    action()
    await event.promise
  } finally { event.cancel() }
}

// Negative assertions are armed before the write. A separate native directory watcher must
// witness that write, then the assertion stays armed for a bounded delivery window. A missing
// OS event is a failure, not a quiet/success result; no blind sleep stands in for delivery.
async function ignored(events, file, action = () => fs.appendFileSync(file, '\nignored')) {
  const control = fs.watch(path.dirname(file))
  const delivered = nextEvent(control, (_type, name) => String(name) === path.basename(file), `control delivery for ${file}`)
  let timer, listener, onError
  const unexpected = new Promise((resolve, reject) => {
    listener = (actual, type) => reject(new Error(`UNEXPECTED_CHANGE: ${actual} (${type}) while editing ignored ${file}`))
    events.on('change', listener)
    onError = reject
    control.on('error', onError)
  })
  try {
    action()
    await Promise.race([
      unexpected,
      delivered.promise.then(() => new Promise(resolve => { timer = setTimeout(resolve, quietMs) })),
    ])
  } finally {
    clearTimeout(timer)
    delivered.cancel()
    events.off('change', listener)
    control.off('error', onError)
    control.close()
  }
}

// This seam captures real native handles; it never replaces fs.watch delivery. Only the
// explicit emit('error', ...) in the EPERM cases is controlled. Restore before the next test.
function recordWatches(f) {
  const original = fs.watch
  const records = []
  fs.watch = function (...args) {
    const watcher = Reflect.apply(original, fs, args)
    const close = watcher.close.bind(watcher)
    const record = { directory: path.resolve(args[0]), watcher, closed: false }
    watcher.close = () => { record.closed = true; return close() }
    records.push(record)
    return watcher
  }
  f.release(() => { fs.watch = original })
  return records
}

const directoryIdentity = directory => {
  const stat = fs.statSync(directory, { bigint: true })
  return `${stat.dev}:${stat.ino}:${stat.birthtimeNs}`
}

for (const location of ['retained directory', 'new nested directory']) {
  behavior(`real fs.watch: enabling fallback preserves queued rescue creation in ${location}`, async t => {
    const f = fixture(t)
    const input = f.write(path.join(f.project, 'src/entry.js'))
    const rescue = path.join(f.project, location === 'retained directory' ? 'src/rescue.ts' : 'rescue/deep/value.ts')
    const { watcher, events } = observe(t, f)
    watcher.replace([input])
    watcher.setFallback(false)
    const control = fs.watch(f.project, { recursive: true })
    const relative = path.relative(f.project, rescue)
    const delivered = nextEvent(control, (_type, name) => String(name) === relative, 'real rescue creation before enabling fallback')
    const event = nextEvent(events, file => file === rescue, 'queued rescue creation after enabling fallback')
    try {
      f.write(rescue)
      watcher.setFallback(true)
      await Promise.all([event.promise, delivered.promise])
    } finally { event.cancel(); delivered.cancel(); control.close() }
    await changed(events, rescue, () => fs.appendFileSync(rescue, '\ncontinued rescue edit'))
  })
}

behavior('real fs.watch: restoring fallback does not report unchanged author files', async t => {
  const f = fixture(t)
  const input = f.write(path.join(f.project, 'src/entry.js'))
  f.write(path.join(f.project, 'rescue/unchanged.ts'))
  const output = f.write(path.join(f.project, 'target/output.js'))
  const { watcher, events } = observe(t, f)
  watcher.replace([input])
  watcher.setFallback(false)
  await ignored(events, output, () => {
    watcher.setFallback(true)
    fs.appendFileSync(output, '\nreal ignored control event')
  })
})

behavior('controlled old-handle EPERM after real directory recreation reattaches by directory identity', async t => {
  const f = fixture(t)
  const file = f.write(path.join(f.outside, 'replaced/value.ts'))
  const directory = path.dirname(file)
  const records = recordWatches(f)
  const { watcher, events } = observe(t, f)
  watcher.replace([file])
  watcher.setFallback(false)
  const old = records.find(record => record.directory === directory && !record.closed)
  assert.ok(old, 'the native directory handle must be present before the race')
  const before = directoryIdentity(directory)
  const reported = []
  events.on('change', file => reported.push(file))
  fs.rmSync(directory, { recursive: true })
  f.write(file, 'export default 2\n')
  const after = directoryIdentity(directory)
  assert.notEqual(after, before, 'positive control must genuinely replace the directory, not just its contents')
  // The removal and metadata above are real. Inject only the old handle's error before
  // pending parent rename callbacks can repair it, making the Windows ordering deterministic.
  old.watcher.emit('error', Object.assign(new Error('controlled old-handle EPERM'), { code: 'EPERM' }))
  assert.ok(old.closed, 'the obsolete native handle must be closed')
  assert.ok(records.some(record => record !== old && record.directory === directory && !record.closed), 'replacement identity must have a live directory watcher')
  assert.ok(reported.includes(file), 'recreation must not disappear while reattaching')
  await changed(events, file, () => fs.appendFileSync(file, '\nreal event on replacement handle'))
})

behavior('controlled same-identity EPERM reports failure and closes every real directory handle', async t => {
  const f = fixture(t)
  const file = f.write(path.join(f.outside, 'unchanged/value.ts'))
  const records = recordWatches(f)
  const errors = [], events = new EventEmitter()
  const watcher = createSourceWatcher({ root: f.project, onChange: (...args) => events.emit('change', ...args), onError: error => errors.push(error) })
  f.release(() => watcher.close())
  watcher.replace([file])
  watcher.setFallback(false)
  const directory = path.dirname(file)
  const active = records.find(record => record.directory === directory && !record.closed)
  assert.ok(active)
  const before = directoryIdentity(directory)
  const denied = Object.assign(new Error('controlled genuine EPERM'), { code: 'EPERM' })
  active.watcher.emit('error', denied)
  assert.equal(directoryIdentity(directory), before, 'same-identity control must not replace the directory')
  assert.equal(errors.length, 1)
  assert.equal(errors[0].cause, denied)
  assert.ok(errors[0].message.includes(directory))
  assert.ok(records.every(record => record.closed), 'same-identity permission failure cannot leave a partially live watcher')
  await ignored(events, file)
})

behavior('archived unnamed ancestor notification only reconciles watched directory identities', async t => {
  const f = fixture(t)
  const files = Array.from({ length: 300 }, (_, index) => f.write(path.join(f.project, 'src', `input-${index}.js`)))
  const records = recordWatches(f)
  const { watcher, events } = observe(t, f)
  watcher.replace(files)
  watcher.setFallback(false)
  await changed(events, files[0], () => fs.appendFileSync(files[0], '\nwarmup'))
  const ancestor = path.dirname(path.dirname(f.project))
  const handle = records.find(record => record.directory === ancestor && !record.closed)
  assert.ok(handle, 'the ancestor handle from the archived Windows notification must be real')
  const original = fs.statSync
  let calls = 0
  try {
    fs.statSync = function (...args) { calls++; return Reflect.apply(original, fs, args) }
    // Replay only the missing filename, not file contents, time, metadata or fs.watch.
    // The archived event came from .tmp/te while unrelated sibling builds changed.
    handle.watcher.emit('change', 'change', null)
  } finally { fs.statSync = original }
  t.diagnostic(`ANCESTOR_UNNAMED_IO inputs=${files.length} stat_calls=${calls}`)
  assert.ok(calls <= 8, `unnamed ancestor event scanned unrelated input files: stats=${calls} expected<=8 inputs=${files.length}`)
  await changed(events, files[10], () => fs.appendFileSync(files[10], '\nreal source edit after unnamed event'))
})

behavior('unnamed ancestor notification discovers missing dependency directories one level at a time', async t => {
  const f = fixture(t)
  const file = path.join(f.outside, 'missing/deep/value.js')
  const records = recordWatches(f)
  const { watcher, events } = observe(t, f)
  watcher.replace([file])
  watcher.setFallback(false)
  const outside = records.find(record => record.directory === f.outside && !record.closed)
  assert.ok(outside)
  fs.mkdirSync(path.join(f.outside, 'missing'))
  outside.watcher.emit('change', 'change', null)
  const first = records.find(record => record.directory === path.join(f.outside, 'missing') && !record.closed)
  assert.ok(first, 'a newly existing intermediate directory needs a native handle before its next child is created')
  const reported = []
  events.on('change', file => reported.push(file))
  f.write(file)
  first.watcher.emit('change', 'change', null)
  assert.deepEqual(reported, [file], 'creation cannot depend on a filename that the OS omitted')
  await changed(events, file, () => fs.appendFileSync(file, '\nfuture real event'))
})

behavior('unnamed ancestor notification detects a real input directory replacement and rearms it', async t => {
  const f = fixture(t)
  const file = f.write(path.join(f.outside, 'replaceable/value.js'))
  const records = recordWatches(f)
  const { watcher, events } = observe(t, f)
  watcher.replace([file])
  watcher.setFallback(false)
  const parent = records.find(record => record.directory === f.outside && !record.closed)
  const old = records.find(record => record.directory === path.dirname(file) && !record.closed)
  assert.ok(parent && old)
  const before = directoryIdentity(path.dirname(file))
  fs.rmSync(path.dirname(file), { recursive: true })
  f.write(file, 'export default 2\n')
  assert.notEqual(directoryIdentity(path.dirname(file)), before)
  const reported = []
  events.on('change', file => reported.push(file))
  parent.watcher.emit('change', 'change', null)
  assert.ok(old.closed)
  assert.ok(records.some(record => record !== old && record.directory === path.dirname(file) && !record.closed))
  assert.deepEqual(reported, [file])
  await changed(events, file, () => fs.appendFileSync(file, '\nnew native directory handle'))
})

behavior('unnamed source-directory notification still detects a real edit without its named callback', async t => {
  const f = fixture(t)
  const file = f.write(path.join(f.project, 'src/input.js'))
  const records = recordWatches(f)
  const { watcher, events } = observe(t, f)
  watcher.replace([file])
  watcher.setFallback(false)
  const handle = records.find(record => record.directory === path.dirname(file) && !record.closed)
  assert.ok(handle)
  const reported = []
  events.on('change', file => reported.push(file))
  fs.appendFileSync(file, '\nreal change before native named notification')
  handle.watcher.emit('change', 'change', null)
  assert.deepEqual(reported, [file], 'unknown filename in the actual input directory cannot be silently ignored')
  await changed(events, file, () => fs.appendFileSync(file, '\nnext real source event'))
})

behavior('real fs.watch: 300-input file-change event cost stays local', async t => {
  const f = fixture(t)
  const files = Array.from({ length: 300 }, (_, index) => f.write(path.join(f.project, 'src', `input-${index}.js`)))
  const records = recordWatches(f)
  const rawEvents = []
  const { watcher, events } = observe(t, f)
  watcher.replace(files)
  watcher.setFallback(false)
  for (const record of records) record.watcher.prependListener('change', (type, name) => {
    if (rawEvents.length < 64) rawEvents.push({ directory: record.directory, type, name: name == null ? null : String(name) })
  })
  // Finish one real event before measurement so setup is not counted. No synthetic events,
  // timers or fake metadata drive this case; wrapping statSync only counts the real IO calls.
  await changed(events, files[0], () => fs.appendFileSync(files[0], '\nwarmup'))
  const original = fs.statSync
  let statCalls = 0
  fs.statSync = function (...args) { statCalls++; return Reflect.apply(original, fs, args) }
  const durations = [], counts = []
  const started = performance.now()
  try {
    for (let index = 0; index < 30; index++) {
      const file = files[10 + index * 9]
      const before = statCalls, start = performance.now()
      await changed(events, file, () => fs.appendFileSync(file, `\nedit ${index}`))
      durations.push(performance.now() - start)
      counts.push(statCalls - before)
    }
  } finally { fs.statSync = original }
  const elapsed = performance.now() - started
  const sorted = [...durations].sort((a, b) => a - b)
  t.diagnostic(`REAL_WATCH_EVENT_COST inputs=${files.length} edits=${durations.length} elapsed_ms=${elapsed.toFixed(1)} median_ms=${sorted[Math.floor(sorted.length / 2)].toFixed(1)} p95_ms=${sorted[Math.ceil(sorted.length * 0.95) - 1].toFixed(1)} stat_calls=${statCalls} min_stats_per_edit=${Math.min(...counts)} max_stats_per_edit=${Math.max(...counts)}`)
  if (Math.max(...counts) > 8) t.diagnostic(`REAL_WATCH_EVENT_COST raw_events=${JSON.stringify(rawEvents)}`)
  // Bound IO work, not wall time: slow AV/scheduling may delay delivery but cannot justify
  // re-reading all 300 unchanged inputs for each ordinary single-file change notification.
  assert.ok(Math.max(...counts) <= 8, `single-file change exceeded the local IO budget (8 stats/edit): stat calls per edit=${counts.join(',')}; input count=${files.length}`)
})

test('watcher exposes the required API (missing API is not a semantic RED)', () => {
  assert.equal(typeof createSourceWatcher, 'function', missingApi)
})

behavior('initial fallback watches nested author files, sources outside src, and configuration', async t => {
  const f = fixture(t)
  const files = ['src/deep/Page.vue', 'shared/theme.ts', 'native.config.json'].map(name => f.write(path.join(f.project, name)))
  const { events } = observe(t, f)
  for (const file of files) await changed(events, file, () => fs.appendFileSync(file, '\nchanged'))
})

behavior('fallback discovers new directories without polling and keeps watching their children', async t => {
  const f = fixture(t)
  const { events } = observe(t, f)
  const directory = path.join(f.project, 'new/deep')
  const file = path.join(directory, 'value.ts')
  const discovered = nextEvent(events, actual => actual === file || directory.startsWith(`${actual}${path.sep}`) || actual === directory, 'new author directory')
  try {
    f.write(file)
    await discovered.promise
  } finally { discovered.cancel() }
  await changed(events, file, () => fs.appendFileSync(file, '\nsecond edit'))
})

behavior('fallback excludes target, node_modules and .git, including nested excluded directories', async t => {
  const f = fixture(t)
  const files = ['target/build/app.cjs', 'node_modules/pkg/index.js', '.git/index', 'shared/target/generated.js'].map(name => f.write(path.join(f.project, name)))
  const { events } = observe(t, f)
  for (const file of files) await ignored(events, file)
})

behavior('add arms an external dependency synchronously before the first source read', async t => {
  const f = fixture(t)
  const file = f.write(path.join(f.outside, 'deep/value.ts'))
  const { watcher, events } = observe(t, f)
  watcher.add(file)
  assert.equal(fs.readFileSync(file, 'utf8'), 'export default 1\n')
  await changed(events, file, () => fs.writeFileSync(file, 'export default 2\n'))
})

behavior('replace and exact mode follow real inputs outside src/root and treat config as an ordinary input', async t => {
  const f = fixture(t)
  const inside = f.write(path.join(f.project, 'shared/theme.ts'))
  const outside = f.write(path.join(f.outside, 'value.ts'))
  const config = f.write(path.join(f.project, 'native.config.json'), '{}')
  const unused = f.write(path.join(f.project, 'src/unused.vue'))
  const { watcher, events } = observe(t, f)
  watcher.replace([inside, outside, config])
  watcher.setFallback(false)
  for (const file of [inside, outside, config]) await changed(events, file, () => fs.appendFileSync(file, '\nchanged'))
  await ignored(events, unused)
  watcher.replace([inside, outside])
  await ignored(events, config)
})

behavior('replace retires inputs both beside retained inputs and in external directories', async t => {
  const f = fixture(t)
  const old = [f.write(path.join(f.project, 'shared/old.ts')), f.write(path.join(f.outside, 'retired/old.ts'))]
  const current = [f.write(path.join(f.project, 'shared/current.ts')), f.write(path.join(f.outside, 'current/value.ts'))]
  const { watcher, events } = observe(t, f)
  watcher.replace(old)
  watcher.setFallback(false)
  await changed(events, old[1], () => fs.appendFileSync(old[1], '\nobserved'))
  watcher.replace(current)
  for (const file of old) await ignored(events, file)
  for (const file of current) await changed(events, file, () => fs.appendFileSync(file, '\ncurrent'))
})

behavior('exact mode never reacts to project target outputs even if build inputs mention them', async t => {
  const f = fixture(t)
  const source = f.write(path.join(f.project, 'src/entry.js'))
  const output = f.write(path.join(f.project, 'target/build/entry.js'))
  const { watcher, events } = observe(t, f)
  watcher.add(output)
  watcher.replace([source, output])
  watcher.setFallback(false)
  await ignored(events, output)
  await changed(events, source, () => fs.appendFileSync(source, '\nsource'))
})

behavior('atomic rename saves and subsequent edits remain observable inside and outside root', async t => {
  const f = fixture(t)
  const files = [f.write(path.join(f.project, 'src/entry.js')), f.write(path.join(f.outside, 'value.js'))]
  const { watcher, events } = observe(t, f)
  watcher.replace(files)
  watcher.setFallback(false)
  for (const file of files) {
    for (let version = 2; version <= 3; version++) {
      await changed(events, file, () => {
        fs.writeFileSync(`${file}.save`, `export default ${version}\n`)
        fs.renameSync(`${file}.save`, file)
      })
      await changed(events, file, () => fs.appendFileSync(file, '\npost-rename edit'))
    }
  }
})

behavior('deleting and recreating a dependency does not detach its directory watch', async t => {
  const f = fixture(t)
  const files = [f.write(path.join(f.project, 'shared/value.ts')), f.write(path.join(f.outside, 'deep/value.ts'))]
  const { watcher, events } = observe(t, f)
  watcher.replace(files)
  watcher.setFallback(false)
  for (const file of files) {
    await changed(events, file, () => fs.unlinkSync(file))
    await changed(events, file, () => fs.writeFileSync(file, 'export default 2\n'))
    await changed(events, file, () => fs.appendFileSync(file, '\nrecreated'))
  }
})

behavior('dependency directories can be removed and rebuilt without losing future edits', async t => {
  const f = fixture(t)
  const file = f.write(path.join(f.outside, 'replaceable/deep/value.ts'))
  const removed = path.join(f.outside, 'replaceable')
  const { watcher, events } = observe(t, f)
  watcher.replace([file])
  watcher.setFallback(false)
  await changed(events, file, () => fs.rmSync(removed, { recursive: true }))
  await changed(events, file, () => f.write(file, 'export default 2\n'))
  await changed(events, file, () => fs.appendFileSync(file, '\nnew directory handle'))
})

behavior('add watches a missing dependency through its nearest existing ancestor', async t => {
  const f = fixture(t)
  const file = path.join(f.outside, 'not-yet/deep/value.ts')
  const { watcher, events } = observe(t, f)
  watcher.replace([])
  watcher.setFallback(false)
  watcher.add(file)
  assert.throws(() => fs.readFileSync(file), { code: 'ENOENT' })
  await changed(events, file, () => f.write(file))
  await changed(events, file, () => fs.appendFileSync(file, '\ncreated after failed read'))
})

behavior('fallback can be restored after failure and disabled again after a successful replacement', async t => {
  const f = fixture(t)
  const input = f.write(path.join(f.project, 'src/entry.js'))
  const rescue = f.write(path.join(f.project, 'new-input/value.ts'))
  const { watcher, events } = observe(t, f)
  watcher.replace([input])
  watcher.setFallback(false)
  await ignored(events, rescue)
  watcher.setFallback(true)
  await changed(events, rescue, () => fs.appendFileSync(rescue, '\nretry'))
  watcher.replace([input])
  watcher.setFallback(false)
  await ignored(events, rescue)
})

for (const operation of ['add', 'replace']) {
  behavior(`${operation} does not swallow fallback creation queued before the build reads its next input`, async t => {
    const f = fixture(t)
    const created = path.join(f.project, 'src/created.ts')
    fs.mkdirSync(path.dirname(created))
    const next = f.write(path.join(f.outside, 'next.ts'))
    const { watcher, events } = observe(t, f)
    await changed(events, created, () => {
      fs.writeFileSync(created, 'export default 1\n')
      if (operation === 'add') watcher.add(next)
      else watcher.replace([next])
    })
  })
  behavior(`${operation} does not swallow fallback deletion queued before the build reads its next input`, async t => {
    const f = fixture(t)
    const removed = f.write(path.join(f.project, 'src/removed.ts'))
    const next = f.write(path.join(f.outside, 'next.ts'))
    const { watcher, events } = observe(t, f)
    await changed(events, removed, () => {
      fs.unlinkSync(removed)
      if (operation === 'add') watcher.add(next)
      else watcher.replace([next])
    })
  })
}

behavior('successful replace preserves an edit queued after the source read but before input publication', async t => {
  const f = fixture(t)
  const file = f.write(path.join(f.outside, 'value.ts'))
  const { watcher, events } = observe(t, f)
  watcher.add(file)
  fs.readFileSync(file)
  await changed(events, file, () => {
    fs.appendFileSync(file, '\nchanged before publishing build')
    watcher.replace([file])
    watcher.setFallback(false)
  })
})

behavior('invalid watch roots report the actual setup failure and throw instead of returning success', t => {
  const f = fixture(t)
  const file = f.write(path.join(f.project, 'not-a-directory'))
  for (const invalid of [file, path.join(f.project, 'missing-directory')]) {
    const errors = []
    assert.throws(() => createSourceWatcher({ root: invalid, onChange() {}, onError: error => errors.push(error) }), /directory|ENOENT|ENOTDIR/i)
    assert.equal(errors.length, 1, 'onError must expose setup failure exactly once')
    assert.ok(errors[0] instanceof Error)
    assert.ok(errors[0].message.includes(invalid), 'failure must name the unavailable root')
  }
})

async function waitForWatcherExit(child, { startupMs = waitMs, closeMs = waitMs, exitMs = waitMs, diagnostic = () => {} } = {}) {
  let stdout = '', stderr = '', line = '', phase = 'startup', timer
  let failure, settled = false
  return new Promise((resolve, reject) => {
    const details = () => `phase=${phase}; stdout=${stdout}; stderr=${stderr}`
    const fail = error => {
      if (failure || settled) return
      failure = error
      clearTimeout(timer)
      const killed = child.kill()
      diagnostic(`WATCH_CHILD failure=${error.message}; kill_sent=${killed}; pid=${child.pid}`)
    }
    const arm = () => {
      clearTimeout(timer)
      const ms = { startup: startupMs, closing: closeMs, exit: exitMs }[phase]
      const code = { startup: 'WATCH_START_TIMEOUT', closing: 'WATCH_CLOSE_TIMEOUT', exit: 'WATCH_HANDLES_LEAKED' }[phase]
      timer = setTimeout(() => fail(new Error(`${code}: no required progress within ${ms}ms; ${details()}`)), ms)
    }
    child.stdout.on('data', bytes => {
      const text = bytes.toString('utf8')
      stdout += text
      line += text
      let newline
      while ((newline = line.indexOf('\n')) >= 0 && !failure) {
        const message = line.slice(0, newline).replace(/\r$/, '')
        line = line.slice(newline + 1)
        if (message === 'READY' && phase === 'startup') phase = 'closing'
        else if (message === 'CLOSED' && phase === 'closing') phase = 'exit'
        else { fail(new Error(`WATCH_PROTOCOL: unexpected signal ${JSON.stringify(message)}; ${details()}`)); break }
        arm()
      }
    })
    child.stderr.on('data', bytes => { stderr += bytes })
    child.once('error', error => {
      settled = true
      clearTimeout(timer)
      reject(error)
    })
    child.once('close', (code, signal) => {
      settled = true
      clearTimeout(timer)
      if (failure) diagnostic(`WATCH_CHILD closed code=${code} signal=${signal}; ${details()}`)
      if (failure) reject(failure)
      else if (phase !== 'exit' || line || code !== 0 || signal || stderr) {
        reject(new Error(`WATCH_PROTOCOL: child exited code=${code} signal=${signal} without clean ordered completion; ${details()}`))
      } else resolve({ code, signal, stdout, stderr })
    })
    arm()
  })
}

test('watcher bootstrap requires the exact real-child signal before timing its phase', async t => {
  const clock = controlledDeadlineClock(t)
  const child = controlledChild()
  const ready = waitForWatcherBootstrap(child)
  child.emit('message', 'BOOTSTRAPPED')
  await ready
  assert.equal(clock.active(), 0)
  clock.fire()
  assert.equal(clock.callbacks(), 0, 'boot deadline is retired before the timed behavior starts')
})

test('watcher bootstrap cannot convert early exit or wrong signal into phase readiness', async t => {
  controlledDeadlineClock(t)
  for (const fault of ['exit', 'signal', 'error']) {
    const child = controlledChild()
    const ready = waitForWatcherBootstrap(child)
    if (fault === 'exit') child.emit('close', 1, null)
    else if (fault === 'signal') child.emit('message', 'NOT_READY')
    else child.emit('error', new Error('spawn denied'))
    await assert.rejects(ready, /WATCH_BOOTSTRAP|spawn denied/)
  }
})

test('watcher bootstrap timeout is reported as setup failure, never a closing timeout', async t => {
  const clock = controlledDeadlineClock(t)
  const child = controlledChild()
  const ready = waitForWatcherBootstrap(child)
  clock.fire()
  await assert.rejects(ready, /WATCH_BOOTSTRAP_TIMEOUT/)
  assert.equal(clock.active(), 0)
})

function waitForWatcherBootstrap(child) {
  return new Promise((resolve, reject) => {
    const cleanup = () => {
      clearTimeout(timer)
      child.off('message', message)
      child.off('close', closed)
      child.off('error', error)
    }
    const fail = failure => { cleanup(); reject(failure) }
    const message = value => {
      if (value !== 'BOOTSTRAPPED') return fail(new Error(`WATCH_BOOTSTRAP_PROTOCOL: unexpected ${JSON.stringify(value)}`))
      cleanup()
      resolve()
    }
    const closed = (code, signal) => fail(new Error(`WATCH_BOOTSTRAP_EXIT: code=${code} signal=${signal}`))
    const error = failure => fail(failure)
    const timer = setTimeout(() => fail(new Error('WATCH_BOOTSTRAP_TIMEOUT: child never reached the timed fixture')), 30000)
    child.once('message', message)
    child.once('close', closed)
    child.once('error', error)
  })
}

for (const [name, script, expected] of [
  ['startup', 'setInterval(() => {}, 1000)', /WATCH_START_TIMEOUT/],
  ['closing', 'console.log("READY"); setInterval(() => {}, 1000)', /WATCH_CLOSE_TIMEOUT/],
  ['exit', 'console.log("READY"); console.log("CLOSED"); setInterval(() => {}, 1000)', /WATCH_HANDLES_LEAKED/],
]) {
  test(`watcher child timeout identifies ${name} phase from actual progress`, { timeout: 45000 }, async t => {
    const bootstrap = `process.once('message', value => { if (value !== 'RUN') process.exit(2); else { ${script} } }); process.send('BOOTSTRAPPED');`
    const child = spawn(process.execPath, ['-e', bootstrap], { windowsHide: true, stdio: ['ignore', 'pipe', 'pipe', 'ipc'] })
    t.after(() => { if (child.exitCode === null) child.kill() })
    await waitForWatcherBootstrap(child)
    const result = waitForWatcherExit(child, { startupMs: name === 'startup' ? 1000 : 5000, closeMs: 100, exitMs: 100, diagnostic: line => t.diagnostic(line) })
    child.send('RUN')
    await assert.rejects(result, expected)
  })
}

function controlledChild() {
  const child = new EventEmitter()
  child.stdout = new EventEmitter()
  child.stderr = new EventEmitter()
  child.kills = 0
  child.kill = () => {
    child.kills++
    child.emit('close', null, 'SIGTERM')
    return true
  }
  return child
}

test('watcher child exit requires complete ordered READY and CLOSED signals', async () => {
  for (const text of ['CLOSED\n', 'READY', 'READY\n', 'READY\nREADY\n', 'READY\nCLOSED\nEXTRA\n']) {
    const child = controlledChild()
    const result = waitForWatcherExit(child)
    child.stdout.emit('data', Buffer.from(text))
    if (!child.kills) child.emit('close', 0, null)
    await assert.rejects(result, /WATCH_PROTOCOL/)
  }
})

function controlledDeadlineClock(t) {
  const timers = new Map()
  let nextId = 0, callbacks = 0
  t.mock.method(global, 'setTimeout', (callback, delay) => {
    const id = ++nextId
    timers.set(id, { callback, delay })
    return id
  })
  t.mock.method(global, 'clearTimeout', id => timers.delete(id))
  return {
    active: () => timers.size,
    callbacks: () => callbacks,
    fire() {
      for (const [id, timer] of [...timers]) {
        if (!timers.delete(id)) continue
        callbacks++
        timer.callback()
      }
    },
  }
}

test('partial watcher signal without close remains a startup timeout, not a protocol verdict', async t => {
  const clock = controlledDeadlineClock(t)
  const child = controlledChild()
  const result = waitForWatcherExit(child)
  child.stdout.emit('data', Buffer.from('READY'))
  assert.equal(clock.active(), 1)
  clock.fire()
  await assert.rejects(result, /WATCH_START_TIMEOUT/)
  assert.equal(child.kills, 1)
  assert.equal(clock.active(), 0)
  clock.fire()
  assert.equal(clock.callbacks(), 1, 'the failed startup deadline must only fire once')
})

test('ordered watcher close cancels deadlines and rejects nonzero, signal or stderr independently', async t => {
  const clock = controlledDeadlineClock(t)
  for (const [code, signal, stderr] of [[1, null, ''], [0, 'SIGTERM', ''], [0, null, 'warning'], [0, null, '']]) {
    const child = controlledChild()
    const result = waitForWatcherExit(child)
    child.stdout.emit('data', Buffer.from('READY\nCLOSED\n'))
    assert.equal(clock.active(), 1, 'only the current exit deadline remains armed')
    if (stderr) child.stderr.emit('data', Buffer.from(stderr))
    child.emit('close', code, signal)
    if (code || signal || stderr) await assert.rejects(result, /WATCH_PROTOCOL/)
    else assert.equal((await result).code, 0)
    assert.equal(clock.active(), 0, 'close must cancel the actual deadline handle')
    clock.fire()
    assert.equal(clock.callbacks(), 0, 'no late timer callback may survive close')
    assert.equal(child.kills, 0)
  }
})

test('watcher child accepts split complete signals and clean natural exit', { timeout: 15000 }, async t => {
  const child = spawn(process.execPath, ['-e', 'process.stdout.write("REA"); setImmediate(() => { process.stdout.write("DY\\nCLO"); setImmediate(() => process.stdout.write("SED\\n")) })'], {
    windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'],
  })
  t.after(() => { if (child.exitCode === null) child.kill() })
  const result = await waitForWatcherExit(child)
  assert.deepEqual(result, { code: 0, signal: null, stdout: 'READY\nCLOSED\n', stderr: '' })
})

behavior('close is idempotent, suppresses callbacks and releases all persistent native handles', async t => {
  const f = fixture(t)
  const inside = f.write(path.join(f.project, 'src/deep/entry.js'))
  const external = f.write(path.join(f.outside, 'deep/value.ts'))
  const script = `
    console.log('READY')
    const fs = require('node:fs')
    const { createSourceWatcher } = require(process.argv[1])
    const watcher = createSourceWatcher({
      root: process.argv[2],
      onChange() { console.error('callback after close'); process.exitCode = 2 },
      onError(error) { console.error(error.stack); process.exitCode = 3 },
    })
    watcher.add(process.argv[4])
    watcher.replace([process.argv[3], process.argv[4]])
    watcher.setFallback(false)
    watcher.setFallback(true)
    watcher.close()
    watcher.close()
    fs.appendFileSync(process.argv[3], '\\nclosed')
    fs.appendFileSync(process.argv[4], '\\nclosed')
    console.log('CLOSED')
  `
  const child = spawn(process.execPath, ['-e', script, implementation, f.project, inside, external], { windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] })
  f.release(() => { if (child.exitCode === null) child.kill() })
  const result = await waitForWatcherExit(child)
  assert.deepEqual({ code: result.code, signal: result.signal }, { code: 0, signal: null }, result.stderr)
  assert.match(result.stdout, /CLOSED/)
  assert.equal(result.stderr, '')
})
