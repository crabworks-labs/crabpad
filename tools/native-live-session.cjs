// Parent-only observation runner. All keyboard/pointer/IME/file-drag actions use official Computer Use.
const fs = require('node:fs')
const path = require('node:path')
const { spawn } = require('node:child_process')
const { performance } = require('node:perf_hooks')
const { StringDecoder } = require('node:string_decoder')
const { identity, plain } = require('./lib/incremental-evidence.cjs')
const { sample, processTree, waitForIdle } = require('./measure-scaffold.cjs')
const { intervalCounters, idleSummary, runtimeCounters, transitionTimingSummary, nativeInputWindowCount } = require('./lib/scaffold-metrics.cjs')
const root = path.resolve(__dirname, '..')
const pause = ms => new Promise(resolve => setTimeout(resolve, ms))
async function collectMotionSamples(observe, buildId) {
  if (typeof observe !== 'function' || typeof buildId !== 'string' || !/^[A-Za-z0-9+._-]{1,200}$/.test(buildId)) {
    throw new Error('Invalid native motion sampling generation')
  }
  const start = performance.now(), intervalMs = 20, durationMs = 8000
  let first
  for (let index = 0; index <= durationMs / intervalMs; index++) {
    const id = 'motion-' + index
    const row = await observe(id)
    if (!row || row.id !== id || row.buildId !== buildId) throw new Error('Native motion snapshot generation or identity mismatch')
    if (!Object.hasOwn(row, 'cssDeadlineMs') || !(row.cssDeadlineMs === null
        || Number.isFinite(row.cssDeadlineMs) && row.cssDeadlineMs >= 0)) {
      throw new Error('Missing or invalid native motion CSS deadline provenance')
    }
    if (!first) first = row
    const elapsed = performance.now() - start
    if (elapsed >= durationMs) return { intervalMs, durationMs: elapsed, sampleCount: index + 1,
      firstId: first.id, lastId: row.id, startMs: first.elapsedMs, endMs: row.elapsedMs }
    if (index === durationMs / intervalMs) throw new Error('Native motion sampling clock did not reach the observation boundary')
    await pause(Math.max(0, start + (index + 1) * intervalMs - performance.now()))
  }
}
function command(value) {
  if (!value || Array.isArray(value) || typeof value !== 'object' || Object.keys(value).length !== 2
    || !['measure', 'idle', 'close'].includes(value.op) || !/^[A-Za-z0-9._-]{1,32}$/.test(value.id || '')) {
    throw new Error('Invalid live observation command')
  }
  return { op: value.op, id: value.id }
}
function writeNew(file, value) { fs.writeFileSync(file, JSON.stringify(value, null, 2) + '\n', { flag: 'wx' }) }
async function run(project, output, options = {}) {
  if (!options || typeof options !== 'object' || Array.isArray(options)
      || Object.keys(options).some(key => key !== 'mode')) throw new Error('Invalid live observation options')
  const mode = options.mode === undefined ? 'interactive' : options.mode
  if (!['interactive', 'motion'].includes(mode)) throw new Error('Invalid live observation mode')
  const motion = mode === 'motion'
  project = path.resolve(project); output = path.resolve(output)
  const relative = path.relative(path.join(root, 'target'), output)
  if (!relative || relative.startsWith('..') || path.isAbsolute(relative)) throw new Error('Live observation output must be a new target child')
  if (fs.existsSync(output)) throw new Error('Refusing to overwrite live observations')
  const prepared = JSON.parse(fs.readFileSync(path.join(project, 'live-preparation.json'), 'utf8'))
  if (prepared.status !== 'PREPARED_NOT_LIVE_ACCEPTED' || prepared.project !== project) throw new Error('Invalid live fixture preparation')
  if (motion && !['motion', 'motion-slow'].includes(prepared.fixture)) throw new Error('Motion observation requires motion preparation')
  for (const input of [prepared.runtime, prepared.author]) {
    if (JSON.stringify(identity(input.path)) !== JSON.stringify({ size: input.size, sha256: input.sha256 })) throw new Error(`Changed prepared input: ${input.path}`)
  }
  const manifest = JSON.parse(fs.readFileSync(path.join(prepared.directory, 'assets.manifest.json'), 'utf8'))
  if (manifest.buildId !== prepared.buildId || !manifest.assets.some(asset => asset.path === 'dev.json')) throw new Error('Live observation requires a sealed development generation')
  fs.mkdirSync(output, { recursive: true })
  const queue = path.join(output, 'commands'), results = path.join(output, 'results')
  fs.mkdirSync(queue); fs.mkdirSync(results)
  const rawLog = path.join(output, 'native.log'), protocolLog = path.join(output, 'protocol.log')
  fs.writeFileSync(rawLog, '', { flag: 'wx' }); fs.writeFileSync(protocolLog, '', { flag: 'wx' })
  const child = spawn(prepared.runtime.path, ['--root', prepared.directory, '--dev-pipe'], {
    cwd: path.join(root, 'target'), stdio: ['pipe', 'pipe', 'pipe'], windowsHide: false,
    env: { ...process.env, CRABPAD_MEASURE: '1', CRABPAD_DIAG_POINTER: '1', CRABPAD_DIAG_IME: '1' },
  })
  let stdout = '', log = '', partial = '', stderrPartial = '', ready, failed = false, busy = false, stopped = false
  const waiting = new Map(), used = new Set(), handled = new Set(), protocolErrors = []
  const first = new Promise(resolve => { ready = resolve })
  // stdout counters/records and unbuffered stderr diagnostics share one evidence log. Only whole
  // lines are appended, so a diagnostic written in several pieces cannot splice a record.
  const mergeLines = lines => {
    if (!lines.length) return
    log += lines.join('\n') + '\n'; fs.appendFileSync(rawLog, lines.join('\n') + '\n')
  }
  const outText = new StringDecoder('utf8'), errText = new StringDecoder('utf8')
  const closed = new Promise((resolve, reject) => {
    child.once('error', reject)
    child.once('close', (code, signal) => {
      partial += outText.end(); stderrPartial += errText.end()
      mergeLines([partial, stderrPartial].filter(Boolean))
      partial = ''; stderrPartial = ''
      resolve({ code, signal })
    })
  })
  child.stdout.on('data', bytes => {
    const text = outText.write(bytes)
    if (!text) return
    stdout += text
    fs.appendFileSync(protocolLog, text)
    partial += text
    const lines = partial.split(/\r?\n/); partial = lines.pop()
    mergeLines(lines)
    for (const line of lines) {
      if (line.startsWith('native-measure: first-present ')) ready()
      if (!line.startsWith('native-measure: snapshot ')) continue
      try {
        const value = JSON.parse(line.slice('native-measure: snapshot '.length))
        waiting.get(value.id)?.resolve(value)
      } catch (error) { failed = true; protocolErrors.push(error.message); console.error(`live observation malformed snapshot: ${error.message}`) }
    }
  })
  child.stderr.on('data', bytes => {
    const text = errText.write(bytes)
    if (!text) return
    stderrPartial += text
    const lines = stderrPartial.split(/\r?\n/); stderrPartial = lines.pop()
    mergeLines(lines)
  })
  child.stdin.on('error', error => { failed = true; protocolErrors.push(error.message); console.error(`live observation pipe: ${error.message}`) })
  const observe = id => {
    if (!/^[A-Za-z0-9._-]{1,64}$/.test(id) || used.has(id)) return Promise.reject(new Error(`Invalid or repeated snapshot identity: ${id}`))
    used.add(id)
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { waiting.delete(id); reject(new Error(`Missing actual native snapshot: ${id}`)) }, 30000)
      waiting.set(id, { resolve: value => { clearTimeout(timer); waiting.delete(id); resolve(value) } })
      child.stdin.write(JSON.stringify({ op: 'measure', id }) + '\n')
    })
  }
  const execute = async (value, name) => {
    const request = command(value)
    let result
    if (request.op === 'close') {
      stopped = true; child.stdin.end(JSON.stringify({ op: 'close' }) + '\n')
      result = { status: 'NORMAL_CLOSE_REQUESTED', request }
    } else if (request.op === 'measure') {
      const runtime = await observe(request.id)
      result = { status: 'OBSERVATION_NOT_ACCEPTANCE', request, runtime, process: await sample(child.pid) }
    } else {
      let sequence = 0
      const settling = await waitForIdle(() => observe(`${request.id}-settle-${++sequence}`))
      const startSnapshot = await observe(`${request.id}-start`)
      console.log(`LIVE_IDLE_BEGIN id=${request.id} pid=${child.pid}; do not send desktop input during the interval`)
      const samples = [await sample(child.pid)]
      for (let index = 0; index < 6; index++) { await pause(5000); samples.push(await sample(child.pid)) }
      const endSnapshot = await observe(`${request.id}-end`)
      const interval = intervalCounters(stdout, `${request.id}-start`, `${request.id}-end`, prepared.buildId)
      const inputs = nativeInputWindowCount(stdout, prepared.buildId, startSnapshot, endSnapshot)
      result = { request, ...idleSummary(samples, inputs, interval), settling, interval, samples, processes: await processTree(child.pid) }
      if (!result.processes.ok) result.status = 'CHROMIUM_PROCESS_LEAK'
      if (result.status !== 'IDLE_CPU_BUDGET_PASS') failed = true
      console.log(`LIVE_IDLE_END id=${request.id} status=${result.status} frames=${interval.frames} deadlineWakeups=${interval.deadlineWakeups}`)
    }
    writeNew(path.join(results, name), result)
    console.log(`LIVE_RESULT ${name} status=${result.status}`)
  }
  const drain = async () => {
    if (busy || stopped) return
    busy = true
    try {
      const names = fs.readdirSync(queue).sort()
      if (names.length > 128) throw new Error('Live observation command count exceeded')
      for (const name of names) {
        if (handled.has(name) || !/^[A-Za-z0-9._-]+\.json$/.test(name)) continue
        const file = path.join(queue, name), stat = plain(file)
        if (!stat.isFile() || stat.size > 1024) throw new Error(`Invalid command file: ${file}`)
        const bytes = fs.readFileSync(file)
        handled.add(name)
        try { await execute(JSON.parse(bytes), name) }
        catch (error) {
          failed = true
          writeNew(path.join(results, name), { status: 'FAIL', error: error.stack || String(error), commandSha256: identity(file).sha256 })
          console.error(`LIVE_RESULT ${name} status=FAIL ${error.message}`)
        }
        if (stopped) break
      }
    } catch (error) { failed = true; stopped = true; console.error(error); child.stdin.end(JSON.stringify({ op: 'close' }) + '\n') }
    finally { busy = false }
  }
  const watcher = motion ? null : fs.watch(queue, () => { drain().catch(error => { failed = true; console.error(error) }) })
  try {
    let timer
    await Promise.race([first, closed.then(value => { throw new Error(`Native exited before presentation: ${JSON.stringify(value)}`) }),
      new Promise((_, reject) => { timer = setTimeout(() => reject(new Error('Native live presentation timeout')), 60000) })]).finally(() => clearTimeout(timer))
    writeNew(path.join(output, 'session.json'), { ...prepared, schemaVersion: 1, status: 'LIVE_OBSERVATION_IN_PROGRESS', pid: child.pid,
      caveats: ['This runner sends no UI action. Native input is performed only through official Computer Use.',
        'Desktop rasters are separate evidence. First presentation is queue presentation, not desktop pixel parity.',
        'Every idle interruption remains nonpassing; requested snapshots do not pump author jobs.'] })
    console.log(`LIVE_SESSION_READY pid=${child.pid} output=${output}`)
    let collection = null, collectionError = null
    if (motion) {
      try { collection = await collectMotionSamples(observe, prepared.buildId) }
      catch (error) { failed = true; collectionError = error }
      stopped = true; child.stdin.end(JSON.stringify({ op: 'close' }) + '\n')
    } else await drain()
    let closeTimer
    const exit = await (motion ? Promise.race([closed,
      new Promise((_, reject) => { closeTimer = setTimeout(() => reject(new Error('Native motion normal close timeout')), 10000) }),
    ]).catch(error => {
      failed = true; process.exitCode = 1
      const cleanup = { terminationRequested: false }
      try { cleanup.terminationRequested = child.kill() }
      catch (cleanupError) { cleanup.error = cleanupError.message }
      writeNew(path.join(output, 'motion.json'), { status: 'TRANSITION_WINDOW_TIMING_FAIL', budgetPass: false,
        buildId: prepared.buildId, fixture: prepared.fixture, collection, error: error.stack || String(error), cleanup,
        failures: [{ criterion: 'close', observed: error.message, expected: 'runtime stdio close within 10000ms' }] })
      throw error
    }).finally(() => clearTimeout(closeTimer)) : closed)
    watcher?.close(); stopped = true
    if (motion) {
      let timing
      try {
        if (collectionError) throw collectionError
        timing = transitionTimingSummary(log, prepared.buildId)
      } catch (error) {
        timing = { status: 'TRANSITION_WINDOW_TIMING_FAIL', budgetPass: false, buildId: prepared.buildId,
          error: error.stack || String(error), failures: [{ criterion: 'evidence', observed: error.message, expected: 'complete native CSS timing evidence' }] }
      }
      if (protocolErrors.length) {
        timing.status = 'TRANSITION_WINDOW_TIMING_FAIL'; timing.budgetPass = false
        timing.failures.push({ criterion: 'protocol', observed: protocolErrors, expected: 'no snapshot or pipe errors' })
      }
      if (exit.code !== 0) {
        timing.status = 'TRANSITION_WINDOW_TIMING_FAIL'; timing.budgetPass = false
        timing.failures.push({ criterion: 'exit', observed: exit, expected: 'normal runtime exit code 0' })
      }
      writeNew(path.join(output, 'motion.json'), { ...timing, fixture: prepared.fixture, collection, exit,
        boundaries: ['Native timing counters are not desktop pixel, foreground/occlusion or global acceptance evidence.',
          'Parent-requested snapshots perturb the event loop; this is not idle CPU or process-tree evidence.',
          'The slow fixture is a negative control against the unchanged 300ms normal-timing budget.'] })
      if (!timing.budgetPass) failed = true
    }
    const counters = runtimeCounters(stdout)
    writeNew(path.join(output, 'terminal.json'), { status: failed || exit.code !== 0 ? 'CLOSED_WITH_RECORDED_FAILURES' : 'CLOSED_OBSERVATIONS_NOT_GLOBAL_ACCEPTANCE', exit, counters })
    if (failed || exit.code !== 0) process.exitCode = 1
    return { exit, counters, output }
  } finally {
    watcher?.close()
    if (child.exitCode === null && child.stdin.writable) child.stdin.end(JSON.stringify({ op: 'close' }) + '\n')
  }
}
module.exports = { command, collectMotionSamples, run }
if (require.main === module) {
  if (![4, 5].includes(process.argv.length) || process.argv[4] !== undefined && process.argv[4] !== '--motion') {
    console.error('Usage: node tools/native-live-session.cjs <project> <new-output> [--motion]'); process.exitCode = 1
  } else run(process.argv[2], process.argv[3], { mode: process.argv[4] ? 'motion' : 'interactive' }).catch(error => {
    console.error(`live observation: FAIL ${error.stack || error}`); process.exitCode = 1
  })
}
