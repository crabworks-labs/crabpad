'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync } = require('node:child_process')
const { testTempRoot } = require('../helpers/project-temp.cjs')
const { createArchive, promotePackage, validateBundles, validateLicenseMetafile, PACKAGE_BUNDLES } = require('../../crabpad/package/package-app.cjs')
const { cargoPackages } = require('../../export/cargo-licenses.cjs')

const ROOT = require('../helpers/repository-root.cjs')
const BUILD_ID = 'test-build+2026-11-30T00-00-00-000Z'
const FILES = ['ui-bundle.cjs', 'app-bundle.cjs', 'chrome-bundle.cjs', 'app-full-bundle.cjs', 'vue-bundle.cjs', 'build-id.txt']
test('application license inventory follows the shipped crabpad executable Cargo graph', () => {
  const application = cargoPackages(ROOT, 'crabpad')
  const starterRuntime = cargoPackages(ROOT)
  const applicationNames = new Set(application.map(pkg => pkg.name))
  const starterNames = new Set(starterRuntime.map(pkg => pkg.name))

  for (const name of ['crabpad', 'crabpad-host', 'crabpad-tools', 'crabpad-meeting']) {
    assert.ok(applicationNames.has(name), `application Cargo graph includes ${name}`)
  }
  for (const pkg of application.filter(pkg => pkg.source?.startsWith('registry+'))) {
    assert.match(pkg.sourceEvidence?.checksum || '', /^[a-f0-9]{64}$/, `${pkg.name}@${pkg.version} must select its exact Cargo.lock checksum`)
  }
  assert.ok(!starterNames.has('crabpad'), 'SDK starter keeps its runtime-only Cargo graph')
  assert.ok(!starterNames.has('crabpad-host'), 'SDK starter does not inherit the application host graph')
})

const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex')

function bundleFixture(t) {
  const parent = testTempRoot(ROOT)
  const directory = fs.mkdtempSync(path.join(parent, 'package-app-bundles-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  const assets = FILES.map(name => {
    const bytes = Buffer.from(name === 'build-id.txt' ? `${BUILD_ID}\n` : `/*! crabpad-build-id: ${BUILD_ID} */\n${name}\n`)
    fs.writeFileSync(path.join(directory, name), bytes)
    return { path: name, size: bytes.length, sha256: digest(bytes) }
  })
  fs.writeFileSync(path.join(directory, 'assets.manifest.json'), JSON.stringify({ buildId: BUILD_ID, assets }))
  return directory
}

test('application license inputs must match the build generation and bytes of all three shipped bundles', t => {
  const directory = bundleFixture(t)
  const bundleSha256 = Object.fromEntries(PACKAGE_BUNDLES.map(name => [name, digest(fs.readFileSync(path.join(directory, name)))]))
  const metafile = { buildId: BUILD_ID, absWorkingDir: ROOT, bundleSha256, inputs: { 'actual-entry.js': { bytes: 5 } } }
  const check = value => validateLicenseMetafile(Buffer.from(JSON.stringify(value)), directory, BUILD_ID)
  assert.deepEqual(check(metafile).bundleSha256, bundleSha256)
  assert.throws(() => check({ ...metafile, buildId: 'stale' }), /metafile.*generation/i)
  assert.throws(() => check({ ...metafile, bundleSha256: { ...bundleSha256, 'app-bundle.cjs': 'a'.repeat(64) } }), /metafile.*app-bundle.cjs/i)
  assert.throws(() => check({ ...metafile, inputs: {} }), /metafile.*inputs/i)
})

test('application packaging requires every sealed bundle from one generation', t => {
  assert.equal(validateBundles(bundleFixture(t)), BUILD_ID)
})

test('application packaging rejects a missing non-primary bundle', t => {
  const directory = bundleFixture(t)
  fs.rmSync(path.join(directory, 'chrome-bundle.cjs'))
  assert.throws(() => validateBundles(directory), /incomplete|unexpected/i)
})

test('application packaging rejects altered bundle bytes even when the file remains present', t => {
  const directory = bundleFixture(t)
  fs.appendFileSync(path.join(directory, 'app-bundle.cjs'), 'tampered')
  assert.throws(() => validateBundles(directory), /does not match its manifest/)
})

test('application packaging rejects mixed bundle generations', t => {
  const directory = bundleFixture(t)
  fs.writeFileSync(path.join(directory, 'vue-bundle.cjs'), '/*! crabpad-build-id: stale */\nvue-bundle.cjs\n')
  const bytes = fs.readFileSync(path.join(directory, 'vue-bundle.cjs'))
  const manifestFile = path.join(directory, 'assets.manifest.json')
  const manifest = JSON.parse(fs.readFileSync(manifestFile, 'utf8'))
  const entry = manifest.assets.find(asset => asset.path === 'vue-bundle.cjs')
  entry.size = bytes.length
  entry.sha256 = digest(bytes)
  fs.writeFileSync(manifestFile, JSON.stringify(manifest))
  assert.throws(() => validateBundles(directory), /Mixed bundle generation/)
})

test('application ZIP uses the Windows system archiver even when PATH shadows tar.exe', t => {
  if (process.platform !== 'win32') { t.skip('Windows application archive'); return }
  const base = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'package-zip-'))
  t.after(() => fs.rmSync(base, { recursive: true, force: true }))
  const shadow = path.join(base, 'tar.exe')
  const compiled = spawnSync('rustc', ['--crate-name', 'tar_shadow', '--edition=2024', '-o', shadow, '-'], {
    input: 'fn main() { eprintln!("SHADOW_TAR_SELECTED"); std::process::exit(87); }', encoding: 'utf8', timeout: 30000, windowsHide: true,
  })
  assert.ifError(compiled.error)
  assert.equal(compiled.status, 0, compiled.stderr)
  const entry = '日志包 with spaces', directory = path.join(base, entry), archive = path.join(base, '应用包.zip')
  fs.mkdirSync(directory)
  fs.writeFileSync(path.join(directory, '日志.txt'), '真实 ZIP 内容\n')
  const pathKey = Object.keys(process.env).find(key => key.toLowerCase() === 'path') || 'PATH'
  const env = { ...process.env, [pathKey]: `${base}${path.delimiter}${process.env[pathKey] || ''}` }
  createArchive(archive, base, entry, env)
  assert.equal(fs.readFileSync(archive).subarray(0, 4).toString('hex'), '504b0304', '成品必须是真 ZIP，不能是改后缀的 tar')
  const systemTar = path.join(process.env.SystemRoot || process.env.WINDIR, 'System32', 'tar.exe')
  const extracted = spawnSync(systemTar, ['-xOf', archive, `${entry}/日志.txt`], { windowsHide: true })
  assert.equal(extracted.status, 0, extracted.stderr?.toString())
  assert.equal(extracted.stdout.toString('utf8'), '真实 ZIP 内容\n')
})

function promotionFixture(t) {
  const parent = testTempRoot(ROOT)
  const root = fs.mkdtempSync(path.join(parent, 'package-app-promotion-'))
  t.after(() => spawnSync('cmd.exe', ['/d', '/c', 'rmdir', '/s', '/q', root], { windowsHide: true }))
  const stagedRoot = path.join(root, 'staged')
  const stagedOutput = path.join(stagedRoot, 'crabpad-vline')
  const stagedArchive = path.join(stagedRoot, 'crabpad-vline.zip')
  const output = path.join(root, 'crabpad-vline')
  const archive = path.join(root, 'crabpad-vline.zip')
  fs.mkdirSync(stagedOutput, { recursive: true })
  fs.mkdirSync(output)
  fs.writeFileSync(path.join(stagedOutput, 'crabpad.exe'), 'new package')
  fs.writeFileSync(path.join(output, 'crabpad.exe'), 'old package')
  fs.writeFileSync(stagedArchive, 'new archive')
  fs.writeFileSync(archive, 'old archive')
  return { stagedOutput, stagedArchive, output, archive }
}

test('application packaging promotes only a completed directory and archive', t => {
  const f = promotionFixture(t)
  promotePackage(f.stagedOutput, f.stagedArchive, f.output, f.archive)
  assert.equal(fs.readFileSync(path.join(f.output, 'crabpad.exe'), 'utf8'), 'new package')
  assert.equal(fs.readFileSync(f.archive, 'utf8'), 'new archive')
  assert.deepEqual(fs.readdirSync(path.dirname(f.output)).sort(), ['crabpad-vline', 'crabpad-vline.zip', 'staged'].sort())
})

test('application packaging rejects invalid staged archive before replacing prior outputs', t => {
  const f = promotionFixture(t)
  fs.writeFileSync(f.stagedArchive, '')
  assert.throws(() => promotePackage(f.stagedOutput, f.stagedArchive, f.output, f.archive), /missing or invalid/)
  assert.equal(fs.readFileSync(path.join(f.output, 'crabpad.exe'), 'utf8'), 'old package')
  assert.equal(fs.readFileSync(f.archive, 'utf8'), 'old archive')
})

test('application packaging rolls back both prior outputs when final archive promotion fails', t => {
  const f = promotionFixture(t)
  let failed = false
  const rename = (from, to) => {
    if (!failed && from === f.stagedArchive && to === f.archive) {
      failed = true
      throw new Error('simulated archive promotion failure')
    }
    fs.renameSync(from, to)
  }
  assert.throws(() => promotePackage(f.stagedOutput, f.stagedArchive, f.output, f.archive, { rename }), /simulated archive promotion failure/)
  assert.equal(fs.readFileSync(path.join(f.output, 'crabpad.exe'), 'utf8'), 'old package')
  assert.equal(fs.readFileSync(f.archive, 'utf8'), 'old archive')
})

test('application packaging reports committed outputs when previous-output cleanup fails', t => {
  const f = promotionFixture(t)
  const backupOutput = `${f.output}.previous-${process.pid}`
  const remove = (target, options) => {
    if (target === backupOutput) throw Object.assign(new Error('simulated cleanup failure'), { code: 'EACCES' })
    fs.rmSync(target, options)
  }
  let failure
  try { promotePackage(f.stagedOutput, f.stagedArchive, f.output, f.archive, { remove }) }
  catch (error) { failure = error }

  assert.equal(failure?.code, 'PACKAGE_PROMOTED_CLEANUP_FAILED')
  assert.equal(failure?.committed, true)
  assert.deepEqual(failure?.pendingCleanup, [backupOutput])
  assert.equal(fs.readFileSync(path.join(f.output, 'crabpad.exe'), 'utf8'), 'new package')
  assert.equal(fs.readFileSync(f.archive, 'utf8'), 'new archive')
  assert.equal(fs.readFileSync(path.join(backupOutput, 'crabpad.exe'), 'utf8'), 'old package')
  assert.equal(fs.existsSync(`${f.archive}.previous-${process.pid}`), false)
})

test('application package carries a build-time third-party license inventory', t => {
  const { writeThirdParty } = require('../../crabpad/package/package-app.cjs')
  const { readDistribution } = require('../../licenses/license-materials.cjs')
  const base = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'third-party-'))
  t.after(() => fs.rmSync(base, { recursive: true, force: true }))
  const root = path.join(base, 'repo'), source = path.join(base, 'package'), cargoDirectory = path.join(base, 'cargo')
  fs.mkdirSync(source)
  fs.mkdirSync(path.join(root, 'ui/node_modules/@fixture/component'), { recursive: true })
  fs.writeFileSync(path.join(root, 'ui/node_modules/@fixture/component/package.json'), JSON.stringify({ name: '@fixture/component', version: '1.0.0', license: 'MIT' }))
  fs.writeFileSync(path.join(root, 'ui/node_modules/@fixture/component/LICENSE'), 'TEST-ONLY fixture license text\n')
  fs.writeFileSync(path.join(root, 'ui/node_modules/@fixture/component/index.js'), 'void 0')
  // The lockfile gives the consumed package a selected identity; without it the inventory would
  // honestly list the package as unresolved (source:null).
  fs.writeFileSync(path.join(root, 'ui/package-lock.json'), JSON.stringify({ lockfileVersion: 3, packages: { 'node_modules/@fixture/component': {
    version: '1.0.0', license: 'MIT', resolved: 'https://example.invalid/fixture/component-1.0.0.tgz',
    integrity: 'sha512-' + Buffer.alloc(64, 7).toString('base64') } } }))
  const metafile = path.join(base, 'ui-metafile.json')
  const inventoryInputs = Object.fromEntries(PACKAGE_BUNDLES.map(name => {
    const bytes = Buffer.from('fixture ' + name)
    fs.writeFileSync(path.join(source, name), bytes)
    return [name, digest(bytes)]
  }))
  fs.writeFileSync(metafile, JSON.stringify({ absWorkingDir: root, buildId: 'test-generation', bundleSha256: inventoryInputs,
    inputs: { 'ui/node_modules/@fixture/component/index.js': { bytes: 7 } } }))
  const runtime = path.join(source, 'crabpad.exe')
  fs.writeFileSync(runtime, 'MZ fixture')
  const cargo = [{ name: 'TEST-ONLY fixture-runtime', version: '0.0.0', license: null, manifest: path.join(ROOT, 'Cargo.toml'), licenseFiles: [] }]
  const call = (overrides = {}) => writeThirdParty({ source, buildId: 'test-generation', runtime, cargoDirectory, metafile, root, cargo, declaredInputs: [], ...overrides })
  // RED sample: without the bundle metafile there is no honest npm inventory, so packaging must stop.
  assert.throws(() => call({ metafile: path.join(base, 'missing.json') }), /metafile is missing/)
  const inventory = call()
  assert.equal(inventory.schemaVersion, 1)
  assert.equal(inventory.kind, 'distribution')
  assert.equal(inventory.licensesComplete, false, 'an inventory is not redistribution clearance')
  const consumed = inventory.packages.find(pkg => pkg.ecosystem === 'npm' && pkg.name === '@fixture/component')
  assert.ok(consumed && consumed.licenseFiles.length === 1, 'the consumed npm package carries its original text')
  assert.deepEqual(inventory.missing.map(pkg => pkg.name), ['TEST-ONLY fixture-runtime'], 'a runtime without a license expression stays listed as unresolved')
  for (const name of ['inventory.json', 'NOTICES.md']) assert.ok(fs.existsSync(path.join(source, 'third-party', name)), name)
  assert.ok(readDistribution(source, fs.readFileSync(runtime), 'test-generation').has('third-party/NOTICES.md'))
})
