const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { cleanTarget, resetTarget, targetDirectory } = require('../../../../packages/crabpad-sdk/crabpad/build/clean-target.cjs')
const ROOT = path.resolve(__dirname, '../../../..')
const CLI = path.join(ROOT, 'packages/crabpad-sdk/crabpad/build/clean-target.cjs')

function fixture(t) {
  const directory = require('../../../../packages/crabpad-sdk/tests/helpers/cargo-target.cjs').ownedScratch(t, 'clean-target-')
  const target = path.join(directory, 'target')
  fs.mkdirSync(target)
  return { directory, target }
}
function put(file, bytes = 'owned fixture output') {
  fs.mkdirSync(path.dirname(file), { recursive: true })
  fs.writeFileSync(file, bytes, { flag: 'wx' })
}

test('application rebuild clears the old outputs but preserves separate SDK work and the verified SDK', t => {
  const { directory, target } = fixture(t)
  const sdkWork = path.join(directory, 'packages/target/browser-results.json')
  const sdkArtifact = path.join(directory, 'packages/.artifacts/crabpad-sdk/sdk.manifest.json')
  const oldOutputs = ['sdk/release/old.exe', 'app/bundles/old.js', 'bundles/old.js', 'dist-app/crabpad-vline.zip',
    'custom-output/old.zip', 'release/old.exe', 'verify/old.log', 'tmp/old.txt']
  put(sdkWork, 'sdk work')
  put(sdkArtifact, 'sdk artifact')
  for (const output of oldOutputs) put(path.join(target, output))
  resetTarget(directory, {}, 'app')
  assert.equal(fs.existsSync(target), false)
  assert.equal(fs.readFileSync(sdkWork, 'utf8'), 'sdk work')
  assert.equal(fs.readFileSync(sdkArtifact, 'utf8'), 'sdk artifact')
})

test('SDK rebuild removes scratch but keeps Cargo caches, the application, SDK source, and verified SDK', t => {
  const { directory, target } = fixture(t)
  const sdkTarget = path.join(directory, 'packages/target')
  const caches = ['release/crabpad.exe', 'release/deps/lib.rlib', 'tools-tests/runtime/release/example.exe', '.rustc_info.json', 'cachedir.tag']
  const oldOutputs = ['tmp/sdk-export/old.js', 'verify/old.log', 'bundles/old.cjs', 'native-styles.json']
  const preserved = [path.join(target, 'dist-app/current.zip'),
    path.join(directory, 'packages/crabpad-sdk/package.json'),
    path.join(directory, 'packages/.artifacts/crabpad-sdk/sdk.manifest.json')]
  for (const output of [...caches, ...oldOutputs]) put(path.join(sdkTarget, output))
  for (const output of preserved) put(output)
  resetTarget(directory, {}, 'sdk')
  for (const output of caches) assert.equal(fs.readFileSync(path.join(sdkTarget, output), 'utf8'), 'owned fixture output', output)
  for (const output of oldOutputs) assert.equal(fs.existsSync(path.join(sdkTarget, output)), false, output)
  for (const output of preserved) assert.equal(fs.readFileSync(output, 'utf8'), 'owned fixture output')
})

test('SDK rebuild refuses a linked Cargo cache entry before deleting anything', t => {
  const { directory } = fixture(t)
  const sdkTarget = path.join(directory, 'packages/target')
  const real = path.join(directory, 'real')
  fs.mkdirSync(real)
  put(path.join(sdkTarget, 'tmp/old.txt'))
  fs.symlinkSync(real, path.join(sdkTarget, 'release'), 'junction')
  assert.throws(() => resetTarget(directory, {}, 'sdk'), /链接|link|reparse/i)
  assert.equal(fs.existsSync(path.join(sdkTarget, 'tmp/old.txt')), true, 'nothing is removed before the kept entries are validated')
  fs.rmdirSync(path.join(sdkTarget, 'release'))
})

test('application rebuild refuses protected inputs before removing any old output', t => {
  const { directory, target } = fixture(t)
  const oldBundle = path.join(target, 'bundles/old.js')
  const capture = path.join(target, 'webref/browser-results.json')
  put(oldBundle)
  put(capture)
  assert.throws(() => resetTarget(directory, {}, 'app'), /采集输入/)
  assert.ok(fs.existsSync(oldBundle))
  assert.ok(fs.existsSync(capture))
})


test('both cleanup modes protect configured capture inputs and discover official capture manifests before deletion', t => {
  for (const all of [false, true]) for (const which of ['CRABPAD_WEBREF_BROWSER_RESULTS', 'CRABPAD_LAYOUT_BROWSER_RESULTS', 'manifest']) {
    const { directory, target } = fixture(t)
    const file = path.join(target, 'evidence', which === 'manifest' ? 'capture-manifest.json' : 'custom-result.json')
    put(file, 'external input'); put(path.join(target, 'a-sentinel.txt'))
    const env = which === 'manifest' ? {} : { [which]: path.relative(directory, file) }
    assert.throws(() => cleanTarget(directory, env, all), /capture|采集/i)
    assert.equal(fs.readFileSync(file, 'utf8'), 'external input')
    assert.ok(fs.existsSync(path.join(target, 'a-sentinel.txt')))
  }
})

test('cleanup target is checkout-relative and rejects source, evidence, ancestor and drive roots', () => {
  for (const value of [undefined, '']) assert.equal(targetDirectory(ROOT, { CARGO_TARGET_DIR: value }), path.join(ROOT, 'target'))
  assert.equal(targetDirectory(ROOT, { CARGO_TARGET_DIR: 'target/selected' }), path.join(ROOT, 'target/selected'))
  for (const value of ['.', '..', 'backend', 'backend/crates', 'ui', '.tmp/evidence', path.parse(ROOT).root, 'packages/crabpad-sdk', 'tests/acceptance']) {
    assert.throws(() => targetDirectory(ROOT, { CARGO_TARGET_DIR: value }), /cannot/, value)
  }
})

test('default cleanup preserves current binaries and every required gate input but removes scratch and old packages', t => {
  const { directory, target } = fixture(t)
  for (const name of ['release/current.exe', 'bundles/current.cjs', 'webref/current.html', 'layoutref/current.html',
    'native-styles.json', '.rustc_info.json', 'CACHEDIR.TAG', 'tmp/old.txt', 'dist-app/old.exe', 'old-batch/log.txt']) put(path.join(target, name))
  const result = cleanTarget(directory, {}, false)
  assert.deepEqual(result.removed.sort(), ['dist-app', 'old-batch', 'tmp'])
  assert.equal(result.errors, 0)
  for (const name of ['release/current.exe', 'bundles/current.cjs', 'webref/current.html', 'layoutref/current.html',
    'native-styles.json', '.rustc_info.json', 'CACHEDIR.TAG']) assert.ok(fs.existsSync(path.join(target, name)), name)
})

test('check-only never deletes even a fully disposable target', t => {
  const { target } = fixture(t)
  put(path.join(target, 'scratch.txt'), 'still here')
  const r = spawnSync(process.execPath, [CLI, '--check-only'], {
    env: { ...process.env, CARGO_TARGET_DIR: target }, encoding: 'utf8', windowsHide: true, timeout: 10000,
  })
  assert.ifError(r.error); assert.equal(r.status, 0, r.stderr)
  assert.equal(fs.readFileSync(path.join(target, 'scratch.txt'), 'utf8'), 'still here')
})

test('all cleanup actually removes release and bundles rather than leaving stale compiled output', t => {
  const { directory, target } = fixture(t)
  for (const name of ['release/current.exe', 'bundles/current.cjs', 'webref/current.html', '.rustc_info.json']) put(path.join(target, name))
  const result = cleanTarget(directory, {}, true)
  assert.deepEqual(result.removed.sort(), ['bundles', 'release', 'webref'])
  assert.deepEqual(fs.readdirSync(target), ['.rustc_info.json'])
})

test('actual CLI from a foreign caller clears only the selected target and leaves the stale default alone', t => {
  const { directory } = fixture(t)
  const selected = path.join(directory, 'selected')
  fs.mkdirSync(selected)
  put(path.join(selected, 'scratch/output.txt'))
  const defaultSentinel = path.join(directory, 'target/default-sentinel.txt')
  put(defaultSentinel)
  const result = spawnSync(process.execPath, [CLI], {
    cwd: path.join(ROOT, 'backend'), encoding: 'utf8', timeout: 30000,
    env: { ...process.env, CARGO_TARGET_DIR: path.relative(ROOT, selected) },
  })
  assert.ifError(result.error)
  assert.equal(result.status, 0, result.stderr)
  assert.match(result.stdout, /已清理 1 项/)
  assert.equal(fs.existsSync(path.join(selected, 'scratch')), false)
  assert.equal(fs.readFileSync(defaultSentinel, 'utf8'), 'owned fixture output')
})

test('a linked cleanup entry is rejected before any sibling output is deleted', t => {
  const { directory, target } = fixture(t)
  const outside = path.join(directory, 'outside')
  fs.mkdirSync(outside)
  put(path.join(outside, 'retained.txt'))
  put(path.join(target, 'a-first.txt'))
  const link = path.join(target, 'z-link')
  fs.symlinkSync(outside, link, process.platform === 'win32' ? 'junction' : 'dir')
  t.after(() => { if (fs.existsSync(link)) fs.rmdirSync(link) })
  assert.throws(() => cleanTarget(directory, {}, false), /含链接/)
  assert.ok(fs.existsSync(path.join(target, 'a-first.txt')))
  assert.ok(fs.existsSync(path.join(outside, 'retained.txt')))
})

test('a linked selected target is never followed into the referenced directory', t => {
  const { directory } = fixture(t)
  const outside = path.join(directory, 'outside')
  fs.mkdirSync(outside)
  put(path.join(outside, 'retained.txt'))
  const link = path.join(directory, 'linked-target')
  fs.symlinkSync(outside, link, process.platform === 'win32' ? 'junction' : 'dir')
  t.after(() => { if (fs.existsSync(link)) fs.rmdirSync(link) })
  assert.throws(() => cleanTarget(directory, { CARGO_TARGET_DIR: link }), /含链接/)
  assert.ok(fs.existsSync(path.join(outside, 'retained.txt')))
})
