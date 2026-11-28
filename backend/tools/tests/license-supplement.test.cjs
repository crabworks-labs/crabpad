const { testTempRoot } = require('../../../tools/tests/helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { supplement } = require('../lib/license-supplement.cjs')
const root = path.resolve(__dirname, '../../..')
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex')

function fixture(t) {
  const directory = fs.mkdtempSync(path.join(testTempRoot(root), 'license-supplement-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  const installed = path.join(directory, 'installed')
  const licenses = path.join(directory, 'licenses')
  fs.mkdirSync(installed)
  fs.mkdirSync(licenses)
  const manifest = path.join(installed, 'Cargo.toml')
  fs.writeFileSync(manifest, '[package]\nname="fixture"\nversion="1.2.3"\n')
  fs.writeFileSync(path.join(installed, '.cargo_vcs_info.json'), JSON.stringify({ git: { sha1: 'a'.repeat(40) }, path_in_vcs: 'fixture' }))
  const file = path.join(licenses, 'LICENSE.txt')
  fs.writeFileSync(file, 'TEST-ONLY license text, not a real grant.\n')
  const entry = { ecosystem: 'cargo', name: 'fixture', version: '1.2.3', expression: 'MIT OR Apache-2.0',
    manifestSha256: digest(fs.readFileSync(manifest)), revision: 'a'.repeat(40), files: [{ path: 'LICENSE.txt',
      size: fs.statSync(file).size, sha256: digest(fs.readFileSync(file)),
      source: `https://raw.githubusercontent.com/example/fixture/${'a'.repeat(40)}/LICENSE` }] }
  const index = path.join(licenses, 'sources.json')
  fs.writeFileSync(index, JSON.stringify({ schemaVersion: 1, packages: [entry] }))
  return { directory, installed, file, manifest, index, entry,
    package: { name: 'fixture', version: '1.2.3', license: 'MIT OR Apache-2.0', manifest, licenseFiles: [] } }
}

test('supplemental licenses require exact version, installed manifest, source revision and immutable original bytes', t => {
  const f = fixture(t)
  const result = supplement(f.package, 'cargo', f.index)
  assert.equal(result.license, 'MIT OR Apache-2.0')
  assert.equal(result.licenseFiles.length, 1)
  assert.equal(result.licenseFiles[0].sourceRevision, 'a'.repeat(40))
  assert.equal(result.licenseFiles[0].sha256, digest(fs.readFileSync(f.file)))
  assert.equal(f.package.licenseFiles.length, 0, 'the supplement does not rewrite the dependency installation')
  assert.equal(supplement({ ...f.package, version: '1.2.4' }, 'cargo', f.index).licenseFiles.length, 0)
})

for (const [name, mutate] of [
  ['manifest mutation', f => fs.appendFileSync(f.manifest, '# changed\n')],
  ['license tamper', f => fs.appendFileSync(f.file, 'changed\n')],
  ['different source revision', f => fs.writeFileSync(path.join(f.installed, '.cargo_vcs_info.json'), JSON.stringify({ git: { sha1: 'b'.repeat(40) } }))],
  ['license expression substitution', f => { f.entry.expression = 'MIT'; fs.writeFileSync(f.index, JSON.stringify({ schemaVersion: 1, packages: [f.entry] })) }],
  ['traversal license path', f => { f.entry.files[0].path = '../outside.txt'; fs.writeFileSync(f.index, JSON.stringify({ schemaVersion: 1, packages: [f.entry] })) }],
]) {
  test(`supplemental licenses reject ${name} without claiming clearance`, t => {
    const f = fixture(t)
    mutate(f)
    assert.throws(() => supplement(f.package, 'cargo', f.index), /manifest|hash|revision|expression|path|license/i)
  })
}

function npmFixture(t) {
  const f = fixture(t)
  const manifest = path.join(f.installed, 'package.json')
  const entry = { ...f.entry, ecosystem: 'npm', name: '@fixture/library' }
  fs.writeFileSync(manifest, JSON.stringify({ name: entry.name, version: entry.version, license: entry.expression }))
  entry.manifestSha256 = digest(fs.readFileSync(manifest))
  const release = { name: entry.name, version: entry.version, license: entry.expression, gitHead: entry.revision,
    dist: { integrity: `sha512-${Buffer.from('test-only-integrity').toString('base64')}` } }
  const releaseFile = path.join(path.dirname(f.index), 'release.json')
  fs.writeFileSync(releaseFile, JSON.stringify(release))
  entry.release = { path: 'release.json', sha256: digest(fs.readFileSync(releaseFile)) }
  const lockfile = path.join(f.directory, 'package-lock.json')
  const lock = { lockfileVersion: 3, packages: { [`node_modules/${entry.name}`]: { version: entry.version, integrity: release.dist.integrity } } }
  fs.writeFileSync(lockfile, JSON.stringify(lock))
  fs.writeFileSync(f.index, JSON.stringify({ schemaVersion: 1, packages: [entry] }))
  return { ...f, manifest, entry, release, releaseFile, lockfile, lock,
    package: { name: entry.name, version: entry.version, license: entry.expression, directory: f.installed, licenseFiles: [] } }
}

test('supplemental npm licenses bind the actual scoped release integrity and author lock without editing the install', t => {
  const f = npmFixture(t)
  const before = fs.readFileSync(f.manifest)
  const result = supplement(f.package, 'npm', f.index, f.lockfile)
  assert.equal(result.license, 'MIT OR Apache-2.0')
  assert.equal(result.licenseFiles.length, 1)
  assert.equal(result.licenseFiles[0].sourceRevision, f.entry.revision)
  assert.deepEqual(fs.readFileSync(f.manifest), before)
})

for (const [name, mutate] of [
  ['missing lock integrity', f => { delete f.lock.packages[`node_modules/${f.entry.name}`].integrity; fs.writeFileSync(f.lockfile, JSON.stringify(f.lock)) }],
  ['different lock integrity', f => { f.lock.packages[`node_modules/${f.entry.name}`].integrity = 'sha512-different'; fs.writeFileSync(f.lockfile, JSON.stringify(f.lock)) }],
  ['different lock version', f => { f.lock.packages[`node_modules/${f.entry.name}`].version = '1.2.4'; fs.writeFileSync(f.lockfile, JSON.stringify(f.lock)) }],
  ['missing release integrity', f => { delete f.release.dist.integrity; fs.writeFileSync(f.releaseFile, JSON.stringify(f.release)); f.entry.release.sha256 = digest(fs.readFileSync(f.releaseFile)); fs.writeFileSync(f.index, JSON.stringify({ schemaVersion: 1, packages: [f.entry] })) }],
  ['different release revision', f => { f.release.gitHead = 'b'.repeat(40); fs.writeFileSync(f.releaseFile, JSON.stringify(f.release)); f.entry.release.sha256 = digest(fs.readFileSync(f.releaseFile)); fs.writeFileSync(f.index, JSON.stringify({ schemaVersion: 1, packages: [f.entry] })) }],
]) {
  test(`supplemental npm licenses reject ${name}`, t => {
    const f = npmFixture(t)
    mutate(f)
    assert.throws(() => supplement(f.package, 'npm', f.index, f.lockfile), /identity|revision|integrity|version/i)
  })
}

test('vendored license originals bind both the parent package revision and the actual vendor bytes', t => {
  const f = fixture(t)
  const vendor = path.join(f.installed, 'vendor/LICENSE')
  fs.mkdirSync(path.dirname(vendor))
  fs.copyFileSync(f.file, vendor)
  Object.assign(f.entry.files[0], { source: `https://raw.githubusercontent.com/example/vendor/${'b'.repeat(40)}/LICENSE`,
    revision: 'b'.repeat(40), installed: { path: 'vendor/LICENSE', sha256: digest(fs.readFileSync(vendor)) } })
  fs.writeFileSync(f.index, JSON.stringify({ schemaVersion: 1, packages: [f.entry] }))
  const file = supplement(f.package, 'cargo', f.index).licenseFiles[0]
  assert.equal(file.sourceRevision, 'b'.repeat(40))
  assert.equal(file.packageRevision, 'a'.repeat(40))
  fs.appendFileSync(vendor, 'vendor changed without manifest change')
  assert.throws(() => supplement(f.package, 'cargo', f.index), /vendor|installed|hash/i)
})

for (const [name, mutate] of [
  ['absolute license path', f => { f.entry.files[0].path = '/LICENSE.txt'; fs.writeFileSync(f.index, JSON.stringify({ schemaVersion: 1, packages: [f.entry] })) }],
  ['source URL with revision only in query', f => { f.entry.files[0].source = `https://raw.githubusercontent.com/example/fixture/main/LICENSE?revision=${f.entry.revision}`; fs.writeFileSync(f.index, JSON.stringify({ schemaVersion: 1, packages: [f.entry] })) }],
]) {
  test(`supplemental licenses reject ${name}`, t => {
    const f = fixture(t)
    mutate(f)
    assert.throws(() => supplement(f.package, 'cargo', f.index), /path|source/i)
  })
}
