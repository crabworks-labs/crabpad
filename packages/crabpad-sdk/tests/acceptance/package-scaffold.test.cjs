const { testTempRoot } = require('../helpers/project-temp.cjs')
const assert = require('node:assert/strict')
const test = require('node:test')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawn, spawnSync } = require('node:child_process')

const ROOT = require('../helpers/repository-root.cjs')
const SCRIPT = path.join(ROOT, 'packages/crabpad-sdk/crabpad/package/package-scaffold.cjs')
const { selectedTarget } = require('../helpers/cargo-target.cjs')
const BUILD = 'test-build+2026-11-08T00-00-00-000Z'
const INPUTS = [
  'target/release/crabpad.exe', 'target/release/crabpad-tools.exe',
  'target/bundles/ui-bundle.cjs', 'target/bundles/build-id.txt', 'target/bundles/assets.manifest.json',
  'assets/fonts/NotoSansSC-Regular.ttf', 'assets/fonts/NotoSansSC-Bold.ttf', 'assets/fonts/OFL.txt',
]
const PAYLOAD = [
  'README.md', 'build-id.txt', 'crabpad.exe', 'fonts/NotoSansSC-Bold.ttf',
  'fonts/NotoSansSC-Regular.ttf', 'fonts/OFL.txt', 'run-scaffold.cmd', 'ui-bundle.cjs',
].sort()
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex')
function api() {
  assert.ok(fs.existsSync(SCRIPT), 'Missing fail-closed preview candidate generator')
  return require(SCRIPT)
}
function manifest(root, files, buildId = BUILD) {
  return {
    buildId, generatedAt: '2026-11-08T00:00:00.000Z',
    assets: files.map(file => {
      const bytes = fs.readFileSync(path.join(root, file))
      return { path: file, size: bytes.length, sha256: hash(bytes) }
    }),
  }
}
function listFiles(root, prefix = '') {
  return fs.readdirSync(path.join(root, prefix), { withFileTypes: true }).flatMap(entry => {
    const rel = prefix ? `${prefix}/${entry.name}` : entry.name
    return entry.isDirectory() ? listFiles(root, rel) : [rel]
  }).sort()
}
function fixture() {
  fs.mkdirSync(testTempRoot(ROOT), { recursive: true })
  const root = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'scaffold-package-'))
  for (const file of INPUTS) {
    fs.mkdirSync(path.dirname(path.join(root, file)), { recursive: true })
    fs.writeFileSync(path.join(root, file), `fixture ${file}\n`)
  }
  fs.writeFileSync(path.join(root, 'target/bundles/build-id.txt'), `${BUILD}\n`)
  fs.writeFileSync(path.join(root, 'target/bundles/ui-bundle.cjs'), `/*! crabpad-build-id: ${BUILD} */\nfixture component bundle\n`)
  const sourceManifest = path.join(root, 'target/bundles/assets.manifest.json')
  const seal = () => fs.writeFileSync(sourceManifest, JSON.stringify(manifest(path.join(root, 'target/bundles'), ['build-id.txt', 'ui-bundle.cjs'])))
  seal()
  const calls = []
  // Only native helpers are substituted in tiny fixtures. Files/copies/hashes are real.
  // The final integration test below runs the actual release helpers.
  function run(file, args) {
    calls.push({ file, args })
    if (args[0] === 'prepare-fonts') return { status: 0, stdout: 'fixture font approval\n', stderr: '' }
    assert.equal(args[0], '--write-manifest')
    const dir = args[1]
    fs.writeFileSync(path.join(dir, 'assets.manifest.json'), JSON.stringify(manifest(dir, listFiles(dir), args[3])))
    return { status: 0, stdout: 'fixture manifest generated\n', stderr: '' }
  }
  return { root, outDir: path.join(root, 'target/candidate with 空格'), sourceManifest, seal, run, calls,
    cleanup: () => fs.rmSync(root, { recursive: true, force: true }) }
}
function withFixture(fn) {
  const module = api()
  const f = fixture()
  try { return fn(module, f) } finally { f.cleanup() }
}

test('scaffold package: candidate contains exact preview assets and an independently verified manifest', () => withFixture(({ packageScaffold, verifyCandidate }, f) => {
  const before = INPUTS.map(name => [name, hash(fs.readFileSync(path.join(f.root, name)))])
  const result = packageScaffold(f)
  assert.equal(result.status, 'CANDIDATE_ONLY')
  assert.equal(result.buildId, BUILD)
  assert.equal(result.runtimeVerified, false)
  assert.equal(result.licensesComplete, false)
  assert.deepEqual(listFiles(result.directory), [...PAYLOAD, 'assets.manifest.json'].sort())
  assert.equal(fs.existsSync(path.join(f.outDir, 'INCOMPLETE.txt')), false)
  assert.equal(JSON.parse(fs.readFileSync(path.join(f.outDir, 'candidate-report.json'))).status, 'CANDIDATE_ONLY')
  assert.deepEqual(verifyCandidate(result.directory, BUILD).files.map(entry => entry.path).sort(), PAYLOAD)
  const launch = fs.readFileSync(path.join(result.directory, 'run-scaffold.cmd'), 'utf8')
  assert.match(launch, /%~dp0crabpad\.exe/)
  assert.match(launch, /--vline-ui scaffold/)
  assert.match(launch, /set "CRABPAD_PREVIEW_DIR=%~dp0"/)
  assert.doesNotMatch(launch, /set "CRABPAD_BUNDLE_DIR=/)
  assert.ok(!launch.includes(f.root))
  assert.match(fs.readFileSync(path.join(result.directory, 'README.md'), 'utf8'), /NOT.*release|not.*release/i)
  assert.deepEqual(f.calls.map(call => call.args[0]), ['prepare-fonts', '--write-manifest'])
  assert.deepEqual(f.calls[0].args.slice(1), ['--root', ROOT, f.root], 'resolve the native tool from the project but validate the staged font payload')
  for (const [name, digest] of before) assert.equal(hash(fs.readFileSync(path.join(f.root, name))), digest)
}))

for (const missing of INPUTS) {
  test(`scaffold package: missing ${missing} fails before creating output`, () => withFixture(({ packageScaffold }, f) => {
    fs.unlinkSync(path.join(f.root, missing))
    assert.throws(() => packageScaffold(f), /missing|required|asset/i)
    assert.equal(fs.existsSync(f.outDir), false)
    assert.equal(f.calls.length, 0)
  }))
}

for (const kind of ['empty', 'directory', 'tampered', 'wrong-banner']) {
  test(`scaffold package: ${kind} bundle cannot become a candidate`, () => withFixture(({ packageScaffold }, f) => {
    const file = path.join(f.root, 'target/bundles/ui-bundle.cjs')
    if (kind === 'directory') { fs.unlinkSync(file); fs.mkdirSync(file) }
    else fs.writeFileSync(file, kind === 'empty' ? '' : kind === 'tampered' ? 'corrupt bundle' : '/*! crabpad-build-id: another-build */\nfixture\n')
    if (kind === 'wrong-banner') f.seal()
    assert.throws(() => packageScaffold(f), /bundle|asset|file|build/i)
    assert.equal(fs.existsSync(f.outDir), false)
  }))
}

for (const kind of ['invalid-json', 'duplicate', 'case-alias', 'traversal', 'missing-entry', 'bad-size', 'bad-hash', 'wrong-build']) {
  test(`scaffold package: ${kind} source manifest fails closed`, () => withFixture(({ packageScaffold }, f) => {
    const m = JSON.parse(fs.readFileSync(f.sourceManifest))
    if (kind === 'duplicate') m.assets.push(m.assets[0])
    if (kind === 'case-alias') m.assets.push({ ...m.assets[0], path: m.assets[0].path.toUpperCase() })
    if (kind === 'traversal') m.assets[0].path = '../build-id.txt'
    if (kind === 'missing-entry') m.assets = m.assets.slice(0, 1)
    if (kind === 'bad-size') m.assets[0].size = -1
    if (kind === 'bad-hash') m.assets[0].sha256 = '0'.repeat(64)
    if (kind === 'wrong-build') m.buildId = 'another-build'
    fs.writeFileSync(f.sourceManifest, kind === 'invalid-json' ? '{' : JSON.stringify(m))
    assert.throws(() => packageScaffold(f), /manifest|build|path|entry|hash|size|duplicate/i)
    assert.equal(fs.existsSync(f.outDir), false)
  }))
}

test('scaffold package: failed font approval cannot leave an output directory', () => withFixture(({ packageScaffold }, f) => {
  assert.throws(() => packageScaffold({ ...f, run: () => ({ status: 1, stdout: 'font hash FAIL', stderr: 'fixture failure' }) }), /prepare-fonts|font.*FAIL|exit=1/i)
  assert.equal(fs.existsSync(f.outDir), false)
}))

test('scaffold package: source drift during native preflight is refused', () => withFixture(({ packageScaffold }, f) => {
  const run = (file, args) => {
    const result = f.run(file, args)
    if (args[0] === 'prepare-fonts') fs.appendFileSync(path.join(f.root, 'target/bundles/ui-bundle.cjs'), 'changed')
    return result
  }
  assert.throws(() => packageScaffold({ ...f, run }), /changed|drift|hash|size/i)
  assert.equal(fs.existsSync(f.outDir), false)
}))

for (const asset of ['crabpad.exe', 'ui-bundle.cjs', 'fonts/NotoSansSC-Regular.ttf', 'fonts/NotoSansSC-Bold.ttf']) {
  test(`scaffold package: changed copied ${asset} is rejected before executing the manifest helper`, t => withFixture(({ packageScaffold }, f) => {
    const copy = fs.copyFileSync
    const directory = path.join(f.outDir, 'crabpad-scaffold')
    t.mock.method(fs, 'copyFileSync', (from, to, flags) => {
      copy(from, to, flags)
      if (to === path.join(directory, 'fonts/OFL.txt')) fs.appendFileSync(path.join(directory, asset), 'changed after copy')
    })
    assert.throws(() => packageScaffold(f), /changed|hash|size/i)
    assert.deepEqual(f.calls.map(call => call.args[0]), ['prepare-fonts'], 'modified payload must never reach the executable helper')
    assert.equal(fs.existsSync(path.join(f.outDir, 'INCOMPLETE.txt')), true)
    assert.equal(fs.existsSync(path.join(f.outDir, 'candidate-report.json')), false)
  }))
}

test('scaffold package: existing output is preserved without executing helpers', () => withFixture(({ packageScaffold }, f) => {
  fs.mkdirSync(f.outDir)
  fs.writeFileSync(path.join(f.outDir, 'keep.txt'), 'original evidence')
  assert.throws(() => packageScaffold(f), /exist|overwrite/i)
  assert.equal(fs.readFileSync(path.join(f.outDir, 'keep.txt'), 'utf8'), 'original evidence')
  assert.equal(f.calls.length, 0)
}))

for (const dest of ['outside', 'target', 'target/release/child', 'target/bundles/child', 'target/../outside']) {
  test(`scaffold package: output ${dest} cannot escape or overlap inputs`, () => withFixture(({ packageScaffold }, f) => {
    assert.throws(() => packageScaffold({ ...f, outDir: path.join(f.root, dest), ...(dest.includes('..') ? { outDir: `${f.root}/target/../outside` } : {}) }), /target|output|overlap|path/i)
    assert.equal(f.calls.length, 0)
  }))
}

function removeLink(link) {
  if (process.platform === 'win32') {
    const r = spawnSync('cmd.exe', ['/d', '/c', 'rmdir', link], { encoding: 'utf8' })
    assert.equal(r.status, 0, `${r.stdout}${r.stderr}`)
  } else fs.unlinkSync(link)
}
for (const side of ['source', 'output']) {
  // Mainstream path policy: a linked source directory is dereferenced (its real files are copied)
  // and a linked output parent is written through; only linked leaves/entries inside a tree are refused.
  test(`scaffold package: ${side} directory links are followed (dereferenced copies)`, () => withFixture(({ packageScaffold }, f) => {
    const real = path.join(f.root, 'real')
    fs.mkdirSync(real)
    const link = side === 'source' ? path.join(f.root, 'assets/fonts') : path.join(f.root, 'target/linked')
    if (side === 'source') {
      for (const name of fs.readdirSync(link)) fs.renameSync(path.join(link, name), path.join(real, name))
      fs.rmdirSync(link)
    }
    fs.symlinkSync(real, link, process.platform === 'win32' ? 'junction' : 'dir')
    try {
      const outDir = side === 'output' ? path.join(link, 'candidate') : f.outDir
      packageScaffold({ ...f, outDir })
      assert.ok(fs.existsSync(path.join(outDir, 'crabpad-scaffold', 'crabpad.exe')), 'the candidate landed through the link')
    } finally { removeLink(link) }
  }))
}

for (const fault of ['helper-exit', 'missing-manifest', 'wrong-hash', 'extra-file']) {
  test(`scaffold package: ${fault} after claim retains incomplete evidence and refuses reuse`, () => withFixture(({ packageScaffold }, f) => {
    const run = (file, args) => {
      if (args[0] !== '--write-manifest') return f.run(file, args)
      if (fault === 'helper-exit') return { status: 9, stdout: '', stderr: 'writer failed' }
      if (fault === 'missing-manifest') return { status: 0, stdout: '', stderr: '' }
      const result = f.run(file, args)
      if (fault === 'wrong-hash') fs.appendFileSync(path.join(args[1], 'ui-bundle.cjs'), 'changed')
      if (fault === 'extra-file') fs.writeFileSync(path.join(args[1], 'unexpected.txt'), 'extra')
      return result
    }
    assert.throws(() => packageScaffold({ ...f, run }), /manifest|writer|hash|size|unexpected|set|exit/i)
    assert.equal(fs.existsSync(path.join(f.outDir, 'INCOMPLETE.txt')), true)
    assert.equal(fs.existsSync(path.join(f.outDir, 'candidate-report.json')), false)
    assert.throws(() => packageScaffold(f), /exist|overwrite/i)
  }))
}

test('scaffold package: real release helpers produce one candidate under concurrent claims', async t => {
  const { verifyCandidate } = api()
  const parent = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'scaffold-package-real-'))
  t.after(() => fs.rmSync(parent, { recursive: true, force: true }))
  for (const file of INPUTS) {
    const source = file.startsWith('target/')
      ? path.join(selectedTarget(), file.slice('target/'.length))
      : path.join(ROOT, file)
    const destination = path.join(parent, file)
    fs.mkdirSync(path.dirname(destination), { recursive: true })
    fs.copyFileSync(source, destination)
  }
  const out = path.join('target', '候选 directory')
  const childSource = "const { packageScaffold } = require(process.argv[3]); const result = packageScaffold({ root: process.argv[1], outDir: process.argv[2] }); console.log(result.status + ' ' + result.buildId);"
  const temporary = testTempRoot(ROOT)
  const run = () => new Promise((resolve, reject) => {
    const child = spawn(process.execPath, ['-e', childSource, parent, out, SCRIPT], {
      cwd: parent, windowsHide: true, env: { ...process.env, TEMP: temporary, TMP: temporary },
    })
    let stdout = '', stderr = ''
    child.stdout.on('data', chunk => { stdout += chunk })
    child.stderr.on('data', chunk => { stderr += chunk })
    child.on('error', reject)
    child.on('close', status => resolve({ status, stdout, stderr }))
  })
  const results = await Promise.all([run(), run()])
  fs.writeFileSync(path.join(parent, 'runs.json'), JSON.stringify(results, null, 2))
  assert.equal(results.filter(r => r.status === 0).length, 1, JSON.stringify(results))
  assert.equal(results.filter(r => r.status !== 0).length, 1, JSON.stringify(results))
  assert.match(results.find(r => r.status !== 0).stderr, /exist|overwrite|claim/i)
  const report = JSON.parse(fs.readFileSync(path.join(parent, out, 'candidate-report.json')))
  assert.equal(report.status, 'CANDIDATE_ONLY')
  assert.equal(report.runtimeVerified, false)
  const verified = verifyCandidate(path.join(parent, out, 'crabpad-scaffold'), report.buildId)
  assert.deepEqual(verified.files.map(entry => entry.path).sort(), PAYLOAD)
  t.diagnostic('Real native font approval + manifest + concurrent claim: ' + parent + '; no GUI launched')
})
