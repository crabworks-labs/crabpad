'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { lockPackages, lockedChecksum, archiveChecksum, crateArchive, sha256 } = require('../../licenses/cargo-source.cjs')
const { nestedLicense } = require('../../export/cargo-licenses.cjs')
const { testTempRoot } = require('../helpers/project-temp.cjs')
const root = require('../helpers/repository-root.cjs')
const pkg = { name: 'audit', version: '1.2.3', source: 'registry+https://example.invalid/index' }
const archive = Buffer.from('synthetic archive bytes')
const checksum = sha256(archive)
const row = `[[package]]\nname = "${pkg.name}"\nversion = "${pkg.version}"\nsource = "${pkg.source}"\nchecksum = "${checksum}"\n`
const lock = value => Buffer.from('# generated\nversion = 4\n\n' + value)

test('the lock selector requires the exact registry, name, version and intact Cargo.lock syntax', () => {
  const selected = lockPackages(lock(row + 'dependencies = [\n "other 1.0.0",\n]\n'))
  assert.equal(lockedChecksum(selected, pkg), checksum)
  assert.equal(lockedChecksum(lockPackages(Buffer.from(lock(row).toString('utf8').replace(/\n/g, '\r\n'))), pkg), checksum)
  assert.throws(() => lockedChecksum(selected, { ...pkg, source: 'registry+https://different.invalid/index' }), /exact Cargo.lock registry checksum missing/i)
  assert.throws(() => lockedChecksum(selected, { ...pkg, version: '1.2.4' }), /exact Cargo.lock registry checksum missing/i)
  for (const broken of [row + row, row + 'checksum = 123\n', row + 'malformed\n', row + 'dependencies = [\n']) {
    assert.throws(() => lockPackages(lock(broken)), /invalid or duplicate Cargo.lock/i)
  }
  assert.throws(() => lockPackages(Buffer.from(row)), /invalid Cargo.lock/i)
  assert.throws(() => lockPackages(lock(row.replace(checksum, 'not-hex'))), /invalid or duplicate Cargo.lock/i)
})

test('archive evidence binds the actual cached bytes without treating a missing cache as verified', t => {
  const dir = fs.mkdtempSync(path.join(testTempRoot(root), 'cargo-source-'))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const manifest = path.join(dir, 'registry', 'src', 'registry-key', 'audit-1.2.3', 'Cargo.toml')
  const file = crateArchive(manifest, pkg)
  assert.equal(file, path.join(dir, 'registry/cache/registry-key/audit-1.2.3.crate'))
  assert.equal(crateArchive(path.join(dir, 'Cargo.toml'), pkg), null)
  assert.equal(archiveChecksum(file, pkg, checksum), null)
  fs.mkdirSync(path.dirname(file), { recursive: true })
  fs.writeFileSync(file, archive)
  assert.equal(archiveChecksum(file, pkg, checksum), checksum)
  fs.writeFileSync(file, Buffer.alloc(archive.length, 1))
  assert.throws(() => archiveChecksum(file, pkg, checksum), /archive checksum mismatch: audit@1.2.3/i)
})

test('capture rejects substituted unpacked manifest and license against an intact registry archive', t => {
  const dir = fs.mkdtempSync(path.join(testTempRoot(root), 'cargo-members-'))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const packageRoot = path.join(dir, 'audit-1.2.3')
  fs.mkdirSync(packageRoot)
  const manifest = path.join(packageRoot, 'Cargo.toml')
  const license = path.join(packageRoot, 'LICENSE')
  const originalManifest = Buffer.from('[package]\nname = "audit"\nversion = "1.2.3"\nlicense = "MIT"\n')
  const originalLicense = Buffer.from('Original archive license')
  fs.writeFileSync(manifest, originalManifest)
  fs.writeFileSync(license, originalLicense)
  const archive = path.join(dir, 'audit.crate')
  const packed = require('node:child_process').spawnSync(process.platform === 'win32' ? 'tar.exe' : 'tar',
    ['-czf', path.basename(archive), path.basename(packageRoot)], { cwd: dir })
  assert.equal(packed.status, 0, packed.stderr?.toString())
  const checksum = sha256(fs.readFileSync(archive))
  const lockDocument = path.join(dir, 'Cargo.lock')
  fs.writeFileSync(lockDocument, lock(row.replace(/checksum = ".*"/, `checksum = "${checksum}"`)))
  const { captureCargo } = require('../../licenses/license-materials.cjs')
  const runtime = path.join(dir, 'runtime.exe')
  fs.writeFileSync(runtime, 'MZ fixture')
  let iteration = 0
  const capture = () => captureCargo({ runtime, directory: path.join(dir, `snapshot-${iteration++}`), packages: [{ ...pkg,
    manifest, license: 'MIT', licenseFiles: [{ path: license, bytes: fs.statSync(license).size, sha256: sha256(fs.readFileSync(license)) }],
    sourceEvidence: { lockDocument, lockDocumentSha256: sha256(fs.readFileSync(lockDocument)), checksum, archive } }] })
  capture()
  fs.writeFileSync(license, 'Substituted permissive text')
  assert.throws(capture, /Cargo archive member mismatch: audit@1.2.3\/LICENSE/)
  fs.writeFileSync(license, originalLicense)
  fs.writeFileSync(manifest, Buffer.concat([originalManifest, Buffer.from('# replaced\n')]))
  assert.throws(capture, /Cargo archive member mismatch: audit@1.2.3\/Cargo.toml/)
})

test('known nested crate license cannot silently disappear or be substituted', t => {
  const dir = fs.mkdtempSync(path.join(testTempRoot(root), 'cargo-nested-license-'))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const pkg = { name: 'tracing-core', version: '0.1.36', source: 'registry+https://example.invalid/index' }
  assert.throws(() => nestedLicense(pkg, dir), /src[\\/]spin[\\/]LICENSE/i)
  fs.mkdirSync(path.join(dir, 'src/spin'), { recursive: true })
  fs.writeFileSync(path.join(dir, 'src/spin/LICENSE'), 'not the exact original')
  assert.throws(() => nestedLicense(pkg, dir), /nested Cargo license hash mismatch/i)
})
