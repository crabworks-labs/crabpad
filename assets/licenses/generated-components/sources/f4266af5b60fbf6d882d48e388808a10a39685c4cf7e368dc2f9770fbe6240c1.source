'use strict'
// Run two fresh extractors with one observed single-link Node/compiler pair.
// This produces a checkpoint only; it never promotes a generated companion.
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const proof = require('./check-generated-modules.cjs')
const { captureInputPaths, parseCaptureJSON } = require('./capture-generated-components.cjs')

const ROOT = path.resolve(__dirname, '../../../../../')
const TARGET = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
const TABLE = 'backend/crates/crabpad-runtime/src/vline/native-naive.tbl'
const TRACE = path.join(__dirname, 'trace-generated-modules.cjs')
function check(condition, subject, expected, actual) {
  if (!condition) throw new Error(`CAPTURE_CHECKPOINT_FAILED: ${subject}; expected=${expected}; actual=${actual}`)
}
function inside(root, file) {
  const relative = path.relative(root, file)
  return relative !== '' && relative !== '..' && !relative.startsWith('..' + path.sep) && !path.isAbsolute(relative)
}
function safeOutput(file) {
  check(inside(TARGET, file), 'output confinement', TARGET, file)
  proof.ordinary(path.dirname(file), true)
  check(!fs.existsSync(file), 'exclusive checkpoint output', 'absent path', file)
}
function write(file, bytes) {
  safeOutput(file)
  fs.writeFileSync(file, bytes, { flag: 'wx' })
  proof.ordinary(file)
}
function json(file, value) { write(file, Buffer.from(JSON.stringify(value, null, 2) + '\n')) }
function identity(file, maximum) { return proof.digest(proof.read(file, maximum)) }
function same(left, right) { return left.bytes === right.bytes && left.sha256 === right.sha256 }
function copyExecutable(source, destination) {
  source = fs.realpathSync(source)
  proof.ordinary(path.dirname(source), true)
  const before = fs.lstatSync(source)
  check(before.isFile() && !before.isSymbolicLink() && before.size > 0 && before.size <= 128 * 1024 * 1024,
    'executable copy source', 'ordinary bounded file', source)
  const fd = fs.openSync(source, fs.constants.O_RDONLY | (fs.constants.O_NOFOLLOW || 0))
  let bytes
  try {
    const opened = fs.fstatSync(fd)
    check(opened.dev === before.dev && opened.ino === before.ino && opened.size === before.size,
      'executable open race', 'same source', source)
    bytes = fs.readFileSync(fd)
    const after = fs.fstatSync(fd)
    const current = fs.lstatSync(source)
    for (const key of ['dev', 'ino', 'size', 'mtimeMs', 'ctimeMs']) {
      check(before[key] === after[key] && before[key] === current[key], 'executable copy race', before[key], current[key])
    }
  } finally { fs.closeSync(fd) }
  write(destination, bytes)
  const result = identity(destination, 128 * 1024 * 1024)
  check(bytes.length === before.size && same(proof.digest(bytes), result), 'independent executable copy', before.size, result.bytes)
  return { source, ...result }
}
function pins(files) {
  return files.map(file => ({ path: file, expected: identity(path.join(ROOT, file)) }))
}
function verifyPins(rows) {
  return rows.map(row => {
    const observed = identity(path.join(ROOT, row.path))
    return { ...row, observed, unchanged: same(row.expected, observed) }
  })
}
function metadata(file, root, maximum = 32 * 1024 * 1024) {
  const relative = path.relative(root, file)
  check(inside(root, file), 'checkpoint metadata confinement', root, file)
  return { path: relative.split(path.sep).join('/'), ...identity(file, maximum) }
}
function collectRun(checkpoint, label, nodeFile, compilerFile, initial) {
  const directory = path.join(checkpoint, 'run-' + label)
  fs.mkdirSync(directory)
  const tmp = path.join(directory, 'target/tmp')
  fs.mkdirSync(tmp, { recursive: true })
  const traceFile = path.join(directory, 'module-loads-v2.json')
  const uiRoot = path.join(ROOT, 'ui'), naiveRoot = path.join(uiRoot, 'node_modules/naive-ui')
  const args = ['--require', TRACE, path.join(__dirname, '../vue-nativec/extract-naive.mjs'), ROOT,
    '--out-root', directory, '--tools', compilerFile]
  const compilerBefore = identity(compilerFile, 128 * 1024 * 1024)
  const started = new Date().toISOString()
  const result = spawnSync(nodeFile, args, { cwd: ROOT, encoding: null, timeout: 540000, maxBuffer: 16 * 1024 * 1024,
    env: { ...process.env, NODE_OPTIONS: '', TEMP: tmp, TMP: tmp, CRABPAD_UI_ROOT: uiRoot,
      CRABPAD_NAIVE_ROOT: naiveRoot, CRABPAD_OUT_ROOT: directory, CRABPAD_LOAD_V2_SINK: traceFile } })
  const finished = new Date().toISOString()
  const stdoutFile = path.join(directory, 'generator.stdout.log'), stderrFile = path.join(directory, 'generator.stderr.log')
  write(stdoutFile, result.stdout || Buffer.alloc(0)); write(stderrFile, result.stderr || Buffer.alloc(0))
  const compilerAfter = identity(compilerFile, 128 * 1024 * 1024)
  const inputChanges = verifyPins(initial).filter(row => !row.unchanged)
  let inspected, traceBytes, traceError = null
  try { traceBytes = proof.read(traceFile, 1024 * 1024); inspected = proof.inspectTrace(traceBytes, ROOT, captureInputPaths().modules) }
  catch (error) { traceError = error.message }
  const artifact = path.join(directory, 'crates/crabpad-runtime/src/vline/native-naive.tbl')
  const diagnostic = path.join(directory, 'target/native-naive.json')
  const tableMatches = fs.existsSync(artifact) && same(identity(artifact), identity(path.join(ROOT, TABLE)))
  let diagnosticError = null
  try { parseCaptureJSON(proof.read(diagnostic, 1024 * 1024), 'generator diagnostic') }
  catch (error) { diagnosticError = error.message }
  const success = result.status === 0 && !result.error && !result.signal && !traceError && !diagnosticError
    && same(compilerBefore, compilerAfter) && inputChanges.length === 0 && tableMatches
  const receipt = { status: success ? 'GENERATION_AND_TRACE_SHAPE_PASS' : 'GENERATION_OR_TRACE_FAILED',
    attempt: 1, run: label, exe: nodeFile, args, cwd: ROOT, TEMP: tmp, TMP: tmp,
    explicitRoots: { uiRoot, naiveRoot, outRoot: directory },
    trace: { path: path.relative(checkpoint, traceFile).split(path.sep).join('/'),
      ...(traceBytes ? proof.digest(traceBytes) : { bytes: 0, sha256: '0'.repeat(64) }),
      node: inspected?.trace.node || null, eventCount: inspected?.trace.eventCount || 0,
      closedNormally: inspected?.trace.closedNormally === true, dropped: inspected?.trace.dropped ?? null,
      expectedEntryCount: captureInputPaths().modules.length, missingExpectedModuleEntries: [],
      uncoveredFileLoads: [], error: traceError, traceShapeHealthy: traceError === null,
      returnedSourceVsDiskVerification: 'pending independent module groups', allOSAndNonmoduleReadClosureVerified: false },
    started, noRetry: true, finished, generatorInvocations: 1, exitCode: result.status,
    signal: result.signal, error: result.error?.message || null, stdout: metadata(stdoutFile, checkpoint), stderr: metadata(stderrFile, checkpoint),
    artifact: fs.existsSync(artifact) ? metadata(artifact, checkpoint) : null,
    diagnostic: fs.existsSync(diagnostic) ? metadata(diagnostic, checkpoint) : null,
    compilerBefore, compilerAfter, inputChanges, artifactMatchesInherited: tableMatches,
    legalOrHistoricGenerationClearanceClaimed: false, noInheritedTableOverwrite: true }
  json(path.join(directory, 'receipt.json'), receipt)
  check(success, 'actual generator ' + label, 'exit0/normal trace/diagnostic/unchanged inputs/same table',
    JSON.stringify({ receipt, diagnosticError }))
  return { ...inspected, traceBytes }
}
function completeProofs(checkpoint, inspected, nodeFile) {
  const traceBytes = inspected.traceBytes, traceIdentity = proof.digest(traceBytes)
  const independentProofs = [], inputPins = [], seen = new Set()
  for (let group = 1; group <= 7; group++) {
    const result = spawnSync(nodeFile, [path.join(__dirname, 'check-generated-modules.cjs'), '--checkpoint', checkpoint, '--group', String(group)],
      { cwd: ROOT, encoding: 'utf8', timeout: 180000, env: { ...process.env, NODE_OPTIONS: '' } })
    write(path.join(checkpoint, 'proof-' + group + '.stdout.log'), Buffer.from(result.stdout || ''))
    write(path.join(checkpoint, 'proof-' + group + '.stderr.log'), Buffer.from(result.stderr || ''))
    check(result.status === 0 && !result.error && !result.signal, 'independent proof process ' + group,
      'exit0/no error/no signal', `${result.status}/${result.error?.message}/${result.signal}`)
    const suffix = String(group).padStart(2, '0')
    const file = path.join(checkpoint, 'resumed-module-disk-proof-' + suffix + '.json')
    const bytes = proof.read(file, 1024 * 1024), value = parseCaptureJSON(bytes, 'independent module proof ' + group)
    check(value.schemaVersion === 1 && value.status === 'PASS_OBSERVED_RETURNED_SOURCE_MATCHES_CURRENT_DISK'
      && value.fullOSAndNonmoduleReadClosureVerified === false, 'proof schema/status/scope ' + group,
    'schema1/PASS/false OS and nonmodule scope', `${value.schemaVersion}/${value.status}/${value.fullOSAndNonmoduleReadClosureVerified}`)
    const expected = proof.moduleGroup(inspected.sources, group)
    check(Array.isArray(value.results) && value.results.length === expected.length
      && value.checked === expected.length && value.matched === expected.length,
    'complete proof coverage ' + group, expected.length, `${value.results?.length}/${value.checked}/${value.matched}`)
    const inputFile = path.join(checkpoint, 'resumed-observed-module-inputs-' + suffix + '.json')
    const inputBytes = proof.read(inputFile, 1024 * 1024), inputIdentity = proof.digest(inputBytes)
    const input = parseCaptureJSON(inputBytes, 'independent module inputs ' + group)
    check(value.input?.path === path.relative(checkpoint, inputFile).split(path.sep).join('/')
      && value.input.sha256 === inputIdentity.sha256 && input.schemaVersion === 1 && input.group === group
      && Array.isArray(input.sources) && input.sources.length === expected.length,
    'complete proof input binding ' + group, `${group}/${inputIdentity.sha256}/${expected.length}`, JSON.stringify(value.input))
    check(value.traceIdentity && same(value.traceIdentity, traceIdentity)
      && value.traceIdentity.eventCount === inspected.trace.eventCount, 'complete proof trace binding ' + group,
    JSON.stringify(traceIdentity), JSON.stringify(value.traceIdentity))
    for (let index = 0; index < expected.length; index++) {
      const wanted = expected[index], row = value.results[index], selected = input.sources[index]
      check(row && row.path === wanted.path && row.match === true && row.observed?.exists === true
        && row.expected && same(row.expected, wanted.expected) && same(row.observed, wanted.expected)
        && selected?.path === wanted.path && selected.expected && same(selected.expected, wanted.expected)
        && !seen.has(wanted.path), 'complete proof rows ' + group, JSON.stringify(wanted), JSON.stringify(row))
      const current = proof.compareSource(ROOT, wanted.path, wanted.expected)
      check(current.match && same(current.observed, row.observed), 'complete proof rows current disk ' + group,
        JSON.stringify(wanted), JSON.stringify(current))
      seen.add(wanted.path)
    }
    const observed = proof.digest(bytes)
    independentProofs.push({ path: path.relative(checkpoint, file).split(path.sep).join('/'),
      expectedSha256: observed.sha256, observedSha256: observed.sha256, bytes: observed.bytes,
      checked: value.checked, matched: value.matched, unchanged: true })
    inputPins.push({ file: inputFile, identity: inputIdentity })
  }
  check(seen.size === inspected.sources.size, 'complete proof coverage union', inspected.sources.size, seen.size)
  for (const row of independentProofs) {
    const observed = identity(path.join(checkpoint, row.path), 1024 * 1024)
    check(observed.sha256 === row.expectedSha256 && observed.bytes === row.bytes,
      'complete proof unchanged before aggregate', row.expectedSha256, observed.sha256)
    row.observedSha256 = observed.sha256
  }
  for (const row of inputPins) check(same(row.identity, identity(row.file, 1024 * 1024)),
    'complete proof input unchanged before aggregate', row.identity.sha256, row.file)
  for (const label of ['a', 'b']) check(traceBytes.equals(proof.read(path.join(checkpoint, 'run-' + label + '/module-loads-v2.json'), 1024 * 1024)),
    'complete proof trace unchanged before aggregate', 'same actual A/B observed bytes', label)
  for (const [file, expected] of inspected.sources) {
    const current = proof.compareSource(ROOT, file, expected)
    check(current.match, 'complete proof rows final current disk', JSON.stringify(expected), JSON.stringify(current))
  }
  json(path.join(checkpoint, 'resumed-module-disk-verification.json'), {
    schemaVersion: 1, status: 'PASS_OBSERVED_RETURNED_SOURCES_MATCH_CURRENT_DISK',
    traceIdentity, runs: ['a', 'b'], sameRawTraceBytes: true,
    eventCountPerRun: inspected.trace.eventCount, observedFileLoadsPerRun: inspected.fileLoads,
    uniqueFileSources: inspected.sources.size, checked: independentProofs.reduce((n, row) => n + row.checked, 0),
    matched: independentProofs.reduce((n, row) => n + row.matched, 0), builtinLoadsPerRun: inspected.builtinLoads,
    independentProofs, allOSAndNonmoduleReadClosureVerified: false, historicGenerationAuthenticated: false,
    legalClearanceClaimed: false,
  })
}
function collectCheckpoint(options) {
  const name = options.name
  check(typeof name === 'string' && /^generated-components-[A-Za-z0-9][A-Za-z0-9-]{0,72}$/.test(name),
    'checkpoint name', 'generated-components- ASCII token', name)
  proof.ordinary(TARGET, true)
  const checkpoint = path.join(TARGET, name)
  safeOutput(checkpoint)
  const inherited = identity(path.join(ROOT, TABLE))
  const files = [...new Set([...captureInputPaths().references, ...captureInputPaths().modules])]
  const initial = pins(files)
  fs.mkdirSync(checkpoint)
  const marker = path.join(checkpoint, 'CHECKPOINT_INCOMPLETE.txt')
  write(marker, Buffer.from('Generation checkpoint incomplete; no promotion or delivery claim.\n'))
  fs.mkdirSync(path.join(checkpoint, 'node')); fs.mkdirSync(path.join(checkpoint, 'compiler'))
  const nodeFile = path.join(checkpoint, 'node/node.exe'), compilerFile = path.join(checkpoint, 'compiler/crabpad-tools.exe')
  const node = copyExecutable(process.execPath, nodeFile)
  const compiler = copyExecutable(path.join(TARGET, 'release/crabpad-tools.exe'), compilerFile)
  json(path.join(checkpoint, 'executables.json'), { node, compiler,
    claim: 'Current byte-equal ordinary single-link copies; not executable/OS/historical provenance.' })
  const a = collectRun(checkpoint, 'a', nodeFile, compilerFile, initial)
  const b = collectRun(checkpoint, 'b', nodeFile, compilerFile, initial)
  check(proof.read(path.join(checkpoint, 'run-a/module-loads-v2.json')).equals(proof.read(path.join(checkpoint, 'run-b/module-loads-v2.json'))),
    'actual A/B trace bytes', 'byte equal', 'different')
  check(a.sources.size === b.sources.size, 'actual A/B observed files', a.sources.size, b.sources.size)
  completeProofs(checkpoint, a, nodeFile)
  const final = verifyPins(initial)
  check(final.every(row => row.unchanged) && same(inherited, identity(path.join(ROOT, TABLE))),
    'post-generation source pins', 'unchanged current inputs/table', JSON.stringify(final.filter(row => !row.unchanged)))
  json(path.join(checkpoint, 'resumed-input-pins-final.json'), { schemaVersion: 1,
    status: 'PASS_CURRENT_SELECTED_INPUTS_UNCHANGED', checks: final })
  const closed = { status: 'CURRENT_CHECKPOINT_COMPLETE_NOT_CAPTURED', checkpoint,
    component: inherited, events: a.trace.eventCount, observedFiles: a.sources.size,
    nodeFile, nodeIdentity: { size: node.bytes, sha256: node.sha256 }, compilerFile,
    fullOSAndNonmoduleReadClosureVerified: false, historicGenerationAuthenticated: false, legalClearanceClaimed: false }
  json(path.join(checkpoint, 'checkpoint.json'), closed)
  fs.unlinkSync(marker)
  return closed
}
function main(argv) {
  check(argv.length === 2 && argv[0] === '--name', 'collector CLI', '--name generated-components-token', argv.join(' '))
  process.stdout.write(JSON.stringify(collectCheckpoint({ name: argv[1] })) + '\n')
}
module.exports = { collectCheckpoint }
if (require.main === module) {
  try { main(process.argv.slice(2)) } catch (error) { process.stderr.write(error.message + '\n'); process.exitCode = 1 }
}
