'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { testTempRoot } = require('../helpers/project-temp.cjs')
const { parseArgs, installerProbe, walk, INSTALLER_FILES } = require('../../crabpad/package/verify-installer-vline.cjs')

const ROOT = require('../helpers/repository-root.cjs')
const sha256 = bytes => crypto.createHash('sha256').update(bytes).digest('hex')

test('installer probe walks a tree into slash-relative paths with content digests', t => {
  const root = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'probe-walk-'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  fs.mkdirSync(path.join(root, 'asr', 'models'), { recursive: true })
  fs.writeFileSync(path.join(root, 'crabpad.exe'), 'host')
  fs.writeFileSync(path.join(root, 'asr', 'models', 'model.onnx'), 'weights')
  const files = walk(root)
  assert.deepEqual([...files.keys()], ['asr/models/model.onnx', 'crabpad.exe'])
  assert.equal(files.get('crabpad.exe').sha256, sha256('host'))
  assert.equal(files.get('crabpad.exe').size, 4)
})

test('installer probe refuses before touching the machine when the Setup is missing', t => {
  const target = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'probe-missing-'))
  t.after(() => fs.rmSync(target, { recursive: true, force: true }))
  fs.mkdirSync(path.join(target, 'release'))
  const paths = { target, deliverables: path.join(target, 'release'), package: path.join(target, 'dist-app', 'crabpad-app-v0.1.0') }
  assert.throws(() => installerProbe({ paths, version: '0.1.0' }), /Installer is missing/)
  assert.equal(fs.existsSync(path.join(target, 'tmp')), false, 'no scratch directory is created before the preflight passes')
})

test('installer probe arguments: --setup and --out-dir only', () => {
  assert.deepEqual(parseArgs([]), { outDir: '', setup: '' })
  assert.deepEqual(parseArgs(['--setup', 'x.exe', '--out-dir', 'target/o']), { outDir: 'target/o', setup: 'x.exe' })
  assert.throws(() => parseArgs(['--setup']), /requires a value/)
  assert.throws(() => parseArgs(['--out-dir']), /requires a value/)
  assert.throws(() => parseArgs(['--verysilent']), /Unknown option/)
  assert.ok(INSTALLER_FILES.has('unins000.exe') && INSTALLER_FILES.has('unins000.dat'))
})
