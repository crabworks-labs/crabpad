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
