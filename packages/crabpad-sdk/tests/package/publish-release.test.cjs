'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { testTempRoot } = require('../helpers/project-temp.cjs')
const { publishRelease, CHECKSUMS } = require('../../crabpad/package/publish-release.cjs')

const ROOT = require('../helpers/repository-root.cjs')
const VERSION = '0.1.0'
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex')

function fixture(t) {
  const target = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'publish-release-'))
  t.after(() => fs.rmSync(target, { recursive: true, force: true }))
  const paths = {
    target,
    distribution: path.join(target, 'dist-app'),
    package: path.join(target, 'dist-app', `crabpad-app-v${VERSION}`),
    installer: path.join(target, 'installer'),
    deliverables: path.join(target, 'release'),
    productManifest: path.join(ROOT, 'backend', 'Cargo.toml'),
  }
  fs.mkdirSync(paths.distribution)
  fs.mkdirSync(paths.package)
  fs.mkdirSync(paths.installer)
  fs.mkdirSync(paths.deliverables)
  fs.writeFileSync(path.join(paths.distribution, `crabpad-app-v${VERSION}.zip`), Buffer.alloc(64 * 1024, 1))
  fs.writeFileSync(path.join(paths.installer, `crabpad-app-v${VERSION}.exe`), Buffer.alloc(48 * 1024, 2))
  for (const name of ['crabpad.exe', 'crabpad-tools.exe', 'notes.txt']) fs.writeFileSync(path.join(paths.deliverables, name), name)
  return paths
}

const names = directory => fs.readdirSync(directory).sort()

test('publish moves both deliverables into release/, writes checksums and removes only owned names', t => {
  const paths = fixture(t)
  // Leftovers from before the rename must go; everything else in release/ must stay.
  for (const name of ['CrabPad-VLine-Setup-0.0.9.exe', 'crabpad-vline.zip', CHECKSUMS, 'CrabPad-VLine-0.0.9-portable.zip']) {
    fs.writeFileSync(path.join(paths.deliverables, name), 'stale')
  }
  const result = publishRelease({ paths, version: VERSION, buildId: 'build-fixture', installer: true })
  assert.deepEqual(names(paths.deliverables), ['SHA256SUMS.txt', 'crabpad-app-v0.1.0.exe', 'crabpad-app-v0.1.0.zip', 'crabpad-tools.exe', 'crabpad.exe', 'notes.txt'])
  assert.deepEqual(names(paths.distribution), [`crabpad-app-v${VERSION}`], 'the unpacked tree stays; only the zip moves')
  assert.equal(fs.existsSync(paths.installer), false, 'the empty ISCC scratch directory is removed')
  const list = fs.readFileSync(result.checksums, 'utf8')
  assert.match(list, /^# version: 0\.1\.0$/m)
  assert.match(list, /^# build-id: build-fixture$/m)
  assert.ok(list.includes(`${digest(Buffer.alloc(64 * 1024, 1))}  crabpad-app-v0.1.0.zip`))
  assert.ok(list.includes(`${digest(Buffer.alloc(48 * 1024, 2))}  crabpad-app-v0.1.0.exe`))
  assert.deepEqual(result.files.map(file => file.name), ['crabpad-app-v0.1.0.zip', 'crabpad-app-v0.1.0.exe'])
  assert.equal(result.files[1].sha256, digest(Buffer.alloc(48 * 1024, 2)))
})

test('publish without the installer moves only the zip and leaves the ISCC scratch alone', t => {
  const paths = fixture(t)
  const result = publishRelease({ paths, version: VERSION, buildId: 'b', installer: false })
  assert.deepEqual(names(paths.deliverables), ['SHA256SUMS.txt', 'crabpad-app-v0.1.0.zip', 'crabpad-tools.exe', 'crabpad.exe', 'notes.txt'])
  assert.equal(fs.existsSync(path.join(paths.installer, 'crabpad-app-v0.1.0.exe')), true)
  assert.deepEqual(result.files.map(file => file.name), ['crabpad-app-v0.1.0.zip'])
  assert.doesNotMatch(fs.readFileSync(result.checksums, 'utf8'), /\.exe$/m)
})

test('publish refuses to touch release/ when a deliverable is missing or empty', t => {
  const paths = fixture(t)
  fs.writeFileSync(path.join(paths.deliverables, 'CrabPad-VLine-Setup-0.0.9.exe'), 'stale')
  fs.rmSync(path.join(paths.installer, 'crabpad-app-v0.1.0.exe'))
  assert.throws(() => publishRelease({ paths, version: VERSION, buildId: 'b', installer: true }), /Deliverable is missing, linked or empty/)
  fs.writeFileSync(path.join(paths.installer, 'crabpad-app-v0.1.0.exe'), '')
  assert.throws(() => publishRelease({ paths, version: VERSION, buildId: 'b', installer: true }), /Deliverable is missing, linked or empty/)
  assert.deepEqual(names(paths.deliverables), ['CrabPad-VLine-Setup-0.0.9.exe', 'crabpad-tools.exe', 'crabpad.exe', 'notes.txt'])
  assert.equal(fs.existsSync(path.join(paths.distribution, 'crabpad-app-v0.1.0.zip')), true, 'nothing moved before every source verified')
})

test('publish refuses a release directory without the staged host', t => {
  const paths = fixture(t)
  fs.rmSync(path.join(paths.deliverables, 'crabpad.exe'))
  assert.throws(() => publishRelease({ paths, version: VERSION, buildId: 'b' }), /no staged crabpad\.exe/)
  assert.equal(fs.existsSync(path.join(paths.distribution, 'crabpad-app-v0.1.0.zip')), true)
})

test('publish re-verifies the moved bytes and fails loudly on a corrupted copy', t => {
  const paths = fixture(t)
  const io = { ...fs, renameSync(from, to) { fs.renameSync(from, to); if (to.endsWith('.zip')) fs.appendFileSync(to, 'x') } }
  assert.throws(() => publishRelease({ paths, version: VERSION, buildId: 'b', installer: true, io }), /does not match the bytes it was verified from/)
  assert.equal(fs.existsSync(path.join(paths.deliverables, CHECKSUMS)), false, 'no checksum list is written for unverified bytes')
})

test('publish refuses directories as deliverables and unknown CLI flags', t => {
  const paths = fixture(t)
  fs.rmSync(path.join(paths.installer, 'crabpad-app-v0.1.0.exe'))
  fs.mkdirSync(path.join(paths.installer, 'crabpad-app-v0.1.0.exe'))
  assert.throws(() => publishRelease({ paths, version: VERSION, buildId: 'b', installer: true }), /Deliverable is missing, linked or empty/)
  const { parseArgs } = require('../../crabpad/package/publish-release.cjs')
  assert.deepEqual(parseArgs([]), { outDir: '', installer: true })
  assert.deepEqual(parseArgs(['--no-installer', '--out-dir', 'target/x']), { outDir: 'target/x', installer: false })
  assert.throws(() => parseArgs(['--out-dir']), /requires a value/)
  assert.throws(() => parseArgs(['--installer']), /Unknown option/)
})
