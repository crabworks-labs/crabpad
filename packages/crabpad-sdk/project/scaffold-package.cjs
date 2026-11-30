// Standalone local candidates only. Integrity is not authenticity, license clearance
// or clean-machine certification; the runtime resource manifest stays unchanged.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { readDistribution } = require('../licenses/license-materials.cjs')

const ASSETS = 'assets.manifest.json'
const DISTRIBUTION = 'distribution.manifest.json'
const INCOMPLETE = 'INCOMPLETE.txt'
const RUNTIME = 'crabpad-native.exe'
const MAX_FILE = 64 * 1024 * 1024
const MAX_TOTAL = 256 * 1024 * 1024
const REQUIRED = ['app.cjs', 'author.tbl', 'components.tbl', 'build-id.txt', 'native.config.json',
  'fonts/NotoSansSC-Regular.ttf', 'fonts/NotoSansSC-Bold.ttf', 'fonts/OFL.txt']
const GENERATED = {
  'run.cmd': '@echo off\r\nsetlocal EnableExtensions DisableDelayedExpansion\r\n"%~dp0crabpad-native.exe" --root "%~dp0."\r\nexit /b %ERRORLEVEL%\r\n',
  'CANDIDATE_ONLY.txt': 'Local candidate only: complete redistribution licenses, runtime dependencies and clean-machine validation remain pending.\n',
  'README.md': `# Native Vue local candidate

Run run.cmd on Windows, or run the executable with --root pointing to this directory.
The launcher uses its own directory and does not require the author's project path.
Only declared runtime assets, the executable and these distribution files are included.

assets.manifest.json is the runtime resource snapshot. distribution.manifest.json
also covers the executable, resource manifest, launcher and notices. Hashes detect
accidental corruption; they are not authenticity signatures and cannot prove a
matched executable/JavaScript implementation beyond the declared ABI versions.

CANDIDATE_ONLY: complete application/Rust/JavaScript redistribution licenses,
MSVC/UCRT/graphics runtime requirements, clean-machine startup and lightweight
performance budgets are not certified. Font OFL text accompanies the font files.
third-party/ contains the actual bundle's npm originals and the selected runtime's
Cargo material snapshot. Its inventory preserves unresolved inputs and SPDX
expressions; complete files do not by themselves grant application redistribution.
Do not redistribute this as a finished SDK. No system DLLs are copied or installed.
`,
}
const RESERVED = new Set([ASSETS, DISTRIBUTION, INCOMPLETE, RUNTIME, ...Object.keys(GENERATED), 'entry.js', 'author.css', 'dev.json'].map(name => name.toLowerCase()))
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex')

function resolvePath(value) {
  if (typeof value !== 'string' || !value.trim() || /[\x00-\x1f]/.test(value) || value.split(/[\\/]+/).includes('..')) {
    throw new Error(`Invalid candidate path: ${value}`)
  }
  return path.resolve(value)
}
function inside(parent, file) {
  const rel = path.relative(parent, file)
  return rel && rel !== '..' && !rel.startsWith(`..${path.sep}`) && !path.isAbsolute(rel)
}
function plainPath(file, missing = false) {
  const root = path.parse(file).root
  let current = root
  const parts = file.slice(root.length).split(path.sep).filter(Boolean)
  for (let i = 0; i <= parts.length; i++) {
    if (i) current = path.join(current, parts[i - 1])
    let stat
    try { stat = fs.lstatSync(current) } catch (error) {
      if (missing && error.code === 'ENOENT') return
      throw new Error(`Required plain path ${current}: ${error.message}`)
    }
    if (stat.isSymbolicLink()) throw new Error(`Link/junction is not allowed: ${current}`)
    if (i < parts.length && !stat.isDirectory()) throw new Error(`Parent is not a directory: ${current}`)
  }
}
function noCandidateAncestor(directory, packageRoot) {
  for (let parent = path.dirname(directory); parent === packageRoot || inside(packageRoot, parent); parent = path.dirname(parent)) {
    if ([DISTRIBUTION, INCOMPLETE].some(name => fs.existsSync(path.join(parent, name)))) {
      throw new Error(`Nested candidate output would modify an existing candidate: ${parent}`)
    }
  }
}
function read(file, max = MAX_FILE) {
  plainPath(file)
  const stat = fs.lstatSync(file)
  if (!stat.isFile() || stat.size > max) throw new Error(`Invalid or oversized candidate file: ${file}`)
  const bytes = fs.readFileSync(file)
  if (bytes.length > max) throw new Error(`Candidate file grew beyond limit: ${file}`)
  return bytes
}
function safeName(name) {
  return typeof name === 'string' && name.length > 0 && name.length <= 1000
    && !/[\\\x00-\x1f<>:"|?*]/.test(name) && !name.startsWith('/')
    && name.split('/').every(part => part && part !== '.' && part !== '..' && !/[. ]$/.test(part)
      && !/^(con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/i.test(part))
}
function entries(rows, label) {
  if (!Array.isArray(rows) || !rows.length || rows.length > 4096) throw new Error(`Invalid ${label} inventory`)
  const seen = new Set()
  let total = 0
  for (const row of rows) {
    if (!row || !safeName(row.path) || seen.has(row.path.toLowerCase())
        || !Number.isSafeInteger(row.size) || row.size < 0 || row.size > MAX_FILE
        || typeof row.sha256 !== 'string' || !/^[a-f0-9]{64}$/.test(row.sha256)) {
      throw new Error(`Invalid/duplicate ${label} entry: ${JSON.stringify(row)}`)
    }
    seen.add(row.path.toLowerCase())
    total += row.size
    if (total > MAX_TOTAL) throw new Error(`${label} exceeds 256 MiB`)
  }
  return rows
}
function parse(bytes, label) {
  try { return JSON.parse(bytes.toString('utf8')) } catch (error) { throw new Error(`Invalid ${label}: ${error.message}`) }
}
function resourceManifest(bytes) {
  const manifest = parse(bytes, ASSETS)
  if (!manifest || typeof manifest.buildId !== 'string' || !/^[a-zA-Z0-9][a-zA-Z0-9+._-]{0,199}$/.test(manifest.buildId)
      || manifest.runtimeAbi !== 1 || manifest.styleAbi !== 2) throw new Error('Invalid resource build ID or runtime/style ABI')
  entries(manifest.assets, 'resource')
  for (const row of manifest.assets) {
    if (RESERVED.has(row.path.toLowerCase())) throw new Error(`Reserved/build-only resource: ${row.path}`)
  }
  for (const name of REQUIRED) if (!manifest.assets.some(row => row.path === name)) throw new Error(`Missing required resource: ${name}`)
  return manifest
}
function checkBytes(bytes, expected, generated = false) {
  if (bytes.length === expected.size && digest(bytes) === expected.sha256) return
  if (!generated) throw new Error(`Size/hash mismatch: ${expected.path}`)
  const code = 'GENERATED_COPY_HASH_MISMATCH'
  const issue = { kind: 'generated', code, componentPath: 'components.tbl', subject: expected.path,
    expected: { size: expected.size, sha256: expected.sha256 }, actual: { size: bytes.length, sha256: digest(bytes) } }
  throw Object.assign(new Error(code + ': size/hash mismatch: ' + expected.path), issue, { issues: [issue] })
}
function checkGeneration(manifest, contents) {
  const build = contents.get('build-id.txt').toString('utf8').trim()
  const banner = `/*! crabpad-build-id: ${manifest.buildId} */\n`
  if (build !== manifest.buildId || !contents.get('app.cjs').toString('utf8').startsWith(banner)) {
    throw new Error('Resource bundle generation mismatch')
  }
  for (const name of REQUIRED.filter(name => !['author.tbl', 'components.tbl'].includes(name))) {
    if (!contents.get(name).length) throw new Error(`Required nonempty resource: ${name}`)
  }
}
function listFiles(directory, prefix = '', found = []) {
  if (prefix.split('/').length > 32 || found.length > 4096) throw new Error('Candidate inventory exceeds limits')
  plainPath(path.join(directory, prefix))
  for (const item of fs.readdirSync(path.join(directory, prefix), { withFileTypes: true })) {
    const name = prefix ? `${prefix}/${item.name}` : item.name
    if (!safeName(name) || item.isSymbolicLink()) throw new Error(`Invalid/linked candidate entry: ${name}`)
    if (item.isDirectory()) listFiles(directory, name, found)
    else if (item.isFile()) found.push(name)
    else throw new Error(`Unsupported candidate entry: ${name}`)
  }
  return found.sort()
}
function record(name, bytes) { return { path: name, size: bytes.length, sha256: digest(bytes) } }

function verify(directory, expectedBuild, pending = false) {
  directory = resolvePath(directory)
  const distribution = parse(read(path.join(directory, DISTRIBUTION), 2 * 1024 * 1024), DISTRIBUTION)
  if (!distribution || distribution.schemaVersion !== 1 || distribution.status !== 'CANDIDATE_ONLY'
      || distribution.runtimeVerified !== false || distribution.licensesComplete !== false
      || distribution.runtimeAbi !== 1 || distribution.styleAbi !== 2) throw new Error('Invalid candidate certification/schema')
  const rows = entries(distribution.files, 'distribution')
  if (rows.some(row => [DISTRIBUTION, INCOMPLETE].some(name => name.toLowerCase() === row.path.toLowerCase()))) {
    throw new Error('Distribution inventory cannot include itself or an incomplete marker')
  }
  const expectedFiles = [...rows.map(row => row.path), DISTRIBUTION, ...(pending ? [INCOMPLETE] : [])].sort()
  const actual = listFiles(directory)
  if (JSON.stringify(actual) !== JSON.stringify(expectedFiles)) throw new Error(`Candidate file set mismatch: actual=${JSON.stringify(actual)} expected=${JSON.stringify(expectedFiles)}`)
  const contents = new Map()
  for (const row of rows) {
    const bytes = read(path.join(directory, row.path))
    checkBytes(bytes, row)
    contents.set(row.path, bytes)
  }
  if (!contents.has(ASSETS) || !contents.has(RUNTIME) || !contents.get(RUNTIME).length) throw new Error('Missing resource manifest/runtime executable')
  const manifest = resourceManifest(contents.get(ASSETS))
  const licenses = readDistribution(directory, contents.get(RUNTIME), manifest.buildId, { componentBytes: contents.get('components.tbl') })
  const payloadNames = [...manifest.assets.map(row => row.path), ASSETS, RUNTIME, ...Object.keys(GENERATED), ...licenses.keys()].sort()
  if (JSON.stringify(rows.map(row => row.path).sort()) !== JSON.stringify(payloadNames)) throw new Error('Distribution/resource inventory mismatch')
  if (distribution.buildId !== manifest.buildId || (expectedBuild && expectedBuild !== manifest.buildId)) throw new Error('Distribution build ID mismatch')
  for (const row of manifest.assets) checkBytes(contents.get(row.path), row)
  checkGeneration(manifest, contents)
  for (const [name, value] of Object.entries(GENERATED)) {
    if (!contents.get(name)?.equals(Buffer.from(value))) throw new Error(`Candidate launcher/notice changed: ${name}`)
  }
  return { status: 'CANDIDATE_ONLY', directory, buildId: manifest.buildId, runtimeVerified: false, licensesComplete: false,
    files: rows, payloadBytes: rows.reduce((sum, row) => sum + row.size, 0) + fs.statSync(path.join(directory, DISTRIBUTION)).size }
}
function verifyStandaloneCandidate(directory, expectedBuild) { return verify(directory, expectedBuild) }

function packageStandalone({ projectRoot, source, runtime, outDir } = {}) {
  const project = resolvePath(projectRoot)
  source = resolvePath(source)
  runtime = resolvePath(runtime)
  plainPath(project)
  if (!inside(path.join(project, 'target/build'), source)) throw new Error('Package source must be a generation under project target/build')
  const manifestBytes = read(path.join(source, ASSETS), 2 * 1024 * 1024)
  const manifest = resourceManifest(manifestBytes)
  const packageRoot = path.join(project, 'target/package')
  const directory = resolvePath(outDir || path.join(packageRoot, manifest.buildId))
  if (!inside(packageRoot, directory) || directory === source || inside(source, directory) || inside(directory, source)
      || directory === runtime || inside(directory, runtime)) throw new Error('Candidate output must be a fresh target/package directory without input overlap')
  plainPath(directory, true)
  noCandidateAncestor(directory, packageRoot)
  if (fs.existsSync(directory)) throw new Error(`Output already exists; refusing overwrite: ${directory}`)
  const originals = new Map([[ASSETS, { source: path.join(source, ASSETS), bytes: manifestBytes }]])
  for (const row of manifest.assets) {
    const file = path.join(source, row.path), bytes = read(file)
    checkBytes(bytes, row)
    originals.set(row.path, { source: file, bytes })
  }
  checkGeneration(manifest, new Map([...originals].map(([name, item]) => [name, item.bytes])))
  const runtimeBytes = read(runtime)
  if (!runtimeBytes.length) throw new Error('Required nonempty runtime executable')
  originals.set(RUNTIME, { source: runtime, bytes: runtimeBytes })
  for (const [name, bytes] of readDistribution(source, runtimeBytes, manifest.buildId, { componentBytes: originals.get('components.tbl').bytes })) {
    if (originals.has(name)) throw new Error(`License material conflicts with a runtime resource: ${name}`)
    originals.set(name, { source: path.join(source, name), bytes })
  }
  const payload = new Map([...originals].map(([name, item]) => [name, item.bytes]))
  for (const [name, value] of Object.entries(GENERATED)) payload.set(name, Buffer.from(value))
  const rows = entries([...payload].map(([name, bytes]) => record(name, bytes)).sort((a, b) => a.path.localeCompare(b.path)), 'distribution')
  const isGeneratedCopy = name => name === 'components.tbl' || name.startsWith('third-party/')
  const checkOriginals = () => {
    for (const [name, item] of originals) checkBytes(read(item.source), record(name, item.bytes))
  }
  const checkCopies = distributionBytes => {
    for (const [name, expected] of payload) checkBytes(read(path.join(directory, name)), record(name, expected), isGeneratedCopy(name))
    checkBytes(read(path.join(directory, DISTRIBUTION)), record(DISTRIBUTION, distributionBytes))
    const wanted = [...payload.keys(), DISTRIBUTION, INCOMPLETE].sort()
    if (JSON.stringify(listFiles(directory)) !== JSON.stringify(wanted)) throw new Error('Candidate file set changed before commit')
  }
  checkOriginals()
  plainPath(directory, true)
  noCandidateAncestor(directory, packageRoot)
  fs.mkdirSync(path.dirname(directory), { recursive: true })
  fs.mkdirSync(directory)
  const marker = path.join(directory, INCOMPLETE)
  const markerText = `INCOMPLETE standalone candidate\nbuildId=${manifest.buildId}\n`
  try {
    fs.writeFileSync(marker, markerText, { flag: 'wx' })
    for (const [name, item] of originals) {
      const destination = path.join(directory, name)
      fs.mkdirSync(path.dirname(destination), { recursive: true })
      plainPath(path.dirname(destination))
      fs.copyFileSync(item.source, destination, fs.constants.COPYFILE_EXCL)
      checkBytes(read(destination), record(name, item.bytes), isGeneratedCopy(name))
    }
    for (const [name, value] of Object.entries(GENERATED)) fs.writeFileSync(path.join(directory, name), value, { flag: 'wx' })
    const distribution = { schemaVersion: 1, buildId: manifest.buildId, runtimeAbi: 1, styleAbi: 2,
      status: 'CANDIDATE_ONLY', runtimeVerified: false, licensesComplete: false, files: rows }
    const distributionBytes = Buffer.from(JSON.stringify(distribution, null, 2) + '\n')
    fs.writeFileSync(path.join(directory, DISTRIBUTION), distributionBytes, { flag: 'wx' })
    checkOriginals()
    const result = verify(directory, manifest.buildId, true)
    if (read(marker).toString('utf8') !== markerText) throw new Error('Candidate incomplete marker changed')
    checkOriginals()
    checkCopies(distributionBytes)
    // Removing the marker is the commit point; no fallible I/O follows it.
    fs.unlinkSync(marker)
    return result
  } catch (error) {
    try { fs.appendFileSync(marker, `FAILED: ${error.message}\n`) } catch { /* preserve the original failure */ }
    throw error
  }
}

module.exports = { packageStandalone, verifyStandaloneCandidate }
