const { testTempRoot } = require('../helpers/project-temp.cjs')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const test = require('node:test')

const root = path.resolve(__dirname, '../../../..')
const matrixPath = path.join(root, 'packages/crabpad-sdk/export/framework-capabilities.json')
const modulePath = path.join(root, 'packages/crabpad-sdk/export/framework-capabilities.cjs')

function api() {
  assert.ok(fs.existsSync(matrixPath), 'machine-readable framework matrix is required')
  assert.ok(fs.existsSync(modulePath), 'framework matrix validator is required')
  return require(modulePath)
}

test('framework capability matrix certifies only the renderer-supported Vue boundary', () => {
  const { loadFrameworkCapabilities, frameworkCapability } = api()
  const matrix = loadFrameworkCapabilities()
  assert.equal(matrix.schemaVersion, 1)
  assert.equal(matrix.kind, 'crabpad-framework-capabilities')
  assert.deepEqual(matrix.renderer, { id: 'crabpad-vline', externalChrome: false })

  const byId = new Map(matrix.frameworks.map(entry => [entry.id, entry]))
  assert.deepEqual([...byId.keys()].sort(), ['angular', 'naive-ui', 'preact', 'react', 'svelte', 'vue'])

  assert.equal(byId.get('vue').status, 'supported')
  assert.equal(byId.get('vue').supportScope, 'renderer-subset')
  assert.deepEqual(byId.get('vue').authorFormats, ['.vue'])
  assert.ok(byId.get('vue').evidence.length > 0)
  assert.ok(byId.get('vue').compilerAdapter)
  assert.ok(byId.get('vue').runtimeAdapter)

  assert.equal(byId.get('naive-ui').status, 'targeted')
  assert.equal(byId.get('naive-ui').supportScope, 'adapter-scoped')
  assert.ok(byId.get('naive-ui').evidence.length > 0)
  assert.match(byId.get('naive-ui').limitations.join(' '), /not.*generic|repository-local|adapter/i)

  for (const id of ['react', 'preact', 'svelte', 'angular']) {
    assert.equal(byId.get(id).status, 'unsupported', id)
    assert.equal(byId.get(id).supportScope, 'not-certified', id)
    assert.equal(byId.get(id).evidence.length, 0, id)
    assert.ok(byId.get(id).reason, id)
  }

  assert.equal(frameworkCapability('vue', matrix).status, 'supported')
  assert.equal(frameworkCapability('react', matrix).status, 'unsupported')
  const unknown = frameworkCapability('solid', matrix)
  assert.equal(unknown.status, 'unsupported')
  assert.equal(unknown.supportScope, 'not-certified')
  assert.match(unknown.reason, /not listed|not certified/i)
})

test('framework capability validator is fail-closed for malformed or overclaimed matrices', () => {
  const { loadFrameworkCapabilities, validateFrameworkCapabilities } = api()
  const base = loadFrameworkCapabilities()
  const clone = () => JSON.parse(JSON.stringify(base))

  const missingVue = clone()
  missingVue.frameworks = missingVue.frameworks.filter(entry => entry.id !== 'vue')
  assert.throws(() => validateFrameworkCapabilities(missingVue), /required|vue/i)

  const externalChrome = clone()
  externalChrome.renderer.externalChrome = true
  assert.throws(() => validateFrameworkCapabilities(externalChrome), /externalChrome|Chrome/i)

  const noEvidence = clone()
  const vue = noEvidence.frameworks.find(entry => entry.id === 'vue')
  vue.evidence = []
  assert.throws(() => validateFrameworkCapabilities(noEvidence), /evidence/i)

  const duplicate = clone()
  duplicate.frameworks.push({ ...duplicate.frameworks[0] })
  assert.throws(() => validateFrameworkCapabilities(duplicate), /duplicate/i)

  const invented = clone()
  invented.frameworks[0].status = 'supported-by-default'
  assert.throws(() => validateFrameworkCapabilities(invented), /status/i)

  const overclaim = clone()
  const react = overclaim.frameworks.find(entry => entry.id === 'react')
  react.status = 'supported'
  react.supportScope = 'renderer-subset'
  react.evidence = ['tests/build/fake-react.test.cjs']
  react.compilerAdapter = 'fake'
  react.runtimeAdapter = 'fake'
  assert.throws(() => validateFrameworkCapabilities(overclaim), /unsupported|allowlist|vue|framework/i)
})

test('starter creation rejects an invalid matrix before creating output', () => {
  const { createScaffold } = require(path.join(root, 'packages/crabpad-sdk/export/create-scaffold.cjs'))
  const parent = fs.mkdtempSync(path.join(testTempRoot(root), 'framework-capability-create-'))
  const directory = path.join(parent, 'starter')
  const originalReadFileSync = fs.readFileSync
  fs.readFileSync = (file, ...args) => {
    if (path.resolve(String(file)) === matrixPath) {
      return JSON.stringify({
        kind: 'crabpad-framework-capabilities',
        schemaVersion: 1,
        renderer: { id: 'crabpad-vline', externalChrome: true },
        frameworks: [],
      })
    }
    return originalReadFileSync.call(fs, file, ...args)
  }
  try {
    assert.throws(() => createScaffold(directory), /externalChrome|Chrome/i)
    assert.equal(fs.existsSync(directory), false)
  } finally {
    fs.readFileSync = originalReadFileSync
  }
})
