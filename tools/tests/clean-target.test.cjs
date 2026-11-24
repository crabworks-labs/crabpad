const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { cleanTarget, targetDirectory } = require('../clean-target.cjs')
const ROOT = path.resolve(__dirname, '../..')
const CLI = path.join(ROOT, 'tools/clean-target.cjs')

function fixture(t) {
  const tmp = path.join(ROOT, 'target/tmp')
  fs.mkdirSync(tmp, { recursive: true })
  const directory = fs.mkdtempSync(path.join(tmp, 'clean-target-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  const target = path.join(directory, 'target')
  fs.mkdirSync(target)
  return { directory, target }
}
function put(file, bytes = 'owned fixture output') {
  fs.mkdirSync(path.dirname(file), { recursive: true })
  fs.writeFileSync(file, bytes, { flag: 'wx' })
}

test('cleanup target is checkout-relative and rejects source, evidence, ancestor and drive roots', () => {
  for (const value of [undefined, '']) assert.equal(targetDirectory(ROOT, { CARGO_TARGET_DIR: value }), path.join(ROOT, 'target'))
  assert.equal(targetDirectory(ROOT, { CARGO_TARGET_DIR: 'target/selected' }), path.join(ROOT, 'target/selected'))
  for (const value of ['.', '..', 'backend', 'backend/crates', 'ui', '.tmp/evidence', path.parse(ROOT).root]) {
    assert.throws(() => targetDirectory(ROOT, { CARGO_TARGET_DIR: value }), /不能覆盖/, value)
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
