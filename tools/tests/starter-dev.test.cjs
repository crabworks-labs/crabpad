const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { cargoTestTarget } = require('./helpers/cargo-target.cjs')
const { createScaffold } = require('../create-scaffold.cjs')
const root = path.resolve(__dirname, '../..')

test('starter dev build seals template patches separately from script identity', t => {
  const parent = fs.mkdtempSync(path.join(root, 'target/tmp/starter-dev-'))
  const project = path.join(parent, 'page')
  createScaffold(project)
  const generations = []
  const build = () => {
    const result = spawnSync(process.execPath, [path.join(project, 'native/cli.cjs'), 'build', '--dev'], {
      cwd: parent, encoding: 'utf8', timeout: 120000,
      env: { ...process.env, CRABPAD_NODE_MODULES: path.join(root, 'ui/node_modules') },
    })
    assert.equal(result.status, 0, result.stderr || result.stdout)
    const generation = fs.readFileSync(path.join(project, 'target/current.txt'), 'utf8').trim()
    const output = path.join(project, 'target/build', generation)
    generations.push(output)
    assert.ok(fs.existsSync(path.join(output, 'dev.json')), 'dev build must seal structured update identity')
    return JSON.parse(fs.readFileSync(path.join(output, 'dev.json'), 'utf8'))
  }
  const original = build()
  const app = path.join(project, 'src/App.vue')
  fs.writeFileSync(app, fs.readFileSync(app, 'utf8').replace('Count:', 'Updated count:').replace('<h1>Native Vue</h1>', '<h1>Updated native title</h1>'))
  const template = build()
  assert.equal(original.revision, 1)
  assert.ok(original.sessionId)
  assert.notEqual(original.sessionId, template.sessionId, 'separate CLI invocations start independent dev sessions')
  assert.equal(template.scriptHash, original.scriptHash, 'template changes preserve script identity')
  assert.notEqual(template.templatesHash, original.templatesHash)
  assert.ok(template.patches.every(patch => patch.id && patch.code.includes('render')))
  fs.writeFileSync(app, fs.readFileSync(app, 'utf8').replace('ref(0)', 'ref(10)'))
  const script = build()
  assert.notEqual(script.scriptHash, template.scriptHash)
  const rust = fs.readFileSync(path.join(root, 'tools/fixtures/starter-hmr.rs'), 'utf8')
  const crate = path.join(parent, 'probe')
  fs.mkdirSync(path.join(crate, 'tests'), { recursive: true })
  fs.writeFileSync(path.join(crate, 'Cargo.toml'), `[package]\nname="starter-hmr-probe"\nversion="0.0.0"\nedition="2024"\n[workspace]\n[dependencies]\ncrabpad-runtime={path=${JSON.stringify(path.join(root, 'crates/crabpad-runtime').replace(/\\/g, '/'))}}\nserde_json="1"\n`)
  fs.writeFileSync(path.join(crate, 'tests/hmr.rs'), rust)
  fs.copyFileSync(path.join(root, 'Cargo.lock'), path.join(crate, 'Cargo.lock'))
  const probe = spawnSync('cargo', ['test', '--offline', '--release', '--manifest-path', path.join(crate, 'Cargo.toml'), '--', '--nocapture'], {
    cwd: root, encoding: 'utf8', timeout: 600000, maxBuffer: 16 * 1024 * 1024,
    env: { ...process.env, CARGO_TARGET_DIR: cargoTestTarget('starter-hmr'), CRABPAD_HMR_FIRST: generations[0], CRABPAD_HMR_SECOND: generations[1], TEMP: path.join(root, 'target/tmp'), TMP: path.join(root, 'target/tmp') },
  })
  fs.writeFileSync(path.join(parent, 'hmr-probe.log'), `${probe.stdout || ''}${probe.stderr || ''}`)
  assert.ifError(probe.error)
  assert.equal(probe.status, 0, probe.stderr || probe.stdout)
  t.diagnostic(`Dev generation evidence=${parent}`)
})
