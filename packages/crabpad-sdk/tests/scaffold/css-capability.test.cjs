const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { testTempRoot } = require('../helpers/project-temp.cjs')

const root = path.resolve(__dirname, '../../../..')
const matrixPath = path.join(root, 'packages/crabpad-sdk/export/css-capabilities.json')
const {
  CSS_CAPABILITIES_PATH,
  REQUIRED_IDS,
  loadCssCapabilities,
  validateCssCapabilities,
  cssCapability,
} = require('../../export/css-capabilities.cjs')

const expectedIds = [
  'box-model',
  'flex-grid',
  'shadows',
  'transitions',
  'messages',
  'notifications',
  'scoped-styles',
  'browser-parity',
]

test('CSS capability matrix declares the bounded renderer contract and evidence boundary', () => {
  assert.equal(CSS_CAPABILITIES_PATH, matrixPath)
  assert.deepEqual(REQUIRED_IDS, expectedIds)
  assert.equal(fs.existsSync(matrixPath), true, 'machine-readable CSS capability matrix is required')
  const matrix = loadCssCapabilities()
  assert.equal(matrix.kind, 'crabpad-css-capabilities')
  assert.equal(matrix.schemaVersion, 1)
  assert.deepEqual(matrix.renderer, { id: 'crabpad-vline', externalChrome: false })
  assert.deepEqual(matrix.capabilities.map(entry => entry.id), expectedIds)

  const bounded = cssCapability('box-model', matrix)
  assert.equal(bounded.status, 'bounded')
  assert.equal(bounded.supportScope, 'renderer-subset')
  assert.ok(bounded.evidence.includes('packages/crabpad-sdk/tests/crabpad/acceptance/layout-parity.test.cjs'))

  const targeted = cssCapability('shadows', matrix)
  assert.equal(targeted.status, 'targeted')
  assert.equal(targeted.supportScope, 'evidence-scoped')
  assert.ok(targeted.limitations.some(text => /review|browser|live/i.test(text)))

  const browser = cssCapability('browser-parity', matrix)
  assert.equal(browser.status, 'unsupported')
  assert.equal(browser.supportScope, 'not-certified')
  assert.deepEqual(browser.evidence, [])
  assert.match(browser.reason, /DPR|browser|capture/i)
})

test('CSS matrix validation rejects overclaims, missing evidence, duplicates, and external Chrome', () => {
  const matrix = loadCssCapabilities()
  const clone = () => JSON.parse(JSON.stringify(matrix))

  const overclaim = clone()
  overclaim.capabilities.find(entry => entry.id === 'browser-parity').status = 'bounded'
  assert.throws(() => validateCssCapabilities(overclaim), /browser-parity.*unsupported|not-certified|status/i)

  const missingEvidence = clone()
  missingEvidence.capabilities.find(entry => entry.id === 'transitions').evidence = []
  assert.throws(() => validateCssCapabilities(missingEvidence), /transitions.*evidence/i)

  const duplicate = clone()
  duplicate.capabilities.push({ ...duplicate.capabilities[0] })
  assert.throws(() => validateCssCapabilities(duplicate), /duplicate.*box-model/i)

  const chrome = clone()
  chrome.renderer.externalChrome = true
  assert.throws(() => validateCssCapabilities(chrome), /externalChrome/i)
})

test('starter creation rejects invalid CSS capabilities before attempting output creation', () => {
  const { createScaffold } = require('../../export/create-scaffold.cjs')
  const directory = path.join(testTempRoot(root), 'css-capability-' + require('node:crypto').randomUUID(), 'starter')
  const originalReadFileSync = fs.readFileSync
  const originalMkdirSync = fs.mkdirSync
  fs.readFileSync = (file, ...args) => {
    if (path.resolve(String(file)) === matrixPath) {
      const invalid = JSON.parse(originalReadFileSync.call(fs, file, ...args))
      invalid.renderer.externalChrome = true
      return JSON.stringify(invalid)
    }
    return originalReadFileSync.call(fs, file, ...args)
  }
  fs.mkdirSync = () => { throw new Error('Output creation attempted before CSS capability validation') }
  try {
    assert.throws(() => createScaffold(directory), /CSS capability matrix invalid:.*externalChrome/i)
    assert.equal(fs.existsSync(directory), false)
  } finally {
    fs.readFileSync = originalReadFileSync
    fs.mkdirSync = originalMkdirSync
  }
})

test('unknown CSS capability lookup fails closed without inventing evidence', () => {
  const result = cssCapability('arbitrary-filter', loadCssCapabilities())
  assert.equal(result.status, 'unsupported')
  assert.equal(result.supportScope, 'not-certified')
  assert.deepEqual(result.evidence, [])
  assert.equal(result.reason, 'CSS capability arbitrary-filter is not listed in the capability matrix and is not certified.')
})
