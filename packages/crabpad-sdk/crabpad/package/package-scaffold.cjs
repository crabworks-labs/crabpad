// Local preview candidate only: no build, GUI launch, publication or runtime installation.
// Run after the normal clean build: node packages/crabpad-sdk/crabpad/package/package-scaffold.cjs --out target/dist-scaffold
// Existing outputs are never removed or reused. A failed attempt keeps INCOMPLETE.txt.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync } = require('node:child_process')

const ROOT = path.resolve(__dirname, '../../../..')
const MANIFEST = 'assets.manifest.json'
const COPIES = [
  ['target/release/crabpad.exe', 'crabpad.exe'],
  ['target/bundles/ui-bundle.cjs', 'ui-bundle.cjs'],
  ['target/bundles/build-id.txt', 'build-id.txt'],
  ['assets/fonts/NotoSansSC-Regular.ttf', 'fonts/NotoSansSC-Regular.ttf'],
  ['assets/fonts/NotoSansSC-Bold.ttf', 'fonts/NotoSansSC-Bold.ttf'],
  ['assets/fonts/OFL.txt', 'fonts/OFL.txt'],
]
const INPUTS = [...COPIES.map(([file]) => file), 'target/release/crabpad-tools.exe', 'target/bundles/assets.manifest.json']
const PAYLOAD = [...COPIES.map(([, file]) => file), 'README.md', 'run-scaffold.cmd'].sort()
const LAUNCH = '@echo off\r\nsetlocal\r\nset "CRABPAD_PREVIEW_DIR=%~dp0"\r\n"%~dp0crabpad.exe" --vline-ui scaffold\r\n'
const README = `# CrabPad component preview candidate

This is a LOCAL TEST CANDIDATE, NOT a release or an independent SDK.
Run run-scaffold.cmd on an unlocked Windows desktop. It starts the existing
product binary with --vline-ui scaffold and the ui-bundle beside it.
Do not launch crabpad.exe without that argument: the default is the product app.

Included: the existing Windows executable, component preview bundle, build ID,
two approved Noto Sans SC fonts and their OFL.txt, and a checked file manifest.
Not included: product ASR assets, plugins, other bundles, or development tools.

Unverified: isolated startup on a clean machine, VCRUNTIME140/UCRT and graphics
driver availability, live desktop fidelity, startup time, working set and idle CPU.
The launcher sets CRABPAD_PREVIEW_DIR: required preview bundle/font bytes must
match that directory's manifest and are used from the validated memory snapshot,
without a development fallback. The legacy development mode remains unchanged.
This manifest is an integrity check, not an authenticity signature or proof that
the executable and JavaScript are protocol-compatible revisions.

The executable still contains product code. Full application/Rust/JavaScript
third-party license aggregation and distribution permission are NOT complete.
Do not redistribute this candidate as a finished package. No runtime library
is downloaded, installed or copied from the operating system by this tool.
`

const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex')
function resolvePath(value, base, label) {
  if (typeof value !== 'string' || !value.trim() || value.split(/[\\/]+/).includes('..')) {
    throw new Error(`Invalid ${label} path: ${value}`)
  }
  return path.resolve(base, value)
}
function inside(base, file) {
  const rel = path.relative(base, file)
  return rel !== '' && rel !== '..' && !rel.startsWith(`..${path.sep}`) && !path.isAbsolute(rel)
}
function plainPath(file, allowMissing = false) {
  const root = path.parse(file).root
  let current = root
  const parts = file.slice(root.length).split(path.sep).filter(Boolean)
  for (let i = 0; i <= parts.length; i++) {
    if (i) current = path.join(current, parts[i - 1])
    let stat
    try { stat = fs.lstatSync(current) } catch (error) {
      if (allowMissing && error.code === 'ENOENT') return
      throw new Error(`Missing required asset path ${current}: ${error.message}`)
    }
    if (stat.isSymbolicLink()) throw new Error(`Link/junction is not allowed: ${current}`)
    if (i < parts.length && !stat.isDirectory()) throw new Error(`Required parent is not a directory: ${current}`)
  }
}
function readFile(file) {
  plainPath(file)
  const stat = fs.lstatSync(file)
  if (!stat.isFile() || stat.size === 0) throw new Error(`Required nonempty asset file: ${file}`)
  const bytes = fs.readFileSync(file)
  if (!bytes.length) throw new Error(`Required nonempty asset file: ${file}`)
  return bytes
}
function record(file) {
  const bytes = readFile(file)
  return { file, size: bytes.length, sha256: digest(bytes) }
}
function unchanged(expected, actualFile = expected.file) {
  const actual = record(actualFile)
  if (expected.size !== actual.size || expected.sha256 !== actual.sha256) {
    throw new Error(`Asset changed/hash mismatch: ${actualFile} size=${actual.size} expected=${expected.size}`)
  }
}
function safeAssetPath(value) {
  if (typeof value !== 'string' || !value || value.includes('\\') || value.startsWith('/') || /[\x00-\x1f<>:"|?*]/.test(value)) return false
  return value.split('/').every(part => part && part !== '.' && part !== '..' && !/[. ]$/.test(part)
    && !/^(con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/i.test(part))
}
function validBuildId(value) {
  return typeof value === 'string' && /^[a-zA-Z0-9][a-zA-Z0-9+._-]{0,199}$/.test(value)
}
function readManifest(directory) {
  const file = path.join(directory, MANIFEST)
  let manifest
  try { manifest = JSON.parse(readFile(file).toString('utf8')) } catch (error) {
    throw new Error(`Invalid or missing manifest ${file}: ${error.message}`)
  }
  if (!manifest || !validBuildId(manifest.buildId) || typeof manifest.generatedAt !== 'string'
      || !Number.isFinite(Date.parse(manifest.generatedAt)) || !Array.isArray(manifest.assets) || !manifest.assets.length) {
    throw new Error(`Invalid manifest schema/build ID: ${file}`)
  }
  const seen = new Set(), basenames = new Set()
  for (const entry of manifest.assets) {
    if (!entry || !safeAssetPath(entry.path) || !Number.isSafeInteger(entry.size) || entry.size <= 0
        || typeof entry.sha256 !== 'string' || !/^[0-9a-f]{64}$/.test(entry.sha256)) {
      throw new Error(`Invalid manifest path/size/hash entry: ${JSON.stringify(entry)}`)
    }
    const key = entry.path.toLowerCase(), basename = path.posix.basename(key)
    if (seen.has(key) || basenames.has(basename)) throw new Error(`Duplicate manifest path/basename: ${entry.path}`)
    seen.add(key)
    basenames.add(basename)
  }
  return manifest
}
function checkBuild(directory, manifest, expected) {
  const buildId = readFile(path.join(directory, 'build-id.txt')).toString('utf8').trim()
  const banner = /^\/\*! crabpad-build-id: ([^*\r\n]+) \*\/\r?\n/.exec(readFile(path.join(directory, 'ui-bundle.cjs')).toString('utf8'))
  if (!validBuildId(buildId) || manifest.buildId !== buildId || banner?.[1] !== buildId || (expected && expected !== buildId)) {
    throw new Error(`Bundle build ID mismatch: text=${buildId} manifest=${manifest.buildId} banner=${banner?.[1]} expected=${expected || buildId}`)
  }
  return buildId
}
function checkEntry(directory, entry) {
  unchanged({ size: entry.size, sha256: entry.sha256 }, path.join(directory, entry.path))
}
function listFiles(directory, prefix = '') {
  plainPath(path.join(directory, prefix))
  const result = []
  for (const entry of fs.readdirSync(path.join(directory, prefix), { withFileTypes: true })) {
    const rel = prefix ? `${prefix}/${entry.name}` : entry.name
    if (entry.isSymbolicLink()) throw new Error(`Link/junction in candidate: ${rel}`)
    if (entry.isDirectory()) result.push(...listFiles(directory, rel))
    else if (entry.isFile()) result.push(rel)
    else throw new Error(`Unexpected candidate file type: ${rel}`)
  }
  return result.sort()
}
function verifyCandidate(directory, expectedBuildId) {
  directory = resolvePath(directory, ROOT, 'candidate')
  const manifest = readManifest(directory)
  const buildId = checkBuild(directory, manifest, expectedBuildId)
  const actualFiles = listFiles(directory)
  const manifestFiles = manifest.assets.map(entry => entry.path).sort()
  if (JSON.stringify(actualFiles) !== JSON.stringify([...PAYLOAD, MANIFEST].sort())
      || JSON.stringify(manifestFiles) !== JSON.stringify(PAYLOAD)) {
    throw new Error(`Candidate manifest/file set mismatch: actual=${JSON.stringify(actualFiles)} entries=${JSON.stringify(manifestFiles)} expected=${JSON.stringify(PAYLOAD)}`)
  }
  for (const entry of manifest.assets) checkEntry(directory, entry)
  return { buildId, files: [...manifest.assets].sort((a, b) => a.path.localeCompare(b.path)) }
}
function nativeRun(file, args, root) {
  const temporary = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target', 'tmp')
  fs.mkdirSync(temporary, { recursive: true })
  return spawnSync(file, args, {
    cwd: root, encoding: 'utf8', windowsHide: true, timeout: 120000, maxBuffer: 4 * 1024 * 1024,
    env: { ...process.env, TEMP: temporary, TMP: temporary },
  })
}
function checkedRun(run, file, args, root) {
  const result = run(file, args, root)
  const output = `${result.stdout || ''}${result.stderr || ''}`
  if (result.error || result.status !== 0) throw new Error(`${args[0]} exit=${result.status}: ${result.error?.message || ''}\n${output}`)
  return output
}
function packageScaffold(options = {}) {
  const root = resolvePath(options.root || ROOT, ROOT, 'source root')
  const target = path.join(root, 'target')
  const outDir = resolvePath(options.outDir || 'target/dist-scaffold', root, 'output')
  plainPath(root)
  plainPath(target)
  if (!inside(target, outDir) || ['release', 'bundles'].some(dir => {
    const input = path.join(target, dir)
    return outDir === input || inside(input, outDir) || inside(outDir, input)
  })) throw new Error(`Output must be a new target subdirectory without input overlap: ${outDir}`)
  plainPath(outDir, true)
  if (fs.existsSync(outDir)) throw new Error(`Output already exists; refusing overwrite: ${outDir}`)
  const inputTarget = options.root ? target : resolvePath(process.env.CARGO_TARGET_DIR || target, root, 'build target')
  const bundleRoot = options.root ? path.join(target, 'bundles')
    : resolvePath(process.env.CRABPAD_BUNDLE_DIR || path.join(inputTarget, 'bundles'), root, 'bundle input')
  const input = file => file.startsWith('target/bundles/') ? path.join(bundleRoot, file.slice('target/bundles/'.length))
    : file.startsWith('target/release/') ? path.join(inputTarget, file.slice('target/'.length)) : path.join(root, file)
  const snapshots = new Map(INPUTS.map(file => [file, record(input(file))]))
  const sourceManifest = readManifest(bundleRoot)
  const buildId = checkBuild(bundleRoot, sourceManifest)
  for (const name of ['ui-bundle.cjs', 'build-id.txt']) {
    const entry = sourceManifest.assets.find(entry => entry.path === name)
    if (!entry) throw new Error(`Required source manifest entry missing: ${name}`)
    checkEntry(bundleRoot, entry)
  }
  const run = options.run || nativeRun
  const fontLog = checkedRun(run, input('target/release/crabpad-tools.exe'), ['prepare-fonts', '--root', ROOT, root], root)
  for (const snapshot of snapshots.values()) unchanged(snapshot)
  plainPath(outDir, true)
  fs.mkdirSync(path.dirname(outDir), { recursive: true })
  try { fs.mkdirSync(outDir) } catch (error) {
    throw new Error(`Cannot claim output (already exists or unavailable): ${outDir}: ${error.message}`)
  }
  const directory = path.join(outDir, 'crabpad-scaffold')
  const marker = path.join(outDir, 'INCOMPLETE.txt')
  const markerText = `INCOMPLETE preview candidate\nbuildId=${buildId}\n`
  try {
    fs.writeFileSync(marker, markerText, { flag: 'wx' })
    fs.writeFileSync(path.join(outDir, 'prepare-fonts.log'), fontLog, { flag: 'wx' })
    fs.mkdirSync(directory)
    fs.mkdirSync(path.join(directory, 'fonts'))
    for (const [from, to] of COPIES) {
      const expected = snapshots.get(from)
      unchanged(expected)
      fs.copyFileSync(expected.file, path.join(directory, to), fs.constants.COPYFILE_EXCL)
      unchanged(expected, path.join(directory, to))
    }
    fs.writeFileSync(path.join(directory, 'run-scaffold.cmd'), LAUNCH, { flag: 'wx' })
    fs.writeFileSync(path.join(directory, 'README.md'), README, { flag: 'wx' })
    const payload = COPIES.map(([from, to]) => ({ ...snapshots.get(from), file: path.join(directory, to) }))
    payload.push(...['README.md', 'run-scaffold.cmd'].map(file => record(path.join(directory, file))))
    // Never re-trust copied bytes as a new baseline before executing the copied helper.
    for (const snapshot of [...snapshots.values(), ...payload]) unchanged(snapshot)
    const manifestLog = checkedRun(run, path.join(directory, 'crabpad.exe'), [
      '--write-manifest', directory, '--build-id', buildId, '--generated-at', new Date().toISOString(),
    ], root)
    fs.writeFileSync(path.join(outDir, 'manifest.log'), manifestLog, { flag: 'wx' })
    const verified = verifyCandidate(directory, buildId)
    for (const snapshot of [...snapshots.values(), ...payload]) unchanged(snapshot)
    const result = {
      status: 'CANDIDATE_ONLY', directory, buildId, runtimeVerified: false, licensesComplete: false,
      files: verified.files, payloadFiles: PAYLOAD.length + 1,
      payloadBytes: verified.files.reduce((sum, entry) => sum + entry.size, 0) + fs.statSync(path.join(directory, MANIFEST)).size,
      unverified: ['isolated startup without development paths', 'MSVC/UCRT and graphics runtime requirements',
        'complete redistribution licenses', 'live desktop fidelity', 'startup latency, working set and idle CPU'],
    }
    if (readFile(marker).toString('utf8') !== markerText) throw new Error('Output incomplete marker changed during packaging')
    fs.unlinkSync(marker)
    fs.writeFileSync(path.join(outDir, 'candidate-report.json'), `${JSON.stringify(result, null, 2)}\n`, { flag: 'wx' })
    return result
  } catch (error) {
    // Keep the claimed directory and its failure, rather than silently deleting evidence.
    try { fs.appendFileSync(marker, `FAILED: ${error.message}\n`) } catch { /* preserve the original failure */ }
    throw error
  }
}

module.exports = { packageScaffold, verifyCandidate }
if (require.main === module) {
  try {
    const args = process.argv.slice(2)
    if (args.length && (args.length !== 2 || args[0] !== '--out')) throw new Error('Usage: node packages/crabpad-sdk/crabpad/package/package-scaffold.cjs [--out target/new-directory]')
    const result = packageScaffold({ outDir: args[1] })
    console.log(`scaffold-package: CANDIDATE_ONLY build=${result.buildId} files=${result.payloadFiles} bytes=${result.payloadBytes} directory=${result.directory}`)
    console.log('scaffold-package: runtimeVerified=false licensesComplete=false; no GUI launched, NOT a release')
  } catch (error) {
    console.error(`scaffold-package: FAIL ${error.message}`)
    process.exitCode = 1
  }
}
