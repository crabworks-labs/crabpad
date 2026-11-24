const fs = require('node:fs')
const path = require('node:path')

const ROOT = path.resolve(__dirname, '../../..')
const CSS_CAPABILITIES_PATH = path.join(ROOT, 'tools/css-capabilities.json')
const REQUIRED_IDS = Object.freeze([
  'box-model',
  'flex-grid',
  'shadows',
  'transitions',
  'messages',
  'notifications',
  'scoped-styles',
  'browser-parity',
])
const STATUS_POLICY = Object.freeze({
  'box-model': { status: 'bounded', supportScope: 'renderer-subset' },
  'flex-grid': { status: 'bounded', supportScope: 'renderer-subset' },
  shadows: { status: 'targeted', supportScope: 'evidence-scoped' },
  transitions: { status: 'targeted', supportScope: 'evidence-scoped' },
  messages: { status: 'targeted', supportScope: 'evidence-scoped' },
  notifications: { status: 'targeted', supportScope: 'evidence-scoped' },
  'scoped-styles': { status: 'bounded', supportScope: 'renderer-subset' },
  'browser-parity': { status: 'unsupported', supportScope: 'not-certified' },
})
const STATUSES = new Set(['bounded', 'targeted', 'unsupported'])
const SCOPES = new Set(['renderer-subset', 'evidence-scoped', 'not-certified'])

function invalid(details) {
  throw new Error('CSS capability matrix invalid: ' + details)
}

function isRecord(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

function nonEmptyString(value) {
  return typeof value === 'string' && value.trim().length > 0
}

function stringArray(value, field, id) {
  if (!Array.isArray(value) || value.some(item => !nonEmptyString(item))) {
    invalid(id + ' ' + field + ' must be an array of non-empty strings')
  }
}

function validateCssCapabilities(matrix) {
  if (!isRecord(matrix)) invalid('root must be an object')
  if (matrix.kind !== 'crabpad-css-capabilities') invalid('kind must be crabpad-css-capabilities')
  if (matrix.schemaVersion !== 1) invalid('schemaVersion must be 1')
  if (!isRecord(matrix.renderer) || matrix.renderer.id !== 'crabpad-vline' || matrix.renderer.externalChrome !== false) {
    invalid('renderer must declare crabpad-vline with externalChrome=false')
  }
  if (!Array.isArray(matrix.capabilities)) invalid('capabilities must be an array')

  const seen = new Set()
  for (const entry of matrix.capabilities) {
    if (!isRecord(entry)) invalid('every capability entry must be an object')
    if (!nonEmptyString(entry.id)) invalid('every capability entry needs an id')
    if (seen.has(entry.id)) invalid('duplicate capability id ' + entry.id)
    seen.add(entry.id)
    if (!Object.prototype.hasOwnProperty.call(STATUS_POLICY, entry.id)) invalid('capability id ' + entry.id + ' is not in the allowlist')
    if (!nonEmptyString(entry.label)) invalid(entry.id + ' needs a label')
    if (!STATUSES.has(entry.status)) invalid(entry.id + ' has an unknown status')
    if (!SCOPES.has(entry.supportScope)) invalid(entry.id + ' has an unknown supportScope')
    stringArray(entry.authorFormats, 'authorFormats', entry.id)
    stringArray(entry.evidence, 'evidence', entry.id)
    stringArray(entry.limitations, 'limitations', entry.id)

    const policy = STATUS_POLICY[entry.id]
    if (entry.status !== policy.status) invalid(entry.id + ' status must remain ' + policy.status + ' until its evidence boundary changes')
    if (entry.supportScope !== policy.supportScope) invalid(entry.id + ' supportScope must remain ' + policy.supportScope)
    if (entry.status === 'unsupported') {
      if (entry.evidence.length !== 0) invalid(entry.id + ' unsupported entry cannot claim evidence')
      if (!nonEmptyString(entry.reason)) invalid(entry.id + ' needs an unsupported reason')
    } else {
      if (entry.evidence.length === 0) invalid(entry.id + ' needs direct evidence')
      if (entry.limitations.length === 0) invalid(entry.id + ' needs explicit limitations')
    }
  }

  if (matrix.capabilities.length !== REQUIRED_IDS.length) {
    invalid('capabilities must contain exactly ' + REQUIRED_IDS.length + ' entries and include every required capability id')
  }
  for (const id of REQUIRED_IDS) if (!seen.has(id)) invalid('required capability ' + id + ' is missing')
  return matrix
}

function loadCssCapabilities(file = CSS_CAPABILITIES_PATH) {
  let matrix
  try {
    matrix = JSON.parse(fs.readFileSync(file, 'utf8'))
  } catch (error) {
    throw new Error('CSS capability matrix unreadable: ' + error.message, { cause: error })
  }
  return validateCssCapabilities(matrix)
}

function cssCapability(id, matrix = loadCssCapabilities()) {
  validateCssCapabilities(matrix)
  const entry = matrix.capabilities.find(candidate => candidate.id === id)
  if (entry) return entry
  return {
    id,
    label: id,
    status: 'unsupported',
    supportScope: 'not-certified',
    authorFormats: [],
    evidence: [],
    reason: 'CSS capability ' + id + ' is not listed in the capability matrix and is not certified.',
    limitations: ['Do not infer CSS support from an unlisted property, selector, or browser result.'],
  }
}

module.exports = {
  CSS_CAPABILITIES_PATH,
  REQUIRED_IDS,
  loadCssCapabilities,
  validateCssCapabilities,
  cssCapability,
}
