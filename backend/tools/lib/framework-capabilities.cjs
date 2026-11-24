const fs = require('node:fs')
const path = require('node:path')

const ROOT = path.resolve(__dirname, '../../..')
const FRAMEWORK_CAPABILITIES_PATH = path.join(ROOT, 'tools/framework-capabilities.json')
const REQUIRED_IDS = Object.freeze(['vue', 'naive-ui', 'react', 'preact', 'svelte', 'angular'])
const UNSUPPORTED_IDS = new Set(['react', 'preact', 'svelte', 'angular'])
const STATUSES = new Set(['supported', 'targeted', 'unsupported'])
const SCOPES = new Set(['renderer-subset', 'adapter-scoped', 'not-certified'])

function invalid(details) {
  throw new Error('Framework capability matrix invalid: ' + details)
}

function isRecord(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

function nonEmptyString(value) {
  return typeof value === 'string' && value.trim().length > 0
}

function validateFrameworkCapabilities(matrix) {
  if (!isRecord(matrix)) invalid('root must be an object')
  if (matrix.kind !== 'crabpad-framework-capabilities') invalid('kind must be crabpad-framework-capabilities')
  if (matrix.schemaVersion !== 1) invalid('schemaVersion must be 1')
  if (!isRecord(matrix.renderer) || matrix.renderer.id !== 'crabpad-vline' || matrix.renderer.externalChrome !== false) {
    invalid('renderer must declare crabpad-vline with externalChrome=false')
  }
  if (!Array.isArray(matrix.frameworks)) invalid('frameworks must be an array')

  const seen = new Set()
  for (const entry of matrix.frameworks || []) {
    if (!isRecord(entry)) invalid('every framework entry must be an object')
    if (!nonEmptyString(entry.id)) invalid('every framework entry needs an id')
    if (seen.has(entry.id)) invalid('duplicate framework id ' + entry.id)
    seen.add(entry.id)
    if (!REQUIRED_IDS.includes(entry.id)) invalid('framework id ' + entry.id + ' is not in the allowlist')
    if (!nonEmptyString(entry.label)) invalid(entry.id + ' needs a label')
    if (!STATUSES.has(entry.status)) invalid(entry.id + ' has an unknown status')
    if (!SCOPES.has(entry.supportScope)) invalid(entry.id + ' has an unknown supportScope')
    if (!Array.isArray(entry.authorFormats) || entry.authorFormats.some(value => typeof value !== 'string')) invalid(entry.id + ' authorFormats must be an array of strings')
    if (!Array.isArray(entry.evidence) || entry.evidence.some(value => !nonEmptyString(value))) invalid(entry.id + ' evidence must be an array of paths')
    if (!Array.isArray(entry.limitations) || entry.limitations.some(value => !nonEmptyString(value))) invalid(entry.id + ' limitations must be an array of strings')

    if (entry.status === 'supported') {
      if (entry.id !== 'vue' || entry.supportScope !== 'renderer-subset') invalid('only Vue may be supported in the renderer-subset')
      if (!nonEmptyString(entry.compilerAdapter) || !nonEmptyString(entry.runtimeAdapter)) invalid(entry.id + ' needs compiler/runtime adapters')
      if (entry.evidence.length === 0) invalid(entry.id + ' needs direct evidence')
    } else if (entry.status === 'targeted') {
      if (entry.id !== 'naive-ui' || entry.supportScope !== 'adapter-scoped') invalid('only naive-ui may be targeted in the adapter-scoped matrix')
      if (!nonEmptyString(entry.compilerAdapter) || !nonEmptyString(entry.runtimeAdapter)) invalid(entry.id + ' needs compiler/runtime adapters')
      if (entry.evidence.length === 0) invalid(entry.id + ' needs direct evidence')
    } else {
      if (!UNSUPPORTED_IDS.has(entry.id) || entry.supportScope !== 'not-certified') invalid(entry.id + ' unsupported entry has an invalid scope')
      if (entry.evidence.length !== 0) invalid(entry.id + ' unsupported entry cannot claim evidence')
      if (entry.compilerAdapter !== null || entry.runtimeAdapter !== null) invalid(entry.id + ' unsupported entry cannot claim adapters')
      if (!nonEmptyString(entry.reason)) invalid(entry.id + ' needs an unsupported reason')
    }
  }

  if (matrix.frameworks.length !== REQUIRED_IDS.length) {
    invalid('frameworks must contain exactly ' + REQUIRED_IDS.length + ' entries and include every required framework id')
  }
  for (const id of REQUIRED_IDS) if (!seen.has(id)) invalid('required framework ' + id + ' is missing')
  return matrix
}

function loadFrameworkCapabilities(file = FRAMEWORK_CAPABILITIES_PATH) {
  let matrix
  try {
    matrix = JSON.parse(fs.readFileSync(file, 'utf8'))
  } catch (error) {
    throw new Error('Framework capability matrix unreadable: ' + error.message, { cause: error })
  }
  return validateFrameworkCapabilities(matrix)
}

function frameworkCapability(id, matrix = loadFrameworkCapabilities()) {
  validateFrameworkCapabilities(matrix)
  const entry = matrix.frameworks.find(candidate => candidate.id === id)
  if (entry) return entry
  return {
    id,
    label: id,
    status: 'unsupported',
    supportScope: 'not-certified',
    authorFormats: [],
    compilerAdapter: null,
    runtimeAdapter: null,
    evidence: [],
    reason: 'Framework ' + id + ' is not listed in the capability matrix and is not certified.',
    limitations: ['Do not infer support from a generic JavaScript or JSX loader.']
  }
}

module.exports = {
  FRAMEWORK_CAPABILITIES_PATH,
  REQUIRED_IDS,
  loadFrameworkCapabilities,
  validateFrameworkCapabilities,
  frameworkCapability
}
