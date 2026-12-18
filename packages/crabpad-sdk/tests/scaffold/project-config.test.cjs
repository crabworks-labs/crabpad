'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { testTempRoot } = require('../helpers/project-temp.cjs')

const ROOT = path.resolve(__dirname, '../../../..')

function fixture(t) {
  const directory = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'project-config-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  fs.mkdirSync(path.join(directory, 'src'))
  fs.writeFileSync(path.join(directory, 'src/crabpad.vue'), '<template><main /></template>')
  fs.writeFileSync(path.join(directory, 'src/crabpad.js'), 'export default { render() {} }')
  return directory
}

test('project config accepts Vue SFC and JavaScript component entry files', t => {
  const directory = fixture(t)
  const { loadProjectConfig } = require('../../project/project-config.cjs')
  for (const entry of ['src/crabpad.vue', 'src/crabpad.js']) {
    fs.writeFileSync(path.join(directory, 'crabpad.config.cjs'), `module.exports = { entry: ${JSON.stringify(entry)}, title: 'CrabPad', width: 960 }`)
    const result = loadProjectConfig(directory)
    assert.equal(result.entryFile, path.join(directory, entry))
    assert.equal(result.config.title, 'CrabPad')
    assert.equal(result.config.width, 960)
  }
})

test('project config reloads changed entry values and rejects unsafe or unsupported entries', t => {
  const directory = fixture(t)
  const { loadProjectConfig } = require('../../project/project-config.cjs')
  const configFile = path.join(directory, 'crabpad.config.cjs')
  fs.writeFileSync(configFile, "module.exports = { entry: 'src/crabpad.vue' }")
  assert.equal(loadProjectConfig(directory).config.entry, 'src/crabpad.vue')
  fs.writeFileSync(configFile, "module.exports = { entry: 'src/crabpad.js' }")
  assert.equal(loadProjectConfig(directory).config.entry, 'src/crabpad.js')
  for (const entry of ['../outside.vue', path.join(directory, 'src/crabpad.js'), 'C:outside.vue', 'src/not-a-vue-component.ts']) {
    fs.writeFileSync(configFile, `module.exports = { entry: ${JSON.stringify(entry)} }`)
    assert.throws(() => loadProjectConfig(directory), /Invalid author entry/)
  }
})

test('existing projects may keep native.config.json as their project config', t => {
  const directory = fixture(t)
  fs.writeFileSync(path.join(directory, 'native.config.json'), JSON.stringify({ entry: 'src/crabpad.js', title: 'Legacy', width: 720 }))
  const { loadProjectConfig } = require('../../project/project-config.cjs')
  const result = loadProjectConfig(directory)
  assert.equal(path.basename(result.configFile), 'native.config.json')
  assert.equal(result.entryFile, path.join(directory, 'src/crabpad.js'))
  assert.equal(result.config.title, 'Legacy')
})

test('project config validates structured window options and rejects invalid constraints', t => {
  const directory = fixture(t)
  const { loadProjectConfig } = require('../../project/project-config.cjs')
  const configFile = path.join(directory, 'crabpad.config.cjs')
  fs.writeFileSync(configFile, `module.exports = {
    entry: 'src/crabpad.vue',
    window: {
      title: 'Desktop App',
      width: 1280,
      height: 720,
      minWidth: 640,
      minHeight: 480,
      maxWidth: 1920,
      maxHeight: 1080,
      resizable: true,
      decorations: false,
      maximized: false,
      alwaysOnTop: true,
      visible: true,
      center: true,
    },
  }`)
  const loaded = loadProjectConfig(directory)
  assert.equal(loaded.config.window.decorations, false)
  assert.equal(loaded.config.window.center, true)

  for (const badWindow of [
    '[]',
    '{ width: 100 }',
    '{ minWidth: 900, maxWidth: 600 }',
    '{ decorations: "no" }',
    '{ title: "bad\\x00title" }',
  ]) {
    fs.writeFileSync(configFile, `module.exports = { entry: 'src/crabpad.vue', window: ${badWindow} }`)
    assert.throws(() => loadProjectConfig(directory), /Invalid (project config|window)/)
  }

  fs.writeFileSync(configFile, `module.exports = { entry: 'src/crabpad.vue', app: { identifier: 'com.acme.demo_1', name: 'Demo', version: '1.0.0' } }`)
  assert.equal(loadProjectConfig(directory).config.app.identifier, 'com.acme.demo_1')
  for (const badId of ['""', '".."', '"a..b"', '".hidden"', '"bad/path"', '"bad space"']) {
    fs.writeFileSync(configFile, `module.exports = { entry: 'src/crabpad.vue', app: { identifier: ${badId} } }`)
    assert.throws(() => loadProjectConfig(directory), /Invalid app\.identifier/)
  }

  fs.writeFileSync(path.join(directory, 'src/icon.png'), Buffer.from([137, 80, 78, 71]))
  fs.writeFileSync(configFile, `module.exports = { entry: 'src/crabpad.vue', window: { icon: 'src/icon.png' } }`)
  assert.equal(loadProjectConfig(directory).iconFile, path.join(directory, 'src/icon.png'))
  for (const badIcon of ['"../escape.png"', '"src/missing.png"', '"src/crabpad.vue"']) {
    fs.writeFileSync(configFile, `module.exports = { entry: 'src/crabpad.vue', window: { icon: ${badIcon} } }`)
    assert.throws(() => loadProjectConfig(directory), /Invalid window\.icon/)
  }

  fs.writeFileSync(configFile, `module.exports = {
    entry: 'src/crabpad.vue',
    capabilities: ['window', 'windows', 'events', 'app', 'invoke:math', 'invoke:plugin.echo'],
    bundle: { binaryName: 'acme-notes', publisher: 'Acme Corp', targets: ['windows-inno', 'macos-app'] },
  }`)
  const capCfg = loadProjectConfig(directory).config
  assert.equal(capCfg.capabilities.length, 6)
  assert.equal(capCfg.bundle.binaryName, 'acme-notes')

  for (const badCap of ['["unknown"]', '["invoke:../bad"]', '"window"']) {
    fs.writeFileSync(configFile, `module.exports = { entry: 'src/crabpad.vue', capabilities: ${badCap} }`)
    assert.throws(() => loadProjectConfig(directory), /Invalid (project config|capability)/)
  }
  for (const badBundle of ['{ binaryName: "../evil" }', '{ targets: ["invalid-target"] }', '[]']) {
    fs.writeFileSync(configFile, `module.exports = { entry: 'src/crabpad.vue', bundle: ${badBundle} }`)
    assert.throws(() => loadProjectConfig(directory), /Invalid (project config|bundle)/)
  }
})
