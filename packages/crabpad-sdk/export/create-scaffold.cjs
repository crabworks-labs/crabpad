const fs = require('node:fs')
const path = require('node:path')
const ROOT = path.resolve(__dirname, '../../..')
const { FRAMEWORK_CAPABILITIES_PATH, validateFrameworkCapabilities } = require('./framework-capabilities.cjs')
const { CSS_CAPABILITIES_PATH, validateCssCapabilities } = require('./css-capabilities.cjs')
const hash = value => require('node:crypto').createHash('sha256').update(value).digest('hex')
function generatedProblem(code, subject, expected, actual) {
  const issue = { kind: 'generated', code, componentPath: 'components.tbl', subject, expected, actual }
  return Object.assign(new Error(code + ': ' + subject + '; expected=' + JSON.stringify(expected) + '; actual=' + JSON.stringify(actual)), issue, { issues: [issue] })
}


function capabilitySnapshot(file, validate, label) {
  let bytes, matrix
  try {
    bytes = fs.readFileSync(file)
    matrix = JSON.parse(bytes.toString('utf8'))
  } catch (error) {
    throw new Error(label + ' capability matrix unreadable: ' + error.message, { cause: error })
  }
  validate(matrix)
  return bytes
}

const productLicenseInputs = new Set(['crabpad-distribution-approval.json', 'asset-license-sources.json', 'redistributed']
  .map(name => path.join(ROOT, 'assets', 'licenses', name)))
function copyTree(source, destination, snapshots, copied, { overwrite = false } = {}) {
  if (productLicenseInputs.has(source)) return
  const stat = fs.lstatSync(source)
  if (stat.isSymbolicLink()) throw new Error(`Linked starter source: ${source}`)
  if (stat.isDirectory()) {
    fs.mkdirSync(destination, { recursive: true })
    for (const name of fs.readdirSync(source)) copyTree(path.join(source, name), path.join(destination, name), snapshots, copied, { overwrite })
  } else if (stat.isFile()) {
    fs.mkdirSync(path.dirname(destination), { recursive: true })
    const snapshot = snapshots.get(source), value = snapshot || fs.readFileSync(source)
    if (snapshot) fs.writeFileSync(destination, snapshot, { flag: overwrite ? 'w' : 'wx' })
    else fs.copyFileSync(source, destination, overwrite ? 0 : fs.constants.COPYFILE_EXCL)
    copied.set(destination, { source, value })
    const actual = fs.readFileSync(destination)
    if (!value.equals(actual)) throw new Error(`Starter copy mismatch: ${destination}`)
  } else throw new Error(`Unsupported starter input: ${source}`)
}

const VALID_TEMPLATES = new Set(['blank', 'vue', 'desktop-shell'])
function normalizeTemplate(template = 'blank') {
  const value = String(template || 'blank').trim()
  if (!VALID_TEMPLATES.has(value)) {
    throw new Error(`Unsupported starter template: ${value}; expected blank or desktop-shell`)
  }
  return value === 'vue' ? 'blank' : value
}

// The starter is assembled from the template, the SDK tooling sources and the prebuilt native
// runtime. Third-party license texts for the starter's own dependencies are captured from the
// Cargo package graph (cargo-licenses) and from the npm lockfile at package time; the compiled
// component table (components.tbl) is an ordinary build output of the UI compile step.
function createScaffold(directory, options = {}) {
  directory = path.resolve(directory)
  const template = normalizeTemplate(options.template)
  if (fs.existsSync(directory)) throw new Error(`Output already exists; refusing overwrite: ${directory}`)
  const componentSource = path.join(ROOT, 'backend/crates/crabpad-runtime/src/vline/native-naive.tbl')
  const componentBytes = fs.readFileSync(componentSource)
  const target = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
  const sources = [
    ['packages/crabpad-sdk/templates/vue', ''],
    ['packages/crabpad-sdk/export/framework-capabilities.json', 'native/framework-capabilities.json'],
    ['packages/crabpad-sdk/export/css-capabilities.json', 'native/css-capabilities.json'],
    ...['build', 'testing', 'project', 'licenses', 'vue-native'].map(name =>
      [`packages/crabpad-sdk/${name}`, `native/${name}`]),
    ['assets/licenses', 'native/assets/licenses'],
    ['ui/src/components/native/index.ts', 'native/ui/src/components/native/index.ts'],
    [path.join(target, 'release/crabpad-native.exe'), 'native/crabpad-native.exe'],
    [path.join(target, 'release/crabpad-stylec.exe'), 'native/crabpad-stylec.exe'],
    [componentSource, 'native/components.tbl'],
    ['assets/fonts', 'native/fonts'],
  ]
  const overlays = template === 'desktop-shell'
    ? [['packages/crabpad-sdk/templates/desktop-shell', '']]
    : []
  for (const [from] of [...sources, ...overlays]) if (!fs.existsSync(path.resolve(ROOT, from))) throw new Error(`Required starter input missing: ${from}; build runtime first`)
  const copied = new Map()
  const snapshots = new Map([
    [componentSource, componentBytes],
    [FRAMEWORK_CAPABILITIES_PATH, capabilitySnapshot(FRAMEWORK_CAPABILITIES_PATH, validateFrameworkCapabilities, 'Framework')],
    [CSS_CAPABILITIES_PATH, capabilitySnapshot(CSS_CAPABILITIES_PATH, validateCssCapabilities, 'CSS')],
  ])
  fs.mkdirSync(path.dirname(directory), { recursive: true })
  fs.mkdirSync(directory)
  fs.writeFileSync(path.join(directory, 'INCOMPLETE.txt'), 'Starter generation incomplete\n', { flag: 'wx' })
  for (const [from, to] of sources) copyTree(path.resolve(ROOT, from), path.join(directory, to), snapshots, copied)
  for (const [from, to] of overlays) copyTree(path.resolve(ROOT, from), path.join(directory, to), snapshots, copied, { overwrite: true })
  const packages = require('./cargo-licenses.cjs').cargoPackages(ROOT)
  require('../licenses/license-materials.cjs').captureCargo({ packages, runtime: path.join(directory, 'native/crabpad-native.exe'),
    directory: path.join(directory, 'native/cargo-licenses') })
  const checkCopies = () => {
    for (const [destination, item] of copied) {
      for (const file of [item.source, destination]) {
        let actual
        try {
          if (!fs.lstatSync(file).isFile() || fs.lstatSync(file).isSymbolicLink()) throw new Error('not a plain file')
          actual = fs.readFileSync(file)
        } catch (error) {
          throw new Error('Starter copy mismatch: ' + file + ': ' + error.message)
        }
        if (!actual.equals(item.value)) throw new Error('Starter copy mismatch: ' + file)
      }
    }
  }
  checkCopies()
  const componentCopy = path.join(directory, 'native/components.tbl')
  if (hash(fs.readFileSync(componentCopy)) !== hash(componentBytes)) throw generatedProblem('GENERATED_COPY_HASH_MISMATCH', 'native/components.tbl', hash(componentBytes), hash(fs.readFileSync(componentCopy)))
  // Removing the marker is the commit point; no fallible I/O follows it.
  fs.unlinkSync(path.join(directory, 'INCOMPLETE.txt'))
  return directory
}

module.exports = { createScaffold }
if (require.main === module) {
  try {
    if (process.argv.length !== 3) throw new Error('Usage: node packages/crabpad-sdk/export/create-scaffold.cjs <new-directory>')
    console.log(`starter: created ${createScaffold(process.argv[2])}`)
  } catch (error) { console.error(`starter: FAIL ${error.message}`); process.exitCode = 1 }
}
