const { testTempRoot } = require('../../../../packages/crabpad-sdk/tests/helpers/project-temp.cjs')
const { ownedScratch } = require('../../../../packages/crabpad-sdk/tests/helpers/cargo-target.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { runBuild } = require('../../../../packages/crabpad-sdk/crabpad-build.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const SCRIPT = path.join(ROOT, 'packages/crabpad-sdk/crabpad/build/seal-bundles.cjs')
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

test('bundle seal: application build seals and verifies before packaging without Cargo', async t => {
  const calls = []
  const root = ownedScratch(t, 'seal-build-order-')
  const target = path.join(root, 'app')
  const vline = 'crates/crabpad-runtime/src/vline'
  const runner = { remainingMs: () => 500_000, async run(name, executable, args, io) {
    calls.push(name)
    assert.notEqual(executable, 'cargo')
    let generated, table
    if (name === '2b Generate native CSS table') {
      table = 'native-styles.tbl'
      generated = path.join(args[1], 'backend', vline, table)
    } else if (name === '2c Generate Naive CSS table') {
      table = 'native-naive.tbl'
      generated = path.join(args[args.indexOf('--out-root') + 1], vline, table)
    }
    if (generated) {
      fs.mkdirSync(path.dirname(generated), { recursive: true })
      fs.copyFileSync(path.join(ROOT, 'backend', vline, table), generated)
    }
  } }
  fs.mkdirSync(path.join(target, 'tmp'), { recursive: true })
  await runBuild({}, { target }, runner)
  assert.equal(calls[0], '0 Validate SDK and prepare application target')
  const seal = calls.indexOf('3 Seal bundle manifest')
  const verify = calls.indexOf('4 Application verification')
  const packageApp = calls.indexOf('5 Package application folder and zip')
  assert.ok(seal >= 0 && verify > seal && packageApp > verify)
  const failure = new Error('fixture: product verification failed')
  await assert.rejects(runBuild({}, { target }, { ...runner, async run(name, ...args) {
    assert.doesNotMatch(name, /Package|installer|Publish/i)
    if (name === '4 Application verification') throw failure
    return runner.run(name, ...args)
  } }), error => error === failure)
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
