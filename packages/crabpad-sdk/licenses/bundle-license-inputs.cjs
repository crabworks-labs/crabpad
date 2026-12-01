'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { sha256 } = require('./cargo-source.cjs')
const BUNDLES = Object.freeze(['app-bundle.cjs', 'app-full-bundle.cjs', 'chrome-bundle.cjs'])
const INPUTS_PATH = 'app-esbuild-inputs.json'
const hex = /^[a-f0-9]{64}$/
const portable = name => typeof name === 'string' && name && !/[:\\\x00-\x1f]/.test(name)
  && name.split('/').every(part => part !== '' && part !== '..' && part !== '.')

const serializableInput = name => portable(name.replace(/^vue-(?:script|template):/, ''))

function captureBundleInputs(metadata, contents) {
  const { absWorkingDir, buildId, bundleSha256, inputs } = metadata
  // Vue virtual files embed an absolute path. Preserve their namespace, not checkout identity.
  const names = Object.keys(inputs).map(name => {
    const namespace = /^vue-(?:script|template):/.exec(name)?.[0] ?? ''
    const file = name.slice(namespace.length)
    const relative = path.isAbsolute(file) ? path.relative(absWorkingDir, file) : file
    return namespace + relative.split(path.sep).join('/')
  }).sort()
  const bytes = Buffer.from(JSON.stringify({ buildId, bundleSha256, inputs: names }) + '\n')
  contents.set(INPUTS_PATH, bytes)
  return { path: INPUTS_PATH, sha256: sha256(bytes), inputCount: names.length }
}
function verifyBundleInputs(reference, contents, buildId, directory) {
  const bytes = contents.get(INPUTS_PATH)
  if (!bytes || reference?.path !== INPUTS_PATH || sha256(bytes) !== reference.sha256) throw new Error('Application esbuild input evidence mismatch')
  const value = JSON.parse(bytes.toString('utf8'))
  if (value.buildId !== buildId || !Array.isArray(value.inputs) || !value.inputs.length
      || value.inputs.length !== reference.inputCount || Object.keys(value.bundleSha256 ?? {}).sort().join(',') !== BUNDLES.join(',')
      || !value.inputs.every((name, i) => typeof name === 'string' && serializableInput(name) && (i === 0 || name > value.inputs[i - 1]))) {
    throw new Error('Invalid application esbuild input evidence')
  }
  for (const name of BUNDLES) {
    if (!hex.test(value.bundleSha256[name] ?? '') || directory && sha256(fs.readFileSync(path.join(directory, name))) !== value.bundleSha256[name]) {
      throw new Error(`Application esbuild evidence mismatch: ${name}`)
    }
  }
}
module.exports = { BUNDLES, captureBundleInputs, verifyBundleInputs }
