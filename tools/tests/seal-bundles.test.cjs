const { testTempRoot } = require('./helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')

const ROOT = path.resolve(__dirname, '../..')
const SCRIPT = path.join(ROOT, 'tools/seal-bundles.cjs')
const NAMES = ['ui-bundle.cjs', 'app-bundle.cjs', 'chrome-bundle.cjs', 'app-full-bundle.cjs', 'vue-bundle.cjs']
const BUILD = 'seal-bundles-test'

function fixture() {
  assert.ok(fs.existsSync(SCRIPT), 'clean build must provide the native bundle manifest step')
  const { sealBundles } = require(SCRIPT)
  const bundleDir = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'seal-bundles-'))
  fs.writeFileSync(path.join(bundleDir, 'build-id.txt'), `${BUILD}\n`)
  for (const name of NAMES) fs.writeFileSync(path.join(bundleDir, name), `/*! crabpad-build-id: ${BUILD} */\nmodule.exports = {};\n`)
  const target = path.resolve(process.env.CARGO_TARGET_DIR || path.join(ROOT, 'target'))
  return { bundleDir, seal: () => sealBundles({ bundleDir, exe: path.join(target, 'release/crabpad.exe') }) }
}

test('bundle seal: native writer seals the complete current generation before packaging', t => {
  const { bundleDir, seal } = fixture()
  const result = seal()
  const manifest = JSON.parse(fs.readFileSync(path.join(bundleDir, 'assets.manifest.json'), 'utf8'))
  assert.equal(result.buildId, BUILD)
  assert.equal(manifest.buildId, BUILD)
  assert.deepEqual(manifest.assets.map(entry => entry.path).sort(), [...NAMES, 'build-id.txt'].sort())
  for (const entry of manifest.assets) {
    const bytes = fs.readFileSync(path.join(bundleDir, entry.path))
    assert.equal(entry.size, bytes.length)
    assert.equal(entry.sha256, crypto.createHash('sha256').update(bytes).digest('hex'))
  }
  assert.match(result.output, /manifest: saved/)
  t.diagnostic(`Native manifest evidence=${bundleDir}`)
})

test('bundle seal: a missing selected runtime never falls back to the root release', () => {
  const previous = process.env.CARGO_TARGET_DIR
  process.env.CARGO_TARGET_DIR = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'seal-selected-target-'))
  try {
    const { bundleDir, seal } = fixture()
    assert.throws(seal, /ENOENT|not found|cannot find/i)
    assert.equal(fs.existsSync(path.join(bundleDir, 'assets.manifest.json')), false)
  } finally {
    if (previous === undefined) delete process.env.CARGO_TARGET_DIR
    else process.env.CARGO_TARGET_DIR = previous
  }
})

test('bundle seal: clean pipeline seals after release and before verification', () => {
  const source = fs.readFileSync(path.join(ROOT, 'tools/build-all.ps1'), 'utf8')
  const release = source.indexOf("Invoke-Step '3 Rust release'")
  const seal = source.indexOf('node tools/seal-bundles.cjs')
  const verify = source.indexOf("Invoke-Step '4 全套闸门")
  assert.ok(release >= 0 && seal > release && verify > seal, 'release → native seal → verification')
})

for (const fault of ['missing', 'mixed-generation', 'existing-manifest']) {
  test(`bundle seal: ${fault} refuses without replacing evidence`, () => {
    const { bundleDir, seal } = fixture()
    const manifest = path.join(bundleDir, 'assets.manifest.json')
    if (fault === 'missing') fs.unlinkSync(path.join(bundleDir, NAMES[4]))
    if (fault === 'mixed-generation') fs.writeFileSync(path.join(bundleDir, NAMES[4]), '/*! crabpad-build-id: old */\n')
    if (fault === 'existing-manifest') fs.writeFileSync(manifest, 'previous evidence')
    assert.throws(seal, /missing|required|generation|build.id|exist|overwrite/i)
    if (fault === 'existing-manifest') assert.equal(fs.readFileSync(manifest, 'utf8'), 'previous evidence')
    else assert.equal(fs.existsSync(manifest), false)
  })
}
