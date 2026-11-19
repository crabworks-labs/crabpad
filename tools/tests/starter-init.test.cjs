const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const test = require('node:test')
const root = path.resolve(__dirname, '../..')

function api() {
  const script = path.join(root, 'tools/create-scaffold.cjs')
  assert.ok(fs.existsSync(script), 'standalone starter generator is required')
  return require(script)
}

test('starter init: creates an author-only project in a new Chinese/space directory', t => {
  const { createScaffold } = api()
  const parent = fs.mkdtempSync(path.join(root, 'target/tmp/starter-init-'))
  const directory = path.join(parent, '新的 页面')
  createScaffold(directory)
  const pkg = JSON.parse(fs.readFileSync(path.join(directory, 'package.json'), 'utf8'))
  assert.deepEqual(Object.keys(pkg.scripts).sort(), ['build', 'dev', 'package', 'run'])
  assert.equal(pkg.dependencies.vue, '3.5.42')
  assert.ok(fs.existsSync(path.join(directory, 'src/App.vue')))
  assert.doesNotMatch(fs.readFileSync(path.join(directory, 'src/App.vue'), 'utf8'), /documents|meeting|EditorHost/)
  assert.ok(fs.existsSync(path.join(directory, 'native.config.json')))
  for (const name of ['framework-capabilities.json', 'css-capabilities.json']) {
    assert.deepEqual(fs.readFileSync(path.join(directory, 'native', name)), fs.readFileSync(path.join(root, 'tools', name)),
      `starter must preserve the validated ${name} bytes`)
  }
  t.diagnostic(`Starter project=${directory}`)
})

test('starter init: respects the selected build target and never falls back to an old release', () => {
  const { createScaffold } = api(), previous = process.env.CARGO_TARGET_DIR
  const parent = fs.mkdtempSync(path.join(root, 'target/tmp/starter-target-'))
  try {
    const selected = path.join(parent, 'selected-target')
    fs.mkdirSync(path.join(selected, 'release'), { recursive: true })
    const binaries = { 'crabpad-native.exe': 'synthetic-runtime-identity', 'crabpad-stylec.exe': 'synthetic-stylec-identity' }
    for (const [name, value] of Object.entries(binaries)) fs.writeFileSync(path.join(selected, 'release', name), value)
    process.env.CARGO_TARGET_DIR = selected
    const directory = path.join(parent, 'new-author')
    createScaffold(directory)
    for (const [name, value] of Object.entries(binaries)) {
      const actual = fs.readFileSync(path.join(directory, 'native', name))
      assert.ok(actual.equals(Buffer.from(value)), `selected ${name}, not stale default target; actualBytes=${actual.length} expectedBytes=${Buffer.byteLength(value)}`)
    }
    process.env.CARGO_TARGET_DIR = path.join(parent, 'missing-target')
    const missing = path.join(parent, 'missing-author')
    assert.throws(() => createScaffold(missing), /missing|Required starter/i)
    assert.equal(fs.existsSync(missing), false, 'missing selected artifacts must fail before writing a partial project')
  } finally {
    if (previous === undefined) delete process.env.CARGO_TARGET_DIR
    else process.env.CARGO_TARGET_DIR = previous
  }
})

test('starter init: existing nonempty output is untouched', () => {
  const { createScaffold } = api()
  const directory = fs.mkdtempSync(path.join(root, 'target/tmp/starter-existing-'))
  fs.writeFileSync(path.join(directory, 'keep.txt'), 'user file')
  assert.throws(() => createScaffold(directory), /exist|empty|overwrite/i)
  assert.deepEqual(fs.readdirSync(directory), ['keep.txt'])
  assert.equal(fs.readFileSync(path.join(directory, 'keep.txt'), 'utf8'), 'user file')
})
