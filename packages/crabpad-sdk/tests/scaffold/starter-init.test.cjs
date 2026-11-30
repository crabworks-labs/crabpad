const { testTempRoot } = require('../helpers/project-temp.cjs')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const test = require('node:test')
const root = path.resolve(__dirname, '../../../..')

function api() {
  const script = path.join(root, 'packages/crabpad-sdk/export/create-scaffold.cjs')
  assert.ok(fs.existsSync(script), 'standalone starter generator is required')
  return require(script)
}

test('starter run propagates the runtime close status, signal and spawn error without opening a window', t => {
  const { spawnSync } = require('node:child_process')
  const project = require('../helpers/cargo-target.cjs').ownedScratch(t, 'crabpad-run-')
  fs.mkdirSync(path.join(project, 'native'))
  fs.mkdirSync(path.join(project, 'target'))
  fs.mkdirSync(path.join(project, 'native/project'))
  fs.copyFileSync(path.join(root, 'packages/crabpad-sdk/templates/vue/native/cli.cjs'), path.join(project, 'native/cli.cjs'))
  fs.copyFileSync(path.join(root, 'packages/crabpad-sdk/project/scaffold-project.cjs'), path.join(project, 'native/project/scaffold-project.cjs'))
  fs.writeFileSync(path.join(project, 'target/current.txt'), 'ab-cd\n')
  const script = `
    const cp=require('node:child_process'), spawn=cp.spawn, mode=process.argv[1]
    cp.spawn=(file, args, options)=>{
      require('node:assert/strict').equal(file,require('node:path').resolve('native/crabpad-native.exe'))
      if (mode==='missing') return spawn(file, [], {windowsHide:true})
      if (mode==='signal') {
        const child=new (require('node:events').EventEmitter)()
        setImmediate(()=>{child.emit('exit',null,'SIGTERM');child.emit('close',null,'SIGTERM')}); return child
      }
      return spawn(process.execPath,['-e','process.exit('+Number(mode)+')'],{...options,windowsHide:true})
    }
    require('./native/cli.cjs').main('run').catch(e=>{console.error(e);process.exitCode=1})
  `
  for (const [mode, status] of [['0', 0], ['7', 7], ['signal', 1], ['missing', 1]]) {
    const r = spawnSync(process.execPath, ['-e', script, mode], { cwd: project, encoding: 'utf8', windowsHide: true, timeout: 10000 })
    assert.ifError(r.error)
    assert.equal(r.status, status, `runtime=${mode}: CLI exit=${r.status} stderr=${r.stderr}`)
  }
})

test('starter init: creates an author-only project in a new Chinese/space directory', t => {
  const { createScaffold } = api()
  const parent = fs.mkdtempSync(path.join(testTempRoot(root), 'starter-init-'))
  const directory = path.join(parent, '新的 页面')
  createScaffold(directory)
  const pkg = JSON.parse(fs.readFileSync(path.join(directory, 'package.json'), 'utf8'))
  assert.deepEqual(Object.keys(pkg.scripts).sort(), ['build', 'dev', 'package', 'run', 'test'])
  assert.equal(pkg.dependencies.vue, '3.5.42')
  assert.ok(fs.existsSync(path.join(directory, 'src/crabpad.vue')))
  assert.doesNotMatch(fs.readFileSync(path.join(directory, 'src/crabpad.vue'), 'utf8'), /documents|meeting|EditorHost/)
  assert.deepEqual(require(path.join(directory, 'crabpad.config.cjs')).entry, 'src/crabpad.vue')
  assert.equal(fs.existsSync(path.join(directory, 'native.config.json')), false,
    'runtime config is generated into each built generation')
  for (const name of ['framework-capabilities.json', 'css-capabilities.json']) {
    assert.deepEqual(fs.readFileSync(path.join(directory, 'native', name)), fs.readFileSync(path.join(root, 'packages/crabpad-sdk/export', name)),
      `starter must preserve the validated ${name} bytes`)
  }
  t.diagnostic(`Starter project=${directory}`)
})

test('starter init: respects the selected build target and never falls back to an old release', () => {
  const { createScaffold } = api(), previous = process.env.CARGO_TARGET_DIR
  const parent = fs.mkdtempSync(path.join(testTempRoot(root), 'starter-target-'))
  try {
    const selected = path.join(parent, 'selected-target')
    fs.mkdirSync(path.join(selected, 'release'), { recursive: true })
    const binaries = { 'crabpad-native.exe': 'synthetic-runtime-identity', 'crabpad-stylec.exe': 'synthetic-stylec-identity' }
    for (const [name, value] of Object.entries(binaries)) fs.writeFileSync(path.join(selected, 'release', name), value)
    process.env.CARGO_TARGET_DIR = selected
    const directory = path.join(parent, 'new-author')
    createScaffold(directory)
    assert.equal(fs.existsSync(path.join(directory, 'native/crabpad-build.cjs')), false,
      'the repository build profile is not part of generated projects')
    const pipeline = 'build/build-pipeline.cjs'
    assert.deepEqual(fs.readFileSync(path.join(directory, 'native', pipeline)),
      fs.readFileSync(path.join(root, 'packages/crabpad-sdk', pipeline)), 'starter exports the SDK build pipeline byte-for-byte')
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
  const directory = fs.mkdtempSync(path.join(testTempRoot(root), 'starter-existing-'))
  fs.writeFileSync(path.join(directory, 'keep.txt'), 'user file')
  assert.throws(() => createScaffold(directory), /exist|empty|overwrite/i)
  assert.deepEqual(fs.readdirSync(directory), ['keep.txt'])
  assert.equal(fs.readFileSync(path.join(directory, 'keep.txt'), 'utf8'), 'user file')
})
