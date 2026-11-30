'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync } = require('node:child_process')
const { testTempRoot } = require('../helpers/project-temp.cjs')
const { promotePackage, validateBundles } = require('../../crabpad/package/package-app.cjs')

const ROOT = require('../helpers/repository-root.cjs')
const BUILD_ID = 'test-build+2026-11-30T00-00-00-000Z'
const FILES = ['ui-bundle.cjs', 'app-bundle.cjs', 'chrome-bundle.cjs', 'app-full-bundle.cjs', 'vue-bundle.cjs', 'build-id.txt']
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
