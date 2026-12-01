'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { testTempRoot } = require('../helpers/project-temp.cjs')
const { findIscc, isccCandidates, verifyInstallerPayload, buildInstaller, SETUP_SIZE_FLOOR } = require('../../crabpad/package/build-installer-vline.cjs')

const ROOT = require('../helpers/repository-root.cjs')
const MiB = 1024 * 1024
const EMPTY_ENV = { LOCALAPPDATA: '', ProgramFiles: '', 'ProgramFiles(x86)': '' }

test('ISCC discovery falls back to the profile directory when LOCALAPPDATA is empty', t => {
  const home = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'iscc-home-'))
  t.after(() => fs.rmSync(home, { recursive: true, force: true }))
  // RED sample: an empty LOCALAPPDATA used to report an installed compiler as missing.
  assert.equal(findIscc(EMPTY_ENV, { homedir: home }), null)
  assert.equal(isccCandidates(EMPTY_ENV, { homedir: home }).length, 1)
  const installed = path.join(home, 'AppData', 'Local', 'Programs', 'Inno Setup 6')
  fs.mkdirSync(installed, { recursive: true })
  fs.writeFileSync(path.join(installed, 'ISCC.exe'), 'fixture')
  assert.equal(findIscc(EMPTY_ENV, { homedir: home }), path.join(installed, 'ISCC.exe'))
  // An explicit LOCALAPPDATA still wins over the profile fallback.
  const local = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'iscc-local-'))
  t.after(() => fs.rmSync(local, { recursive: true, force: true }))
  fs.mkdirSync(path.join(local, 'Programs', 'Inno Setup 6'), { recursive: true })
  fs.writeFileSync(path.join(local, 'Programs', 'Inno Setup 6', 'ISCC.exe'), 'fixture')
  assert.equal(findIscc({ ...EMPTY_ENV, LOCALAPPDATA: local }, { homedir: home }), path.join(local, 'Programs', 'Inno Setup 6', 'ISCC.exe'))
})

function payloadFixture(t) {
  const root = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'installer-payload-'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  const pkg = path.join(root, 'crabpad-app-v0.1.0')
  const write = (relative, bytes) => {
    fs.mkdirSync(path.dirname(path.join(pkg, relative)), { recursive: true })
    fs.writeFileSync(path.join(pkg, relative), bytes)
  }
  for (const relative of ['crabpad.exe', 'app-full-bundle.cjs', 'chrome-bundle.cjs', 'app-bundle.cjs', 'assets.manifest.json', 'README.md',
    'third-party/inventory.json', 'third-party/NOTICES.md', 'third-party/texts/a.txt', 'fonts/NotoSansSC-Regular.ttf', 'plugins/crabpad-lang-rust/plugin.json', 'asr/models/sensevoice-small/model.int8.onnx',
    'Data/portable.marker', 'Data/session.json']) write(relative, Buffer.alloc(1024, 1))
  const zip = path.join(root, 'crabpad-app-v0.1.0.zip')
  const setup = path.join(root, 'crabpad-app-v0.1.0.exe')
  fs.writeFileSync(zip, Buffer.alloc(10 * MiB, 0))
  fs.writeFileSync(setup, Buffer.alloc(5 * MiB, 0))
  return { root, pkg, zip, setup }
}

test('installer payload gate: the package tree minus Data\\ is the expected payload', t => {
  const f = payloadFixture(t)
  const result = verifyInstallerPayload(f.pkg, f.setup, f.zip)
  assert.equal(result.files, 12)
  assert.equal(result.excluded, 2, 'Data\\ is never embedded: the installed copy writes to %APPDATA%')
  assert.equal(result.zipSize, 10 * MiB)
  assert.equal(SETUP_SIZE_FLOOR, 0.4)
})

test('installer payload gate collapses when a required package file is absent', t => {
  const f = payloadFixture(t)
  fs.rmSync(path.join(f.pkg, 'chrome-bundle.cjs'))
  assert.throws(() => verifyInstallerPayload(f.pkg, f.setup, f.zip), /missing required package files: chrome-bundle\.cjs/)
  // The license inventory is part of the shipped package: a Setup without NOTICES is not deliverable.
  fs.rmSync(path.join(f.pkg, 'third-party/NOTICES.md'))
  assert.throws(() => verifyInstallerPayload(f.pkg, f.setup, f.zip), /third-party\/NOTICES\.md/)
})

test('installer payload gate collapses when a whole asset family is empty', t => {
  const f = payloadFixture(t)
  fs.rmSync(path.join(f.pkg, 'asr'), { recursive: true })
  assert.throws(() => verifyInstallerPayload(f.pkg, f.setup, f.zip), /no speech model assets under asr\//)
  fs.rmSync(path.join(f.pkg, 'plugins'), { recursive: true })
  assert.throws(() => verifyInstallerPayload(f.pkg, f.setup, f.zip), /no plugin manifests under plugins\//)
})

test('installer payload gate collapses when ISCC produced no Setup, a stub, or no zip exists', t => {
  const f = payloadFixture(t)
  assert.throws(() => verifyInstallerPayload(f.pkg, path.join(f.root, 'missing.exe'), f.zip), /Installer is missing or not a plain file/)
  fs.writeFileSync(f.setup, Buffer.alloc(64 * 1024, 0))
  assert.throws(() => verifyInstallerPayload(f.pkg, f.setup, f.zip), /only 0\.1 MB, below 0\.4x the portable zip/)
  assert.throws(() => verifyInstallerPayload(f.pkg, f.setup, path.join(f.root, 'no-zip.zip')), /Portable archive is missing/)
})

// Behaviour probe for the build step itself: a fake compiler replaces ISCC so the post-build
// gate is exercised without a 3-minute real compile.
function buildFixture(t) {
  const previous = process.env.CARGO_TARGET_DIR
  const scratch = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'installer-build-'))
  process.env.CARGO_TARGET_DIR = scratch
  t.after(() => {
    if (previous === undefined) delete process.env.CARGO_TARGET_DIR
    else process.env.CARGO_TARGET_DIR = previous
    fs.rmSync(scratch, { recursive: true, force: true })
  })
  const distribution = path.join(scratch, 'dist-app')
  const pkg = path.join(distribution, 'crabpad-app-v0.1.0')
  const installer = path.join(scratch, 'installer')
  fs.mkdirSync(path.join(pkg, 'fonts'), { recursive: true })
  fs.mkdirSync(path.join(pkg, 'plugins', 'p'), { recursive: true })
  fs.mkdirSync(path.join(pkg, 'asr'), { recursive: true })
  fs.mkdirSync(path.join(pkg, 'third-party'), { recursive: true })
  for (const relative of ['crabpad.exe', 'app-full-bundle.cjs', 'chrome-bundle.cjs', 'app-bundle.cjs', 'assets.manifest.json', 'README.md',
    'third-party/inventory.json', 'third-party/NOTICES.md', 'fonts/f.ttf', 'plugins/p/plugin.json', 'asr/model.onnx']) fs.writeFileSync(path.join(pkg, relative), Buffer.alloc(1024, 1))
  fs.writeFileSync(path.join(distribution, 'crabpad-app-v0.1.0.zip'), Buffer.alloc(10 * MiB, 0))
  fs.mkdirSync(installer)
  return { scratch, distribution, pkg, installer, setup: path.join(installer, 'crabpad-app-v0.1.0.exe'), outDir: distribution }
}

test('installer build passes the icon, package and output dirs explicitly and never trusts a stale Setup', t => {
  const f = buildFixture(t)
  fs.writeFileSync(f.setup, 'stale setup from an earlier run')
  const calls = []
  const spawn = (file, args, options) => { calls.push({ file, args, options }); return { status: 0 } }
  const fakeIscc = path.join(f.scratch, 'fake-ISCC.exe')
  // RED sample: "ISCC returned success" without a Setup must fail even when an old Setup sits in the output dir.
  assert.throws(() => buildInstaller({ iscc: fakeIscc, spawn, outDir: f.outDir }), /Installer is missing or not a plain file/)
  assert.equal(fs.existsSync(f.setup), false, 'the stale Setup is removed before compiling')
  assert.equal(calls.length, 1)
  assert.equal(calls[0].file, fakeIscc)
  assert.ok(calls[0].args.includes(`/DPackageDir=${f.pkg}`))
  assert.ok(calls[0].args.includes(`/DInstallerDir=${f.installer}`))
  // RED sample: the .iss used to resolve ..\assets\crabpad.ico relative to its own (moved) directory.
  assert.ok(calls[0].args.some(arg => arg.startsWith('/DCrabpadIcon=') && arg.endsWith(`${path.sep}assets${path.sep}crabpad.ico`)))
  assert.ok(calls[0].args.some(arg => arg.endsWith('crabpad-vline.iss')))
  assert.equal(calls[0].options.cwd, ROOT)
})

test('installer build rejects a compiler that reports success but embeds no payload', t => {
  const f = buildFixture(t)
  const spawn = () => { fs.writeFileSync(f.setup, Buffer.alloc(1024, 0)); return { status: 0 } }
  assert.throws(() => buildInstaller({ iscc: 'fake', spawn, outDir: f.outDir }), /only 0\.0 MB, below 0\.4x the portable zip/)
})

test('installer build reports a failing compiler and a missing package readably', t => {
  const f = buildFixture(t)
  assert.throws(() => buildInstaller({ iscc: 'fake', spawn: () => ({ status: 2 }), outDir: f.outDir }), /ISCC failed \(exit=2\)/)
  fs.rmSync(path.join(f.pkg, 'assets.manifest.json'))
  assert.throws(() => buildInstaller({ iscc: 'fake', spawn: () => ({ status: 0 }), outDir: f.outDir }), /Package asset manifest is missing/)
})
