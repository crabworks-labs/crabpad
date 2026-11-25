// Numeric observations are evidence only when all required provenance is present.
function processMetrics(source) {
  const value = typeof source === 'string' ? JSON.parse(source.replace(/^\uFEFF/, '')) : source
  for (const name of ['pid', 'cpuSeconds', 'workingSet', 'privateBytes', 'timestamp', 'inputTick', 'foregroundPid']) {
    if (!Number.isFinite(value?.[name]) || value[name] < 0) throw new Error(`Invalid process metric: ${name}`)
  }
  if (!Number.isSafeInteger(value.pid) || !value.pid || !Number.isInteger(value.inputTick)
      || value.inputTick > 0xffffffff || !Number.isSafeInteger(value.foregroundPid)) throw new Error('Invalid process/input identity metric')
  for (const name of ['responding', 'windowVisible', 'minimized']) {
    if (typeof value[name] !== 'boolean') throw new Error(`Missing process/window metric: ${name}`)
  }
  return value
}
const NATIVE_INPUT_KINDS = new Set(['CursorMoved', 'CursorEntered', 'CursorLeft', 'Focused(true)', 'Focused(false)', 'MouseInput',
  'KeyboardInput', 'MouseWheel', 'Touch', 'ModifiersChanged', 'PinchGesture', 'PanGesture', 'RotationGesture',
  'DoubleTapGesture', 'TouchpadPressure', 'HoveredFile', 'HoveredFileCancelled', 'DroppedFile', 'ImeCommit', 'ImePreedit'])
function nativeInputCount(log) {
  if (typeof log !== 'string') throw new Error('Invalid native input diagnostic source')
  const prefix = '[pointer-diag] incoming native_event='
  return log.split('\n').filter(line => {
    if (!line.startsWith(prefix)) return false
    const event = line.slice(prefix.length)
    const focus = /^Focused\((true|false)\)/.exec(event)
    const kind = event.startsWith('Ime(Commit') ? 'ImeCommit'
      : event.startsWith('Ime(Preedit') ? 'ImePreedit'
        : focus ? focus[0] : event.split(/[ ({]/, 1)[0]
    return NATIVE_INPUT_KINDS.has(kind)
  }).length
}
function validateInputSnapshotWatermarks(row, startEvents, endEvents, startMs, endMs) {
  for (const [name, events, elapsedMs] of [['start', startEvents, startMs], ['end', endEvents, endMs]]) {
    const sequenceBeforeOrAt = row.sequence <= events
    if (sequenceBeforeOrAt ? row.elapsedMs > elapsedMs : row.elapsedMs < elapsedMs) {
      throw new Error(`Native input record sequence/clock disagrees with ${name} snapshot watermark`)
    }
  }
}
function nativeInputWindowCount(log, buildId, start, end) {
  if (typeof log !== 'string' || typeof buildId !== 'string' || !/^[A-Za-z0-9+._-]{1,200}$/.test(buildId)) {
    throw new Error('Invalid native input window generation')
  }
  const startMs = start?.elapsedMs, endMs = end?.elapsedMs
  const startEvents = start?.inputEvents, endEvents = end?.inputEvents
  if (!Number.isFinite(startMs) || !Number.isFinite(endMs) || startMs < 0 || endMs <= startMs
      || start?.buildId !== buildId || end?.buildId !== buildId
      || !Number.isSafeInteger(startEvents) || startEvents < 0
      || !Number.isSafeInteger(endEvents) || endEvents < startEvents) {
    throw new Error('Invalid native input window snapshots or input watermarks')
  }
  const lines = log.split(/\r?\n/)
  if (!log.endsWith('\n')) lines.pop()
  const parseRows = prefix => lines.filter(line => line.startsWith(prefix)).map(line => {
    try { return JSON.parse(line.slice(prefix.length)) }
    catch { throw new Error('Malformed native input window record: ' + prefix.trim()) }
  })
  const coverageRows = parseRows('native-measure: input-coverage ')
  if (coverageRows.length !== 1) throw new Error('Missing or duplicate native input coverage')
  const coverage = coverageRows[0]
  if (!coverage || coverage.schemaVersion !== 1 || coverage.buildId !== buildId || coverage.diagnostics !== true
      || !Number.isFinite(coverage.elapsedMs) || coverage.elapsedMs < 0 || coverage.elapsedMs > startMs) {
    throw new Error('Invalid native input window coverage provenance')
  }
  const inputs = parseRows('native-measure: input ')
  let previousMs = coverage.elapsedMs
  for (let index = 0; index < inputs.length; index++) {
    const row = inputs[index]
    if (!row || row.schemaVersion !== 1 || row.buildId !== buildId || row.sequence !== index + 1
        || !NATIVE_INPUT_KINDS.has(row.kind) || !Number.isFinite(row.elapsedMs) || row.elapsedMs < previousMs) {
      throw new Error('Invalid or incomplete native input window sequence')
    }
    validateInputSnapshotWatermarks(row, startEvents, endEvents, startMs, endMs)
    previousMs = row.elapsedMs
  }
  if (inputs.length < endEvents) {
    throw new Error(`Missing native input records through end snapshot watermark: ${inputs.length}/${endEvents}`)
  }
  return inputs.filter(row => row.elapsedMs >= startMs && row.elapsedMs <= endMs).length
}
function inputWindowSummary(log, buildId, start, end) {
  if (typeof log !== 'string' || typeof buildId !== 'string' || !/^[A-Za-z0-9+._-]{1,200}$/.test(buildId)) {
    throw new Error('Invalid native input evidence generation')
  }
  const startMs = start?.elapsedMs, endMs = end?.elapsedMs
  if (!Number.isFinite(startMs) || !Number.isFinite(endMs) || startMs < 0 || endMs <= startMs) {
    throw new Error('Invalid native input snapshot interval clock')
  }
  const startEvents = start?.inputEvents, endEvents = end?.inputEvents
  if (!Number.isSafeInteger(startEvents) || startEvents < 0 || !Number.isSafeInteger(endEvents)
      || endEvents < startEvents) throw new Error('Invalid native snapshot input watermarks')
  const lines = log.split(/\r?\n/)
  const records = prefix => lines.filter(line => line.startsWith(prefix)).map(line => {
    try { return JSON.parse(line.slice(prefix.length)) }
    catch { throw new Error('Malformed native input record: ' + prefix.trim()) }
  })
  const coverageRows = records('native-measure: input-coverage ')
  const completeRows = records('native-measure: input-complete ')
  if (coverageRows.length !== 1) throw new Error('Missing or duplicate native input coverage')
  if (completeRows.length !== 1) throw new Error('Missing or duplicate native input terminal')
  const validate = row => {
    if (!row || typeof row !== 'object' || Array.isArray(row) || row.schemaVersion !== 1
        || row.buildId !== buildId || !Number.isFinite(row.elapsedMs) || row.elapsedMs < 0) {
      throw new Error('Invalid native input clock or generation provenance')
    }
  }
  const coverage = coverageRows[0], complete = completeRows[0]
  validate(coverage); validate(complete)
  if (coverage.diagnostics !== true) throw new Error('Native input coverage requires actual pointer diagnostics')
  if (coverage.elapsedMs > startMs || complete.elapsedMs < endMs) throw new Error('Native input terminal does not bound the snapshot interval')
  if (!Number.isSafeInteger(complete.inputEvents) || complete.inputEvents < 0
      || endEvents > complete.inputEvents) throw new Error('Invalid native input terminal count or snapshot watermark')
  const kinds = NATIVE_INPUT_KINDS
  const inputs = records('native-measure: input ')
  let previousMs = coverage.elapsedMs, before = 0, within = 0, after = 0
  // Focus changes count directly; winit may also report a ModifiersChanged companion on focus loss.
  const byKind = { before: {}, within: {}, after: {} }
  for (let index = 0; index < inputs.length; index++) {
    const row = inputs[index]; validate(row)
    if (row.sequence !== index + 1) throw new Error('Missing or regressing native input sequence')
    if (!kinds.has(row.kind)) throw new Error('Invalid native input kind')
    if (row.elapsedMs < previousMs || row.elapsedMs > complete.elapsedMs) throw new Error('Regressing native input clock')
    validateInputSnapshotWatermarks(row, startEvents, endEvents, startMs, endMs)
    previousMs = row.elapsedMs
    const band = row.elapsedMs < startMs ? 'before' : row.elapsedMs > endMs ? 'after' : 'within'
    if (band === 'before') before++
    else if (band === 'after') after++
    else within++
    byKind[band][row.kind] = (byKind[band][row.kind] || 0) + 1
  }
  if (inputs.length !== complete.inputEvents || nativeInputCount(log) !== inputs.length) {
    throw new Error('Missing native input records or mismatched diagnostic count')
  }
  if (inputs.length < endEvents) throw new Error('Missing native input records through end snapshot watermark')
  return { buildId, interval: { startMs, endMs }, before, within, after, total: inputs.length,
    startInputEvents: startEvents, endInputEvents: endEvents, byKind,
    coverageMs: coverage.elapsedMs, completeMs: complete.elapsedMs }
}
function runtimeCounters(log) {
  const firstLines = log.split(/\r?\n/).filter(line => line.startsWith('native-measure: first-present '))
  const completeLines = log.split(/\r?\n/).filter(line => line.startsWith('native-measure: complete '))
  if (firstLines.length !== 1 || completeLines.length !== 1) throw new Error('Missing or duplicate real native counter terminal')
  const first = /^native-measure: first-present ms=([\d.]+)(?: build=[A-Za-z0-9+._-]+)?$/.exec(firstLines[0])
  const complete = /^native-measure: complete frames=(\d+) wakeups=(\d+) deadlineWakeups=(\d+) elapsedMs=([\d.]+)$/.exec(completeLines[0])
  if (!first || !complete) throw new Error('Missing real native first-present/complete counters')
  const value = { firstPresentMs: Number(first[1]), frames: Number(complete[1]), wakeups: Number(complete[2]),
    deadlineWakeups: Number(complete[3]), elapsedMs: Number(complete[4]) }
  if (Object.values(value).some(n => !Number.isFinite(n) || n < 0) || !value.frames || value.deadlineWakeups > value.wakeups
      || value.elapsedMs < value.firstPresentMs) {
    throw new Error('Invalid native frame/wakeup counter observation')
  }
  return value
}
function idleSummary(samples, nativeInputEvents, interval) {
  if (!Array.isArray(samples) || samples.length < 2 || !Number.isSafeInteger(nativeInputEvents) || nativeInputEvents < 0) {
    throw new Error('Missing bounded idle samples/input observation')
  }
  for (const sample of samples) {
    if (!Number.isFinite(sample.timestamp) || !Number.isFinite(sample.cpuSeconds)
        || !Number.isInteger(sample.inputTick) || sample.inputTick < 0 || sample.inputTick > 0xffffffff) {
      throw new Error('Missing real timestamp/CPU/global input observation')
    }
  }
  for (let index = 1; index < samples.length; index++) {
    if (samples[index].timestamp <= samples[index - 1].timestamp) throw new Error('Regressing sample timestamp')
    if (samples[index].cpuSeconds < samples[index - 1].cpuSeconds) throw new Error('Regressing process CPU counter')
  }
  const elapsedSeconds = (samples.at(-1).timestamp - samples[0].timestamp) / 1000
  if (elapsedSeconds < 30) throw new Error('Idle observation requires at least 30 seconds')
  const idleSingleCorePercent = (samples.at(-1).cpuSeconds - samples[0].cpuSeconds) / elapsedSeconds * 100
  const globalInputChanges = samples.slice(1).filter((sample, index) => sample.inputTick !== samples[index].inputTick).length
  let idleQuiescent = null
  if (interval !== undefined) {
    if (!Number.isFinite(interval?.elapsedMs) || interval.elapsedMs < elapsedSeconds * 1000
        || !['frames', 'wakeups', 'deadlineWakeups'].every(name => Number.isSafeInteger(interval[name]) && interval[name] >= 0)
        || interval.deadlineWakeups > interval.wakeups || !interval.start || !interval.end
        || ![interval.start, interval.end].every(value => value.nextDeadlineMs === null
          || Number.isFinite(value.nextDeadlineMs) && value.nextDeadlineMs >= 0)) {
      throw new Error('Missing or incomplete native idle interval counters')
    }
    idleQuiescent = interval.frames === 0 && interval.deadlineWakeups === 0
      && interval.start.nextDeadlineMs === null && interval.end.nextDeadlineMs === null
  }
  const status = globalInputChanges ? 'IDLE_INTERRUPTED_BY_GLOBAL_INPUT'
    : nativeInputEvents ? 'IDLE_INTERRUPTED_BY_NATIVE_INPUT'
    : samples.some(sample => sample.windowVisible !== true || sample.minimized !== false) ? 'IDLE_WINDOW_NOT_VISIBLE'
    : idleQuiescent === false ? 'IDLE_NOT_QUIESCENT'
    : idleSingleCorePercent <= 0.5 ? 'IDLE_CPU_BUDGET_PASS' : 'IDLE_CPU_BUDGET_FAIL'
  return { status, elapsedSeconds, idleSingleCorePercent, globalInputChanges, nativeInputEvents,
    ...(interval === undefined ? {} : { idleQuiescent }),
    budgetPercent: 0.5, budgetPass: status === 'IDLE_CPU_BUDGET_PASS' }
}
function treeVerdict(processes, pid) {
  if (!Array.isArray(processes) || !processes.some(row => row.pid === pid)) throw new Error('Missing root process in observed process tree')
  const known = new Map(processes.map(row => [row.pid, row]))
  const descendants = []
  for (const row of processes) {
    let parent = row.pid
    const seen = new Set()
    while (known.has(parent) && !seen.has(parent)) {
      if (parent === pid) { descendants.push(row); break }
      seen.add(parent)
      parent = known.get(parent).parentPid
    }
  }
  const unexpected = descendants.filter(row => /chrome|chromium|msedge|webview|cef|electron/i.test(row.name || ''))
  return { ok: !unexpected.length, descendants, unexpected }
}
function intervalCounters(log, firstId, lastId, buildId) {
  const snapshots = []
  for (const line of log.split(/\r?\n/).filter(line => line.startsWith('native-measure: snapshot '))) {
    let value
    try { value = JSON.parse(line.slice('native-measure: snapshot '.length)) }
    catch { throw new Error('Malformed native counter snapshot') }
    if (!value || typeof value !== 'object' || !/^[A-Za-z0-9._-]{1,64}$/.test(value.id || '')
        || typeof value.buildId !== 'string' || !value.buildId || value.buildId.length > 200
        || !Number.isFinite(value.elapsedMs) || value.elapsedMs < 0
        || !['frames', 'wakeups', 'deadlineWakeups'].every(name => Number.isSafeInteger(value[name]) && value[name] >= 0)
        || !Number.isSafeInteger(value.inputEvents) || value.inputEvents < 0
        || value.deadlineWakeups > value.wakeups
        || !(value.nextDeadlineMs === null || Number.isFinite(value.nextDeadlineMs) && value.nextDeadlineMs >= 0)) {
      throw new Error('Invalid native counter snapshot')
    }
    const viewport = value.viewport
    if (!viewport || !['width', 'height'].every(name => Number.isSafeInteger(viewport[name]) && viewport[name] > 0)
        || !Number.isFinite(viewport.dpi) || viewport.dpi <= 0 || viewport.dpi > 16) {
      throw new Error('Missing or invalid native snapshot viewport')
    }
    if (snapshots.some(row => row.id === value.id)) throw new Error(`Duplicate native counter snapshot: ${value.id}`)
    const previous = snapshots.at(-1)
    if (previous && value.inputEvents < previous.inputEvents) throw new Error('Regressing native input watermark')
    snapshots.push(value)
  }
  const start = snapshots.find(row => row.id === firstId)
  const end = snapshots.find(row => row.id === lastId)
  if (!start || !end || start === end || snapshots.indexOf(start) >= snapshots.indexOf(end)) {
    throw new Error('Missing or reversed native counter interval snapshots')
  }
  if (start.buildId !== buildId || end.buildId !== buildId) throw new Error('Native snapshot generation mismatch')
  if (JSON.stringify(start.viewport) !== JSON.stringify(end.viewport)) throw new Error('Native interval viewport changed')
  const elapsedMs = end.elapsedMs - start.elapsedMs
  const frames = end.frames - start.frames
  const wakeups = end.wakeups - start.wakeups
  const deadlineWakeups = end.deadlineWakeups - start.deadlineWakeups
  if (elapsedMs <= 0 || [frames, wakeups, deadlineWakeups].some(value => value < 0) || deadlineWakeups > wakeups) {
    throw new Error('Regressing or impossible native interval counters')
  }
  return { buildId, elapsedMs, frames, wakeups, deadlineWakeups, start, end }
}
const TRANSITION_NOMINAL_MS = 300
const TRANSITION_DURATION_BUDGET_MS = [260, 420]
const TRANSITION_EXPECTED_EPISODES = 6
const TRANSITION_ACTIVE_DEADLINE_MAX_MS = 100
const TRANSITION_MAX_SAMPLE_GAP_MS = 100

function transitionTimingSummary(log, buildId) {
  if (typeof log !== 'string' || typeof buildId !== 'string'
      || !/^[A-Za-z0-9+._-]{1,200}$/.test(buildId)) {
    throw new Error('Invalid native transition evidence generation')
  }
  const lines = log.split(/\r?\n/)
  const firstLines = lines.filter(line => line.startsWith('native-measure: first-present '))
  const completeLines = lines.filter(line => line.startsWith('native-measure: complete '))
  if (firstLines.length !== 1 || completeLines.length !== 1) {
    throw new Error('Missing or duplicate native transition evidence terminal')
  }
  const first = /^native-measure: first-present ms=([\d.]+) build=([A-Za-z0-9+._-]+)$/.exec(firstLines[0])
  const complete = /^native-measure: complete frames=(\d+) wakeups=(\d+) deadlineWakeups=(\d+) elapsedMs=([\d.]+)$/.exec(completeLines[0])
  if (!first || !complete) throw new Error('Invalid native transition first-present/complete evidence')
  if (first[2] !== buildId) throw new Error('Native transition evidence generation mismatch')
  const firstPresentMs = Number(first[1])
  const terminal = {
    frames: Number(complete[1]), wakeups: Number(complete[2]),
    deadlineWakeups: Number(complete[3]), elapsedMs: Number(complete[4]),
  }
  if (!Number.isFinite(firstPresentMs) || firstPresentMs < 0
      || !['frames', 'wakeups', 'deadlineWakeups'].every(name => Number.isSafeInteger(terminal[name]) && terminal[name] >= 0)
      || !Number.isFinite(terminal.elapsedMs) || terminal.elapsedMs < 0
      || terminal.deadlineWakeups > terminal.wakeups) {
    throw new Error('Invalid native transition frame/wakeup terminal')
  }

  const snapshots = []
  const snapshotPrefix = 'native-measure: snapshot '
  for (const line of lines.filter(value => value.startsWith(snapshotPrefix))) {
    let value
    try { value = JSON.parse(line.slice(snapshotPrefix.length)) }
    catch { throw new Error('Malformed native transition snapshot') }
    if (!value || typeof value !== 'object' || Array.isArray(value)
        || !/^[A-Za-z0-9._-]{1,64}$/.test(value.id || '')
        || value.buildId !== buildId || !Number.isFinite(value.elapsedMs) || value.elapsedMs < 0
        || !['frames', 'wakeups', 'deadlineWakeups'].every(name => Number.isSafeInteger(value[name]) && value[name] >= 0)
        || !Number.isSafeInteger(value.inputEvents) || value.inputEvents < 0
        || value.deadlineWakeups > value.wakeups
        || !(value.nextDeadlineMs === null || Number.isFinite(value.nextDeadlineMs) && value.nextDeadlineMs >= 0)) {
      throw new Error('Invalid native transition snapshot')
    }
    // The scheduler deadline also includes author timers, image animation and drag work.
    // Require an explicit CSS clock; older snapshots cannot certify CSS motion.
    if (!Object.hasOwn(value, 'cssDeadlineMs') || !(value.cssDeadlineMs === null
        || Number.isFinite(value.cssDeadlineMs) && value.cssDeadlineMs >= 0)) {
      throw new Error('Missing or invalid native transition CSS deadline provenance')
    }
    const viewport = value.viewport
    if (!viewport || !['width', 'height'].every(name => Number.isSafeInteger(viewport[name]) && viewport[name] > 0)
        || !Number.isFinite(viewport.dpi) || viewport.dpi <= 0 || viewport.dpi > 16) {
      throw new Error('Missing or invalid native transition snapshot viewport')
    }
    if (snapshots.some(row => row.id === value.id)) throw new Error('Duplicate native transition snapshot: ' + value.id)
    snapshots.push(value)
  }
  if (!snapshots.length) throw new Error('Transition evidence requires snapshot interval data')
  const viewportKey = row => JSON.stringify([row.viewport.width, row.viewport.height, row.viewport.dpi])
  const expectedViewport = viewportKey(snapshots[0])
  for (let index = 1; index < snapshots.length; index++) {
    const previous = snapshots[index - 1]
    const current = snapshots[index]
    if (viewportKey(current) !== expectedViewport) throw new Error('Native transition interval viewport changed')
    if (current.elapsedMs <= previous.elapsedMs) throw new Error('Regressing native transition clock')
    for (const name of ['frames', 'wakeups', 'deadlineWakeups', 'inputEvents']) {
      if (current[name] < previous[name]) throw new Error('Regressing native transition counter: ' + name)
    }
  }
  if (firstPresentMs > snapshots[0].elapsedMs) throw new Error('Regressing native transition first-present clock')
  const last = snapshots.at(-1)
  if (terminal.elapsedMs < last.elapsedMs || terminal.frames < last.frames
      || terminal.wakeups < last.wakeups || terminal.deadlineWakeups < last.deadlineWakeups) {
    throw new Error('Regressing native transition terminal counter')
  }

  const sampleGaps = snapshots.slice(1).map((row, index) => row.elapsedMs - snapshots[index].elapsedMs)
  const sortedGaps = [...sampleGaps].sort((left, right) => left - right)
  const samplingIntervalMs = sortedGaps[Math.floor(sortedGaps.length / 2)] || 0
  if (!(samplingIntervalMs > 0)) throw new Error('Missing native transition sampling interval')
  const samplingGapBudgetMs = TRANSITION_MAX_SAMPLE_GAP_MS
  const maxSampleGapMs = Math.max(...sampleGaps)
  const isActive = row => row.cssDeadlineMs !== null && row.cssDeadlineMs <= TRANSITION_ACTIVE_DEADLINE_MAX_MS
  const episodes = []
  const makeEpisode = (startIndex, lastActiveIndex, boundaryIndex) => {
    const start = snapshots[startIndex]
    const end = snapshots[lastActiveIndex]
    const boundary = boundaryIndex === null ? null : snapshots[boundaryIndex]
    const baseline = startIndex ? snapshots[startIndex - 1] : null
    const baselineCounter = (name, fallback) => baseline ? baseline[name] : Math.max(0, start[name] - fallback)
    const observedEnd = boundary || end
    const gaps = snapshots.slice(startIndex, lastActiveIndex + 1).slice(1)
      .map((row, index) => row.elapsedMs - snapshots[startIndex + index].elapsedMs)
    return {
      index: episodes.length + 1,
      startId: start.id,
      endId: boundary ? boundary.id : null,
      durationMs: observedEnd.elapsedMs - start.elapsedMs,
      frames: observedEnd.frames - baselineCounter('frames', 1),
      wakeups: observedEnd.wakeups - baselineCounter('wakeups', 1),
      deadlineWakeups: observedEnd.deadlineWakeups - baselineCounter('deadlineWakeups', 1),
      samples: lastActiveIndex - startIndex + 1,
      maxGapMs: gaps.length ? Math.max(...gaps) : 0,
      complete: boundary !== null,
    }
  }
  let activeStart = null
  for (let index = 0; index < snapshots.length; index++) {
    if (isActive(snapshots[index])) {
      if (activeStart === null) activeStart = index
    } else if (activeStart !== null) {
      episodes.push(makeEpisode(activeStart, index - 1, index))
      activeStart = null
    }
  }
  if (activeStart !== null) episodes.push(makeEpisode(activeStart, snapshots.length - 1, null))

  const failures = []
  const fail = (criterion, observed, expected) => failures.push({ criterion, observed, expected })
  const inputWindow = inputWindowSummary(log, buildId, snapshots[0], last)
  // Aggregate timing lines are rounded to 0.001ms; input JSON keeps the native clock precision.
  if (inputWindow.coverageMs > firstPresentMs + 0.001 || inputWindow.completeMs > terminal.elapsedMs + 0.001) {
    throw new Error('Native input provenance disagrees with presentation or terminal clock')
  }
  if (maxSampleGapMs > TRANSITION_MAX_SAMPLE_GAP_MS) {
    fail('samplingCoverage', maxSampleGapMs, '<= ' + TRANSITION_MAX_SAMPLE_GAP_MS + 'ms between native snapshots')
  }
  if (snapshots[0].cssDeadlineMs !== null) fail('setup', snapshots[0].id, 'inactive CSS before first transition')
  const nativeInputEvents = inputWindow.within
  if (nativeInputEvents) fail('input', nativeInputEvents, 0)
  if (episodes.length !== TRANSITION_EXPECTED_EPISODES) {
    fail('episodes', episodes.length, TRANSITION_EXPECTED_EPISODES)
  }
  for (const episode of episodes) {
    if (!episode.complete) fail('unfinished', episode.index, 'inactive deadline boundary')
    if (episode.durationMs < TRANSITION_DURATION_BUDGET_MS[0] || episode.durationMs > TRANSITION_DURATION_BUDGET_MS[1]) {
      fail('duration', episode.durationMs, TRANSITION_DURATION_BUDGET_MS)
    }
    if (episode.frames < 4) fail('frames', episode.frames, 'at least 4 presented frames')
    if (episode.maxGapMs > samplingGapBudgetMs) fail('sampling', episode.maxGapMs, '<= ' + samplingGapBudgetMs + 'ms')
    if (episode.deadlineWakeups < 1) fail('deadlineWakeups', episode.deadlineWakeups, 'at least 1 deadline wakeup')
  }
  const budgetPass = failures.length === 0
  return {
    status: budgetPass ? 'TRANSITION_WINDOW_TIMING_PASS' : 'TRANSITION_WINDOW_TIMING_FAIL',
    budgetPass,
    buildId,
    firstPresentMs,
    expectedEpisodes: TRANSITION_EXPECTED_EPISODES,
    episodes,
    nominalMs: TRANSITION_NOMINAL_MS,
    durationBudgetMs: [...TRANSITION_DURATION_BUDGET_MS],
    samplingIntervalMs,
    samplingGapBudgetMs,
    maxSampleGapMs,
    activeDeadlineBudgetMs: TRANSITION_ACTIVE_DEADLINE_MAX_MS,
    nativeInputEvents,
    inputWindow,
    failures,
  }
}

module.exports = { processMetrics, runtimeCounters, idleSummary, treeVerdict, intervalCounters, transitionTimingSummary, nativeInputCount, nativeInputWindowCount, inputWindowSummary }
