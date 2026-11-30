'use strict'
// Independently compare Node's returned module sources with current ordinary files.
// This is a declared-module proof, not historical, license or OS-read clearance.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { fileURLToPath } = require('node:url')
const { captureInputPaths, parseCaptureJSON } = require('./capture-generated-components.cjs')

const ROOT = path.resolve(__dirname, '../../../../../')
const TARGET = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
const LIMIT = 64 * 1024 * 1024
const digest = bytes => ({ bytes: bytes.length, sha256: crypto.createHash('sha256').update(bytes).digest('hex') })
function check(condition, subject, expected, actual) {
  if (!condition) throw new Error(`CAPTURE_SOURCE_MISMATCH: ${subject}; expected=${expected}; actual=${actual}`)
}
function contained(file, directory) {
  const relative = path.relative(directory, file)
  return relative !== '' && relative !== '..' && !relative.startsWith('..' + path.sep) && !path.isAbsolute(relative)
}
function ordinary(file, directory = false) {
  const absolute = path.resolve(file)
  const root = path.parse(absolute).root
  let current = root
  for (const name of absolute.slice(root.length).split(path.sep).filter(Boolean)) {
    check(fs.readdirSync(current).includes(name), 'path spelling', name, current)
    current = path.join(current, name)
    const stat = fs.lstatSync(current)
    check(!stat.isSymbolicLink() && (current === absolute || stat.isDirectory()), 'ordinary path', absolute, current)
  }
  const stat = fs.lstatSync(absolute)
  check(directory ? stat.isDirectory() : stat.isFile() && stat.nlink === 1,
    'ordinary leaf', directory ? 'directory' : 'single-link file', absolute)
  return stat
}
function read(file, maximum = LIMIT) {
  ordinary(file)
  let fd
  try {
    fd = fs.openSync(file, fs.constants.O_RDONLY | (fs.constants.O_NOFOLLOW || 0))
    const before = fs.fstatSync(fd)
    check(before.isFile() && before.nlink === 1 && before.size <= maximum, 'bounded source', maximum, before.size)
    const bytes = fs.readFileSync(fd)
    const after = fs.fstatSync(fd)
    const current = ordinary(file)
    for (const key of ['dev', 'ino', 'size', 'mtimeMs', 'ctimeMs']) {
      check(before[key] === after[key] && before[key] === current[key], 'source changed during read ' + file, before[key], current[key])
    }
    check(bytes.length === before.size, 'complete source read', before.size, bytes.length)
    return bytes
  } finally {
    if (fd !== undefined) fs.closeSync(fd)
  }
}
function inspectTrace(bytes, repository, requiredModules) {
  check(Buffer.isBuffer(bytes) && bytes.length <= 1024 * 1024, 'raw trace bytes', 'Buffer <= 1MiB', bytes?.length)
  const trace = parseCaptureJSON(bytes, 'raw module trace')
  check(trace.schemaVersion === 1 && trace.mechanism === 'node:module.registerHooks synchronous load around nextLoad',
    'module observer', 'registerHooks schema1', trace.mechanism)
  check(trace.exitCode === 0 && trace.closedNormally === true && trace.dropped === 0,
    'normal trace close', 'exit0/closed/zero dropped', `${trace.exitCode}/${trace.closedNormally}/${trace.dropped}`)
  check(path.resolve(trace.repo) === path.resolve(repository), 'recorded repository', repository, trace.repo)
  check(Array.isArray(trace.events) && trace.eventCount === trace.events.length && trace.attempted === trace.events.length
    && trace.maxEvents >= trace.events.length && trace.maxEvents <= 65536,
  'trace event count', trace.events?.length, `${trace.eventCount}/${trace.attempted}/${trace.maxEvents}`)
  const sources = new Map()
  for (const event of trace.events) {
    if (event.path === null) {
      check(/^node:[A-Za-z0-9_./-]+$/.test(event.url) && event.sourceBytes === null && event.sourceSha256 === null,
        'builtin source boundary', 'node: URL/null source', event.url)
      continue
    }
    check(typeof event.path === 'string' && contained(event.path, repository), 'observed module root', repository, event.path)
    check(event.url.startsWith('file:') && path.resolve(fileURLToPath(event.url)) === path.resolve(event.path),
      'observed module URL', event.path, event.url)
    check(event.fileSourceCovered === true && Number.isSafeInteger(event.sourceBytes) && event.sourceBytes >= 0
      && event.sourceBytes <= LIMIT && /^[0-9a-f]{64}$/.test(event.sourceSha256),
    'actual returned source', 'covered bounded source/hash', event.path)
    const relative = path.relative(repository, event.path).split(path.sep).join('/')
    const identity = { bytes: event.sourceBytes, sha256: event.sourceSha256 }
    const previous = sources.get(relative)
    check(!previous || previous.bytes === identity.bytes && previous.sha256 === identity.sha256,
      'repeated returned source', previous && JSON.stringify(previous), relative)
    sources.set(relative, identity)
  }
  const missing = requiredModules.filter(file => !sources.has(file))
  check(missing.length === 0, 'required actual module loads', requiredModules.length, missing.join(','))
  return { trace, sources, requiredCount: requiredModules.length,
    fileLoads: trace.events.filter(event => event.path !== null).length,
    builtinLoads: trace.events.filter(event => event.path === null).length }
}
function compareSource(repository, relative, expected) {
  check(typeof relative === 'string' && relative.split('/').every(part => part && part !== '.' && part !== '..')
    && !relative.includes('\\') && !path.isAbsolute(relative), 'relative module path', 'non-traversing module', relative)
  const file = path.join(repository, relative)
  check(contained(file, repository), 'source confinement', repository, file)
  const observed = { ...digest(read(file)), exists: true }
  return { path: relative, expected, observed,
    match: expected.bytes === observed.bytes && expected.sha256 === observed.sha256 }
}
function write(file, value) {
  check(contained(file, TARGET), 'proof output confinement', TARGET, file)
  ordinary(path.dirname(file), true)
  fs.writeFileSync(file, JSON.stringify(value, null, 2) + '\n', { flag: 'wx' })
}
function moduleGroup(sources, group) {
  check(Number.isSafeInteger(group) && group >= 1 && group <= 7, 'proof group', '1..7', group)
  return [...sources].sort(([left], [right]) => left.localeCompare(right))
    .filter((_, index) => index % 7 === group - 1).map(([file, expected]) => ({ path: file, expected }))
}
function proveModuleGroup(checkpoint, group) {
  check(Number.isSafeInteger(group) && group >= 1 && group <= 7, 'proof group', '1..7', group)
  checkpoint = path.resolve(checkpoint)
  check(contained(checkpoint, TARGET), 'checkpoint confinement', TARGET, checkpoint)
  ordinary(checkpoint, true)
  const started = new Date().toISOString()
  const traceBytes = read(path.join(checkpoint, 'run-a/module-loads-v2.json'), 1024 * 1024)
  check(traceBytes.equals(read(path.join(checkpoint, 'run-b/module-loads-v2.json'), 1024 * 1024)),
    'independent A/B trace comparison', 'byte equal', 'different trace bytes')
  const inspected = inspectTrace(traceBytes, ROOT, captureInputPaths().modules)
  const rows = moduleGroup(inspected.sources, group)
  check(rows.length > 0, 'proof group coverage', 'nonempty group', group)
  const suffix = String(group).padStart(2, '0')
  const input = path.join(checkpoint, 'resumed-observed-module-inputs-' + suffix + '.json')
  write(input, { schemaVersion: 1, group, sources: rows })
  const results = rows.map(row => compareSource(ROOT, row.path, row.expected))
  const matched = results.filter(row => row.match).length
  const proof = { schemaVersion: 1,
    status: matched === results.length ? 'PASS_OBSERVED_RETURNED_SOURCE_MATCHES_CURRENT_DISK' : 'FAIL_OBSERVED_SOURCE_DISK_MISMATCH',
    started, finished: new Date().toISOString(),
    input: { path: path.relative(checkpoint, input).split(path.sep).join('/'), sha256: digest(read(input)).sha256 },
    traceIdentity: { ...digest(traceBytes), eventCount: inspected.trace.eventCount },
    checked: results.length, matched, results, fullOSAndNonmoduleReadClosureVerified: false }
  const output = path.join(checkpoint, 'resumed-module-disk-proof-' + suffix + '.json')
  write(output, proof)
  check(matched === results.length, 'independent source/disk proof ' + group, results.length, matched)
  return { output, checked: results.length, matched }
}
function main(argv) {
  const args = Object.create(null)
  for (let index = 0; index < argv.length; index += 2) {
    check(['--checkpoint', '--group'].includes(argv[index]) && index + 1 < argv.length && !Object.hasOwn(args, argv[index]),
      'proof CLI', 'unique checkpoint/group pairs', argv[index])
    args[argv[index]] = argv[index + 1]
  }
  check(args['--checkpoint'] && args['--group'], 'proof CLI', '--checkpoint and --group', 'missing')
  process.stdout.write(JSON.stringify(proveModuleGroup(args['--checkpoint'], Number(args['--group']))) + '\n')
}
module.exports = { inspectTrace, compareSource, moduleGroup, proveModuleGroup, read, ordinary, digest }
if (require.main === module) {
  try { main(process.argv.slice(2)) } catch (error) { process.stderr.write(error.message + '\n'); process.exitCode = 1 }
}
