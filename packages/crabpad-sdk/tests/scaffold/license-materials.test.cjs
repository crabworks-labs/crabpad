const { testTempRoot } = require('../helpers/project-temp.cjs')
const { test, before: beforeAll, after: afterAll } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { captureCargo, writeDistribution, readDistribution } = require('../../licenses/license-materials.cjs')
const root = path.resolve(__dirname, '../../../..')
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex')

// One captured generated-material fixture per file (create + capture ≈ 3.3 s, almost all
// of it per-segment path validation). `prepared()` only references its snapshot, read-only:
// every mutation in this file lands on the per-test private cargo snapshot, third-party/
// or runtime, never on the generated directory or its inputs.
let G, Gbase
beforeAll(() => {
  fs.mkdirSync(testTempRoot(root), { recursive: true })
  Gbase = fs.mkdtempSync(path.join(testTempRoot(root), 'license-materials-shared-'))
  G = require('./helpers/generated-material-fixture.cjs').createGeneratedMaterialFixture(path.join(Gbase, 'fixture'))
  G.snapshot = G.capture()
})
afterAll(() => { if (Gbase) fs.rmSync(Gbase, { recursive: true, force: true }) })

function fixture(t) {
  const directory = fs.mkdtempSync(path.join(testTempRoot(root), 'license-materials-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  const installed = path.join(directory, 'installed')
  fs.mkdirSync(installed)
  const manifest = path.join(installed, 'Cargo.toml')
  fs.writeFileSync(manifest, '[package]\nname="test-only-fixture"\nversion="1.2.3"\n')
  const license = path.join(installed, 'LICENSE')
  const text = Buffer.from('TEST-ONLY complete fixture text; not a grant for any real package.\n')
  fs.writeFileSync(license, text)
  const runtime = path.join(directory, 'runtime.exe')
  fs.writeFileSync(runtime, 'MZ TEST-ONLY fixture; not executable')
  const pkg = { name: 'test-only-fixture', version: '1.2.3', license: '(MIT OR Apache-2.0) AND BSD-3-Clause',
    source: 'registry+https://example.invalid/test-only', manifest,
    licenseFiles: [{ path: license, bytes: text.length, sha256: digest(text), sourceRevision: 'a'.repeat(40) }] }
  const cargoDirectory = path.join(directory, 'cargo-materials')
  const source = path.join(directory, 'target/build/test-generation')
  fs.mkdirSync(source, { recursive: true })
  return { directory, installed, manifest, license, text, runtime, pkg, cargoDirectory, source, buildId: 'test-generation' }
}

function prepared(t) {
  const f = fixture(t)
  captureCargo({ packages: [f.pkg, { name: 'workspace-owner', version: '0.1.0', license: null,
    manifest: f.manifest, licenseFiles: [] }], runtime: f.runtime, directory: f.cargoDirectory })
  f.generatedDirectory = G.directory
  f.componentBytes = G.args.componentBytes
  fs.writeFileSync(path.join(f.source, 'components.tbl'), f.componentBytes)
  return f
}

test('license material snapshot preserves exact text and expressions without declaring distribution clearance', t => {
  const f = fixture(t)
  const captured = captureCargo({ packages: [f.pkg], runtime: f.runtime, directory: f.cargoDirectory })
  assert.equal(captured?.status, 'INVENTORY_NOT_DISTRIBUTION_CLEARANCE')
  assert.equal(captured.runtimeSha256, digest(fs.readFileSync(f.runtime)))
  assert.equal(captured.packages[0].license, f.pkg.license)
  const row = captured.packages[0].licenseFiles[0]
  assert.deepEqual(fs.readFileSync(path.join(f.cargoDirectory, row.path)), f.text)
  assert.equal(row.sha256, digest(f.text))
  assert.equal(JSON.stringify(captured).includes(f.installed), false, 'portable material inventories cannot retain registry paths')
})

test('author distribution merges actual npm inputs with the sealed runtime material snapshot and survives relocation', t => {
  const f = prepared(t)
  const npmManifest = { name: '@fixture/component', version: f.pkg.version, license: f.pkg.license }
  const npm = path.join(f.directory, 'node_modules/@fixture/component')
  fs.mkdirSync(npm, { recursive: true })
  fs.writeFileSync(path.join(npm, 'package.json'), JSON.stringify(npmManifest))
  fs.writeFileSync(path.join(npm, 'component.js'), 'TEST-ONLY fixture input')
  fs.copyFileSync(f.license, path.join(npm, 'LICENSE'))
  const lockfile = path.join(f.directory, 'package-lock.json')
  fs.writeFileSync(lockfile, JSON.stringify({ lockfileVersion: 3, packages: { 'node_modules/@fixture/component': { version: f.pkg.version, license: f.pkg.license,
    resolved: 'https://example.invalid/fixture/component-1.2.3.tgz', integrity: 'sha512-' + Buffer.alloc(64, 7).toString('base64') } } }))
  const metafile = path.join(f.directory, 'metafile.json')
  fs.writeFileSync(metafile, JSON.stringify({ absWorkingDir: f.directory, inputs: { 'node_modules/@fixture/component/component.js': { bytes: 23 } } }))
  const javascript = require('../../licenses/audit-scaffold-licenses.cjs').jsPackages(metafile, { lockfile })
  const inventory = writeDistribution({ ...f, javascript })
  assert.equal(inventory.status, 'INVENTORY_NOT_DISTRIBUTION_CLEARANCE')
  assert.equal(inventory.licensesComplete, false)
  assert.deepEqual(inventory.missing.map(pkg => pkg.name), ['workspace-owner'])
  assert.equal(inventory.schemaVersion, 2)
  assert.equal(inventory.packages.filter(pkg => pkg.ecosystem === 'npm').length, 5)
  assert.equal(inventory.packages.filter(pkg => pkg.ecosystem === 'cargo').length, 2)
  const bytes = readDistribution(f.source, fs.readFileSync(f.runtime), f.buildId, { componentBytes: fs.readFileSync(path.join(f.source, 'components.tbl')) })
  assert.ok(bytes.has('third-party/inventory.json'))
  assert.ok(bytes.has('third-party/NOTICES.md'))
  assert.ok([...bytes.values()].some(value => value.equals(f.text)))
  assert.equal(fs.existsSync(path.join(f.source, 'third-party/INCOMPLETE.txt')), false)
  fs.renameSync(f.source, path.join(f.directory, 'relocated'))
  assert.equal(readDistribution(path.join(f.directory, 'relocated'), fs.readFileSync(f.runtime), f.buildId, { componentBytes: fs.readFileSync(path.join(f.directory, 'relocated/components.tbl')) }).size, bytes.size)
})

for (const [name, mutate] of [
  ['changed license bytes', f => fs.appendFileSync(f.license, 'changed')],
  ['missing original text', f => fs.unlinkSync(f.license)],
  ['incorrect original hash', f => { f.pkg.licenseFiles[0].sha256 = 'b'.repeat(64) }],
]) {
  test(`runtime material capture rejects ${name} rather than making a partial green inventory`, t => {
    const f = fixture(t)
    mutate(f)
    assert.throws(() => captureCargo({ packages: [f.pkg], runtime: f.runtime, directory: f.cargoDirectory }), /license|hash|ENOENT/i)
  })
}

for (const [name, mutate] of [
  ['runtime replacement', f => fs.appendFileSync(f.runtime, 'replacement')],
  ['missing sealed text', f => {
    const inventory = JSON.parse(fs.readFileSync(path.join(f.cargoDirectory, 'inventory.json')))
    fs.unlinkSync(path.join(f.cargoDirectory, inventory.packages[0].licenseFiles[0].path))
  }],
  ['sealed text mutation', f => {
    const inventory = JSON.parse(fs.readFileSync(path.join(f.cargoDirectory, 'inventory.json')))
    fs.appendFileSync(path.join(f.cargoDirectory, inventory.packages[0].licenseFiles[0].path), 'mutation')
  }],
]) {
  test(`author license assembly rejects ${name} without borrowing another runtime or registry`, t => {
    const f = prepared(t)
    mutate(f)
    assert.throws(() => writeDistribution({ ...f, javascript: [] }), /runtime|hash|ENOENT|license/i)
  })
}

for (const name of ['third-party/inventory.json', 'third-party/NOTICES.md']) {
  test(`relocated distribution rejects missing ${name}`, t => {
    const f = prepared(t)
    writeDistribution({ ...f, javascript: [] })
    fs.unlinkSync(path.join(f.source, name))
    assert.throws(() => readDistribution(f.source, fs.readFileSync(f.runtime), f.buildId, { componentBytes: fs.readFileSync(path.join(f.source, 'components.tbl')) }), /ENOENT|notice|inventory/i)
  })
}

test('distribution verification rejects unexpected files and falsely asserted license clearance', t => {
  const f = prepared(t)
  writeDistribution({ ...f, javascript: [] })
  fs.writeFileSync(path.join(f.source, 'third-party/unlisted.txt'), 'not inventoried')
  assert.throws(() => readDistribution(f.source, fs.readFileSync(f.runtime), f.buildId, { componentBytes: fs.readFileSync(path.join(f.source, 'components.tbl')) }), /file set/i)
  fs.unlinkSync(path.join(f.source, 'third-party/unlisted.txt'))
  const file = path.join(f.source, 'third-party/inventory.json')
  const inventory = JSON.parse(fs.readFileSync(file))
  inventory.licensesComplete = true
  fs.writeFileSync(file, JSON.stringify(inventory))
  assert.throws(() => readDistribution(f.source, fs.readFileSync(f.runtime), f.buildId, { componentBytes: fs.readFileSync(path.join(f.source, 'components.tbl')) }), /clearance|certification|schema/i)
})

test('license material capture rejects an empty target graph instead of silently inventing a complete package', t => {
  const f = fixture(t)
  assert.throws(() => captureCargo({ packages: [], runtime: f.runtime, directory: f.cargoDirectory }), /empty|missing|inventory|packages/i)
})

for (const [name, mutate] of [
  ['unknown ecosystem', inventory => { inventory.packages[0].ecosystem = 'unknown' }],
  ['duplicate package identity', inventory => { inventory.packages.push(inventory.packages[0]) }],
  ['missing all packages', inventory => { inventory.packages = []; inventory.missing = [] }],
  ['invalid manifest hash', inventory => { inventory.packages[0].manifestSha256 = 'not-a-hash' }],
  ['case-conflicting file', (inventory, f) => {
    const row = inventory.files[0]
    const copy = row.path.toUpperCase()
    if (process.platform !== 'win32') {
      fs.mkdirSync(path.dirname(path.join(f.cargoDirectory, copy)), { recursive: true })
      fs.copyFileSync(path.join(f.cargoDirectory, row.path), path.join(f.cargoDirectory, copy))
    }
    inventory.files.push({ ...row, path: copy })
  }],
]) {
  test(`license material reader rejects ${name} in the portable inventory`, t => {
    const f = prepared(t)
    const file = path.join(f.cargoDirectory, 'inventory.json')
    const inventory = JSON.parse(fs.readFileSync(file))
    mutate(inventory, f)
    fs.writeFileSync(file, JSON.stringify(inventory))
    assert.throws(() => writeDistribution({ ...f, javascript: [] }), /schema|identity|duplicate|inventory|entry|ecosystem/i)
  })
}

test('license material outputs never overwrite prior snapshots or author evidence', t => {
  const f = prepared(t)
  assert.throws(() => captureCargo({ packages: [f.pkg], runtime: f.runtime, directory: f.cargoDirectory }), /exists|overwrite/i)
  writeDistribution({ ...f, javascript: [] })
  assert.throws(() => writeDistribution({ ...f, javascript: [] }), /exists|overwrite/i)
  assert.throws(() => readDistribution(f.source, fs.readFileSync(f.runtime), 'other-generation', { componentBytes: fs.readFileSync(path.join(f.source, 'components.tbl')) }), /generation|build/i)
})
