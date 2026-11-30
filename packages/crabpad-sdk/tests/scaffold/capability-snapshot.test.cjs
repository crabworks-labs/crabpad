const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const hash = value => require('node:crypto').createHash('sha256').update(value).digest('hex')
const root = path.resolve(__dirname, '../../../..')
const framework = require('../../export/framework-capabilities.cjs')
const css = require('../../export/css-capabilities.cjs')
const generator = fs.readFileSync(path.join(root, 'packages/crabpad-sdk/export/create-scaffold.cjs'), 'utf8')

// Isolate only I/O to inject a deterministic edit between validation and copying.
// This is a generator byte-binding contract, not real starter/license acceptance.
function copyWithConcurrentEdit(name) {
  const destination = path.join(testTempRoot(root), 'capability-snapshot-unit/starter')
  const source = path.join(root, 'packages/crabpad-sdk/export', name)
  const target = path.join(destination, 'native', name)
  const materials = new Map([
    [framework.FRAMEWORK_CAPABILITIES_PATH, fs.readFileSync(framework.FRAMEWORK_CAPABILITIES_PATH)],
    [css.CSS_CAPABILITIES_PATH, fs.readFileSync(css.CSS_CAPABILITIES_PATH)],
  ])
  const validatedBytes = Buffer.from(materials.get(source))
  const files = new Map()
  const directories = new Set()
  const licenseBoundary = new Error('STOP_AT_REAL_LICENSE_BOUNDARY')
  let edited = false
  const normalize = file => path.resolve(String(file))
  const bytes = file => {
    const key = normalize(file)
    return Buffer.from(files.get(key) || materials.get(key) || Buffer.from('fixture:' + key))
  }
  const write = (file, value) => {
    const key = normalize(file)
    if (files.has(key)) throw new Error('Output already exists: ' + key)
    files.set(key, Buffer.from(value))
  }
  const io = {
    constants: { COPYFILE_EXCL: 1 },
    existsSync(file) {
      const key = normalize(file)
      return key === destination || key.startsWith(destination + path.sep)
        ? files.has(key) || directories.has(key) : true
    },
    lstatSync(file) {
      const directory = normalize(file) === path.join(root, 'packages/crabpad-sdk/templates/vue')
      return { isSymbolicLink: () => false, isDirectory: () => directory, isFile: () => !directory }
    },
    readdirSync: () => [],
    mkdirSync(file) {
      if (!edited) {
        const invalid = JSON.parse(materials.get(source).toString('utf8'))
        invalid.renderer.externalChrome = true
        materials.set(source, Buffer.from(JSON.stringify(invalid)))
        edited = true
      }
      directories.add(normalize(file))
    },
    readFileSync(file, encoding) {
      const value = bytes(file)
      return encoding ? value.toString(encoding) : value
    },
    copyFileSync(from, to) { write(to, bytes(from)) },
    writeFileSync: write,
    unlinkSync(file) { files.delete(normalize(file)) },
  }
  const frameworkApi = { ...framework, loadFrameworkCapabilities(file = framework.FRAMEWORK_CAPABILITIES_PATH) {
    return framework.validateFrameworkCapabilities(JSON.parse(io.readFileSync(file, 'utf8')))
  } }
  const cssApi = { ...css, loadCssCapabilities(file = css.CSS_CAPABILITIES_PATH) {
    return css.validateCssCapabilities(JSON.parse(io.readFileSync(file, 'utf8')))
  } }
  const localRequire = id => {
    if (id === 'node:fs') return io
    if (id === 'node:path') return path
    if (id === './framework-capabilities.cjs') return frameworkApi
    if (id === './css-capabilities.cjs') return cssApi
    // Provenance preflight runs before the capability snapshot; this race unit
    // isolates it (no real generated materials are read or certified here).
    if (id === '../licenses/generated-materials.cjs') return { readGeneratedMaterials: () => ({ contents: new Map(), companion: { inputs: [] } }) }
    if (id === './cargo-licenses.cjs') return { cargoPackages() { throw licenseBoundary } }
    throw new Error('Unexpected generator dependency: ' + id)
  }
  const module = { exports: {} }
  vm.runInNewContext(generator, { require: localRequire, module, __dirname: path.join(root, 'packages/crabpad-sdk/export'), process: { env: {} }, Buffer },
    { filename: 'create-scaffold.cjs' })
  assert.throws(() => module.exports.createScaffold(destination), error => error === licenseBoundary)
  assert.equal(edited, true, 'race control must actually change the source after validation')
  assert.notDeepEqual(materials.get(source), validatedBytes, 'changed source must differ from the validated input')
  assert.equal(files.has(path.join(destination, 'INCOMPLETE.txt')), true, 'unit isolation must not certify real license capture')
  assert.equal(hash(files.get(target)), hash(validatedBytes), name + ' output must bind to the validated bytes, not a later disk read')
}

for (const name of ['framework-capabilities.json', 'css-capabilities.json']) {
  test('starter copies validated capability bytes despite a concurrent edit: ' + name, () => copyWithConcurrentEdit(name))
}
