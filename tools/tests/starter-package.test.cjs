const { testTempRoot } = require('./helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { createScaffold } = require('../create-scaffold.cjs')
const root = path.resolve(__dirname, '../..')

test('standalone package excludes build-only files and seals its executable and launcher', t => {
  const parent = fs.mkdtempSync(path.join(testTempRoot(root), 'starter-package-'))
  const project = path.join(parent, '独立 目录包')
  createScaffold(project)
  const result = spawnSync(process.execPath, [path.join(project, 'native/cli.cjs'), 'package'], {
    cwd: path.dirname(root), encoding: 'utf8', timeout: 180000,
    env: { ...process.env, CRABPAD_NODE_MODULES: path.join(root, 'ui/node_modules') },
  })
  fs.writeFileSync(path.join(parent, 'package.log'), `${result.stdout || ''}${result.stderr || ''}`)
  assert.ifError(result.error)
  assert.equal(result.status, 0, result.stderr || result.stdout)
  const generation = fs.readFileSync(path.join(project, 'target/current.txt'), 'utf8').trim()
  const directory = path.join(project, 'target/package', generation)
  const unexpected = ['entry.js', 'author.css', 'dev.json'].filter(name => fs.existsSync(path.join(directory, name)))
  const missing = ['distribution.manifest.json', 'run.cmd', 'README.md', 'CANDIDATE_ONLY.txt', 'crabpad-native.exe'].filter(name => !fs.existsSync(path.join(directory, name)))
  t.diagnostic(`Standalone package evidence=${parent}; unexpected=${JSON.stringify(unexpected)} missing=${JSON.stringify(missing)}`)
  assert.deepEqual({ unexpected, missing }, { unexpected: [], missing: [] }, 'package must contain only runtime resources and a complete distribution inventory')
  const manifest = JSON.parse(fs.readFileSync(path.join(directory, 'distribution.manifest.json'), 'utf8'))
  assert.equal(manifest.status, 'CANDIDATE_ONLY')
  assert.equal(manifest.runtimeVerified, false)
  assert.equal(manifest.licensesComplete, false)
  for (const file of ['crabpad-native.exe', 'assets.manifest.json', 'run.cmd', 'README.md', 'CANDIDATE_ONLY.txt']) {
    assert.ok(manifest.files.some(entry => entry.path === file), `distribution inventory must cover ${file}`)
  }
  for (const file of ['third-party/inventory.json', 'third-party/NOTICES.md']) {
    assert.ok(fs.existsSync(path.join(directory, file)), `standalone candidate must carry complete inventoried original materials: ${file}`)
    assert.ok(manifest.files.some(entry => entry.path === file), `distribution inventory must cover ${file}`)
  }
  const licenses = JSON.parse(fs.readFileSync(path.join(directory, 'third-party/inventory.json')))
  assert.equal(licenses.schemaVersion, 2)
  assert.equal(licenses.status, 'INVENTORY_NOT_DISTRIBUTION_CLEARANCE')
  assert.equal(licenses.generatedComponents.componentPath, 'components.tbl')
  for (const name of ['naive-ui', 'vueuc', 'css-render', '@css-render/plugin-bem']) {
    assert.equal(licenses.packages.filter(pkg => pkg.ecosystem === 'npm' && pkg.name === name).length, 1, 'generated contributors stay merged with actual npm identities')
  }
  assert.equal(licenses.buildId, generation)
  assert.ok(licenses.packages.some(pkg => pkg.ecosystem === 'npm' && pkg.name === '@vue/runtime-core'))
  assert.equal(licenses.packages.some(pkg => pkg.ecosystem === 'npm' && pkg.name === '@vue/runtime-dom'), false)
  assert.ok(licenses.packages.some(pkg => pkg.ecosystem === 'cargo' && pkg.name === 'crabpad-runtime'))
  assert.ok(licenses.packages.filter(pkg => pkg.ecosystem === 'cargo').every(pkg => !('manifest' in pkg) && !('directory' in pkg)))
  const { verifyStandaloneCandidate } = require('../lib/scaffold-package.cjs')
  const verified = verifyStandaloneCandidate(directory, generation)
  assert.equal(verified.status, 'CANDIDATE_ONLY')
  const check = spawnSync(path.join(directory, 'crabpad-native.exe'), ['--root', directory, '--check'], {
    cwd: parent, encoding: 'utf8', timeout: 120000,
  })
  assert.ifError(check.error)
  assert.equal(check.status, 0, check.stderr || check.stdout)
})

const crypto = require('node:crypto')
const { packageStandalone, verifyStandaloneCandidate } = require('../lib/scaffold-package.cjs')
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex')
function fixture(t) {
  const projectRoot = fs.mkdtempSync(path.join(testTempRoot(root), 'package-contract-'))
  const source = path.join(projectRoot, 'target/build/test-generation')
  const runtime = path.join(projectRoot, 'native/crabpad-native.exe')
  const generated = require('../../backend/tools/tests/helpers/generated-material-fixture.cjs').createGeneratedMaterialFixture(path.join(projectRoot, 'generated-fixture'))
  generated.capture()
  fs.mkdirSync(path.join(source, 'fonts'), { recursive: true })
  fs.mkdirSync(path.dirname(runtime), { recursive: true })
  const data = {
    'app.cjs': '/*! crabpad-build-id: test-generation */\nvoid 0;',
    'author.tbl': '', 'components.tbl': generated.args.componentBytes, 'build-id.txt': 'test-generation\n',
    'native.config.json': '{"width":640,"height":480}',
    'fonts/NotoSansSC-Regular.ttf': 'fixture-font-regular',
    'fonts/NotoSansSC-Bold.ttf': 'fixture-font-bold', 'fonts/OFL.txt': 'fixture notice',
  }
  const assets = Object.entries(data).map(([name, value]) => {
    fs.writeFileSync(path.join(source, name), value)
    return { path: name, size: Buffer.byteLength(value), sha256: digest(value) }
  })
  fs.writeFileSync(path.join(source, 'assets.manifest.json'), JSON.stringify({ buildId:'test-generation', runtimeAbi:1, styleAbi:2, assets }))
  fs.writeFileSync(path.join(source, 'entry.js'), 'BUILD ONLY source /author/private/path')
  fs.writeFileSync(path.join(source, 'author.css'), 'BUILD ONLY')
  fs.writeFileSync(runtime, 'MZ fixture runtime; not executable')
  const { captureCargo, writeDistribution } = require('../lib/license-materials.cjs')
  const cargoDirectory = path.join(projectRoot, 'native/cargo-licenses')
  captureCargo({ packages: [{ name: 'TEST-ONLY fixture-runtime', version: '0.0.0', license: null,
    manifest: path.join(root, 'Cargo.toml'), licenseFiles: [] }], runtime, directory: cargoDirectory })
  writeDistribution({ source, runtime, cargoDirectory, buildId: 'test-generation', javascript: [],
    generatedDirectory: generated.directory, componentBytes: generated.args.componentBytes })
  t.after(() => fs.rmSync(projectRoot, { recursive: true, force: true }))
  return { projectRoot, source, runtime, outDir:path.join(projectRoot, 'target/package/candidate'),
    generatedDirectory: generated.directory, componentBytes: generated.args.componentBytes }
}

test('candidate finalizer copies only declared resources, accepts empty author styles with bound generated components and verifies after relocation', t => {
  const f = fixture(t)
  const result = packageStandalone(f)
  assert.equal(result.runtimeVerified, false)
  assert.equal(result.licensesComplete, false)
  assert.equal(fs.existsSync(path.join(f.outDir, 'entry.js')), false)
  assert.equal(fs.existsSync(path.join(f.outDir, 'INCOMPLETE.txt')), false)
  assert.deepEqual(fs.readFileSync(path.join(f.outDir, 'assets.manifest.json')), fs.readFileSync(path.join(f.source, 'assets.manifest.json')))
  const moved = path.join(f.projectRoot, 'relocated package')
  fs.renameSync(f.outDir, moved)
  assert.equal(verifyStandaloneCandidate(moved).buildId, 'test-generation')
  assert.match(fs.readFileSync(path.join(moved, 'run.cmd'), 'utf8'), /%~dp0crabpad-native\.exe/)
  assert.ok(!fs.readFileSync(path.join(moved, 'README.md'), 'utf8').includes(f.projectRoot))
})

for (const file of ['crabpad-native.exe', 'app.cjs', 'assets.manifest.json', 'run.cmd', 'README.md']) {
  test(`candidate verification rejects corrupted ${file}`, t => {
    const f = fixture(t)
    packageStandalone(f)
    fs.appendFileSync(path.join(f.outDir, file), 'corrupt')
    assert.throws(() => verifyStandaloneCandidate(f.outDir), /hash mismatch/i)
  })
}

test('candidate verification rejects missing and unexpected files', t => {
  const f = fixture(t)
  packageStandalone(f)
  fs.writeFileSync(path.join(f.outDir, 'extra.txt'), 'unexpected')
  assert.throws(() => verifyStandaloneCandidate(f.outDir), /file set mismatch/)
  fs.unlinkSync(path.join(f.outDir, 'extra.txt'))
  fs.unlinkSync(path.join(f.outDir, 'crabpad-native.exe'))
  assert.throws(() => verifyStandaloneCandidate(f.outDir), /file set mismatch/)
})

test('candidate refuses nested output without changing an existing package', t => {
  const f = fixture(t)
  packageStandalone(f)
  const snapshot = directory => Object.fromEntries(fs.readdirSync(directory, { recursive: true, withFileTypes: true })
    .filter(entry => entry.isFile()).map(entry => {
      const file = path.join(entry.parentPath, entry.name)
      return [path.relative(directory, file), digest(fs.readFileSync(file))]
    }))
  const before = snapshot(f.outDir)
  assert.throws(() => packageStandalone({ ...f, outDir: path.join(f.outDir, 'nested') }), /existing candidate|nested candidate/i)
  assert.deepEqual(snapshot(f.outDir), before, 'a rejected nested output must not corrupt an older candidate')
  assert.equal(verifyStandaloneCandidate(f.outDir).buildId, 'test-generation')
})

test('candidate completion has no fallible verification after removing its incomplete marker', t => {
  const f = fixture(t)
  const marker = path.join(f.outDir, 'INCOMPLETE.txt')
  const unlink = fs.unlinkSync, read = fs.readFileSync, append = fs.appendFileSync
  let committed = false, readsAfterCommit = 0
  t.mock.method(fs, 'unlinkSync', file => {
    unlink(file)
    if (file === marker) committed = true
  })
  t.mock.method(fs, 'readFileSync', (file, ...args) => {
    if (committed) {
      readsAfterCommit++
      throw new Error('late verification read failed after commit')
    }
    return read(file, ...args)
  })
  t.mock.method(fs, 'appendFileSync', (file, ...args) => {
    if (committed && file === marker) throw new Error('cannot recreate incomplete marker after commit')
    return append(file, ...args)
  })
  assert.doesNotThrow(() => packageStandalone(f), 'all verification must finish while the incomplete marker still exists')
  assert.equal(committed, true)
  assert.equal(readsAfterCommit, 0)
  t.mock.restoreAll()
  assert.equal(verifyStandaloneCandidate(f.outDir).buildId, 'test-generation')
})

test('candidate launcher preserves exclamation marks with inherited delayed expansion', { skip: process.platform !== 'win32' }, t => {
  const f = fixture(t)
  const selected = path.resolve(process.env.CARGO_TARGET_DIR || path.join(root, 'target'))
  fs.copyFileSync(path.join(selected, 'release/crabpad-native.exe'), f.runtime)
  const { captureCargo, writeDistribution } = require('../lib/license-materials.cjs')
  const cargoDirectory = path.join(f.projectRoot, 'native/replaced-runtime-licenses')
  captureCargo({ packages: [{ name: 'TEST-ONLY fixture-runtime', version: '0.0.0', license: null,
    manifest: path.join(root, 'Cargo.toml'), licenseFiles: [] }], runtime: f.runtime, directory: cargoDirectory })
  fs.rmSync(path.join(f.source, 'third-party'), { recursive: true })
  writeDistribution({ source: f.source, runtime: f.runtime, cargoDirectory, buildId: 'test-generation', javascript: [],
    generatedDirectory: f.generatedDirectory, componentBytes: f.componentBytes })
  f.outDir = path.join(f.projectRoot, 'target/package/with!literal!marks')
  packageStandalone(f)
  // A missing resource fails before any window/GPU is created. The launcher must
  // reach the same executable and pass the same root, not start a GUI in this test.
  fs.unlinkSync(path.join(f.outDir, 'app.cjs'))
  const options = { cwd: f.outDir, windowsHide: true, encoding: 'utf8', timeout: 120000 }
  const direct = spawnSync(path.join(f.outDir, 'crabpad-native.exe'), ['--root', f.outDir], options)
  assert.ifError(direct.error)
  assert.notEqual(direct.status, 0)
  assert.match(`${direct.stdout}${direct.stderr}`, /native: FAIL/)
  const command = spawnSync(process.env.ComSpec || 'cmd.exe', ['/d', '/v:on', '/c', 'run.cmd'], options)
  assert.ifError(command.error)
  assert.equal(command.status, direct.status, `${command.stdout}${command.stderr}`)
  assert.match(`${command.stdout}${command.stderr}`, /native: FAIL/)
  assert.ok(`${command.stdout}${command.stderr}`.includes('with!literal!marks'), 'the literal root must reach the native asset error')
})

for (const marker of ['INCOMPLETE.txt', 'distribution.manifest.json']) {
  test(`candidate refuses an existing ${marker} ancestor before claiming output`, t => {
    const f = fixture(t)
    fs.mkdirSync(f.outDir, { recursive: true })
    fs.writeFileSync(path.join(f.outDir, marker), 'previous attempt')
    assert.throws(() => packageStandalone({ ...f, outDir: path.join(f.outDir, 'deeper/output') }), /existing candidate|nested candidate/i)
    assert.deepEqual(fs.readdirSync(f.outDir), [marker])
  })
}

test('candidate accepts a nested fresh grouping directory that is not a candidate', t => {
  const f = fixture(t)
  f.outDir = path.join(f.projectRoot, 'target/package/group/new')
  assert.equal(packageStandalone(f).buildId, 'test-generation')
  assert.equal(verifyStandaloneCandidate(f.outDir).buildId, 'test-generation')
})

test('candidate keeps the original marker when final source verification and failure annotation both fail', t => {
  const f = fixture(t)
  const read = fs.readFileSync, append = fs.appendFileSync
  const marker = path.join(f.outDir, 'INCOMPLETE.txt')
  let finalCheck = false
  t.mock.method(fs, 'readFileSync', (file, ...args) => {
    const bytes = read(file, ...args)
    if (file === marker) {
      finalCheck = true
      append(f.runtime, 'late source mutation after candidate verification')
    }
    return bytes
  })
  t.mock.method(fs, 'appendFileSync', (file, ...args) => {
    if (file === marker) throw new Error('failure annotation denied')
    return append(file, ...args)
  })
  assert.throws(() => packageStandalone(f), /hash mismatch/)
  assert.equal(finalCheck, true, 'mutation must occur during the final commit checks')
  assert.equal(fs.existsSync(marker), true, 'the original marker must survive without recreation')
  t.mock.restoreAll()
  assert.match(fs.readFileSync(marker, 'utf8'), /^INCOMPLETE standalone candidate/)
  assert.throws(() => verifyStandaloneCandidate(f.outDir), /file set mismatch/)
})

test('candidate keeps its incomplete marker if the commit unlink is denied', t => {
  const f = fixture(t), unlink = fs.unlinkSync
  const marker = path.join(f.outDir, 'INCOMPLETE.txt')
  t.mock.method(fs, 'unlinkSync', file => {
    if (file === marker) throw new Error('commit unlink denied')
    return unlink(file)
  })
  assert.throws(() => packageStandalone(f), /commit unlink denied/)
  assert.match(fs.readFileSync(marker, 'utf8'), /FAILED: commit unlink denied/)
  assert.throws(() => verifyStandaloneCandidate(f.outDir), /file set mismatch/)
})

test('candidate refuses existing output and outputs outside its package directory', t => {
  const f = fixture(t)
  packageStandalone(f)
  assert.throws(() => packageStandalone(f), /already exists/i)
  for (const outDir of [f.source, path.join(f.projectRoot,'outside'), path.join(f.projectRoot,'target/package/../escape')]) {
    assert.throws(() => packageStandalone({ ...f, outDir }), /Invalid|fresh target\/package/)
  }
})

for (const bad of ['../escape', 'Fonts/OFL.txt', 'entry.js', 'fonts/NUL.txt', 'fonts/../OFL.txt']) {
  test(`candidate rejects unsafe, duplicate or build-only manifest entry ${bad}`, t => {
    const f = fixture(t)
    const file = path.join(f.source, 'assets.manifest.json')
    const manifest = JSON.parse(fs.readFileSync(file, 'utf8'))
    manifest.assets.push({ path:bad, size:0, sha256:digest('') })
    fs.writeFileSync(file, JSON.stringify(manifest))
    assert.throws(() => packageStandalone(f), /Invalid|duplicate|Reserved/)
    assert.equal(fs.existsSync(f.outDir), false, 'invalid source rejected before output claim')
  })
}

test('candidate refuses invalid ABI and mismatched generation before writing', t => {
  for (const key of ['runtimeAbi','styleAbi','buildId']) {
    const f = fixture(t), file = path.join(f.source, 'assets.manifest.json')
    const manifest = JSON.parse(fs.readFileSync(file, 'utf8'))
    manifest[key] = key === 'buildId' ? 'other-generation' : 99
    fs.writeFileSync(file, JSON.stringify(manifest))
    assert.throws(() => packageStandalone(f), /ABI|generation mismatch/)
    assert.equal(fs.existsSync(f.outDir), false)
  }
})

for (const name of ['third-party/inventory.json', 'third-party/NOTICES.md']) {
  test(`candidate refuses missing ${name} before claiming output`, t => {
    const f = fixture(t)
    fs.unlinkSync(path.join(f.source, name))
    assert.throws(() => packageStandalone(f), /ENOENT|license|inventory/i)
    assert.equal(fs.existsSync(f.outDir), false)
  })
}

test('candidate detects copied runtime corruption and retains incomplete output', t => {
  const f = fixture(t), copy = fs.copyFileSync
  t.mock.method(fs, 'copyFileSync', (from, to, flags) => {
    copy(from, to, flags)
    if (to === path.join(f.outDir, 'crabpad-native.exe')) fs.appendFileSync(to, 'tampered copy')
  })
  assert.throws(() => packageStandalone(f), /hash mismatch/)
  assert.match(fs.readFileSync(path.join(f.outDir, 'INCOMPLETE.txt'), 'utf8'), /FAILED/)
  assert.throws(() => verifyStandaloneCandidate(f.outDir))
})

test('candidate detects source changes after its snapshot instead of resealing them', t => {
  const f = fixture(t), copy = fs.copyFileSync
  t.mock.method(fs, 'copyFileSync', (from, to, flags) => {
    copy(from, to, flags)
    if (from === f.runtime) fs.appendFileSync(from, 'late source change')
  })
  assert.throws(() => packageStandalone(f), /hash mismatch/)
  assert.ok(fs.existsSync(path.join(f.outDir, 'INCOMPLETE.txt')))
})

test('candidate keeps partial copy failure and never reports a complete package', t => {
  const f = fixture(t), copy = fs.copyFileSync
  t.mock.method(fs, 'copyFileSync', (from, to, flags) => {
    if (to.endsWith('components.tbl')) throw new Error('simulated disk write failure')
    copy(from, to, flags)
  })
  assert.throws(() => packageStandalone(f), /simulated disk write failure/)
  assert.match(fs.readFileSync(path.join(f.outDir, 'INCOMPLETE.txt'), 'utf8'), /FAILED/)
})

test('candidate refuses junction resources and linked output parents', t => {
  const f = fixture(t), fonts = path.join(f.source, 'fonts'), saved = path.join(f.projectRoot, 'real-fonts')
  fs.renameSync(fonts, saved)
  fs.symlinkSync(saved, fonts, 'junction')
  t.after(() => { if (fs.existsSync(fonts) && fs.lstatSync(fonts).isSymbolicLink()) fs.unlinkSync(fonts) })
  assert.throws(() => packageStandalone(f), /Link\/junction/)
  fs.unlinkSync(fonts)
  fs.renameSync(saved, fonts)
  const packageDir = path.join(f.projectRoot, 'target/package')
  const external = path.join(f.projectRoot, 'external')
  fs.mkdirSync(external)
  fs.symlinkSync(external, packageDir, 'junction')
  t.after(() => { if (fs.existsSync(packageDir) && fs.lstatSync(packageDir).isSymbolicLink()) fs.unlinkSync(packageDir) })
  assert.throws(() => packageStandalone(f), /Link\/junction/)
  assert.deepEqual(fs.readdirSync(external), [])
})
