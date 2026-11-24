const fs = require('node:fs')
const path = require('node:path')
const ROOT = path.resolve(__dirname, '../..')
const { FRAMEWORK_CAPABILITIES_PATH, validateFrameworkCapabilities } = require('./lib/framework-capabilities.cjs')
const { CSS_CAPABILITIES_PATH, validateCssCapabilities } = require('./lib/css-capabilities.cjs')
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

function copyTree(source, destination, snapshots, copied, generatedSources) {
  const stat = fs.lstatSync(source)
  if (stat.isSymbolicLink()) throw new Error(`Linked starter source: ${source}`)
  if (stat.isDirectory()) {
    fs.mkdirSync(destination, { recursive: true })
    for (const name of fs.readdirSync(source)) copyTree(path.join(source, name), path.join(destination, name), snapshots, copied, generatedSources)
  } else if (stat.isFile()) {
    fs.mkdirSync(path.dirname(destination), { recursive: true })
    const snapshot = snapshots.get(source), value = snapshot || fs.readFileSync(source)
    if (snapshot) fs.writeFileSync(destination, snapshot, { flag: 'wx' })
    else fs.copyFileSync(source, destination, fs.constants.COPYFILE_EXCL)
    copied.set(destination, { source, value })
    const actual = fs.readFileSync(destination)
    if (!value.equals(actual)) {
      if (generatedSources.has(source)) throw generatedProblem('GENERATED_COPY_HASH_MISMATCH', destination, hash(value), hash(actual))
      throw new Error(`Starter copy mismatch: ${destination}`)
    }
  } else throw new Error(`Unsupported starter input: ${source}`)
}

function createScaffold(directory, options = {}) {
  directory = path.resolve(directory)
  if (fs.existsSync(directory)) throw new Error(`Output already exists; refusing overwrite: ${directory}`)
  const generatedDirectory = path.resolve(options.generatedDirectory || path.join(ROOT, 'assets/licenses/generated-components'))
  const companionPath = 'generated/components.v1.json'
  if (!fs.existsSync(path.join(generatedDirectory, companionPath))) {
    throw generatedProblem('GENERATED_PROVENANCE_MISSING', companionPath, 'required supported companion', null)
  }
  const componentSource = path.join(ROOT, 'backend/crates/crabpad-runtime/src/vline/native-naive.tbl')
  const componentBytes = fs.readFileSync(componentSource)
  const { readGeneratedMaterials } = require('./lib/generated-materials.cjs')
  const generated = readGeneratedMaterials(generatedDirectory, componentBytes)
  const generatedSources = new Set([componentSource])
  const materialSnapshots = new Map([[componentSource, componentBytes]])
  for (const [name, value] of generated.contents) {
    const file = path.join(generatedDirectory, name)
    materialSnapshots.set(file, value)
    generatedSources.add(file)
  }
  const nativeGlue = []
  for (const input of generated.companion.inputs.filter(row => row.root === 'repo' && row.role === 'native-glue')) {
    const file = path.join(ROOT, input.path)
    if (!fs.existsSync(file)) continue // Absent development input remains BUILD_TIME_ONLY, not newly audited.
    const value = fs.readFileSync(file)
    if (value.length !== input.bytes.size || hash(value) !== input.bytes.sha256) {
      throw generatedProblem('GENERATED_COPY_HASH_MISMATCH', input.path, input.bytes, { size: value.length, sha256: hash(value) })
    }
    materialSnapshots.set(file, value)
    generatedSources.add(file)
    nativeGlue.push(input.path)
  }
  const target = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
  const sources = [
    ['templates/vue', ''],
    ['tools/framework-capabilities.json', 'native/framework-capabilities.json'],
    ['tools/css-capabilities.json', 'native/css-capabilities.json'],
    ['backend/tools/lib/scaffold-project.cjs', 'native/cli.cjs'],
    ['backend/tools/lib/scaffold-package.cjs', 'native/scaffold-package.cjs'],
    ['backend/tools/lib/scaffold-dev.cjs', 'native/scaffold-dev.cjs'],
    ['backend/tools/lib/scaffold-watch.cjs', 'native/scaffold-watch.cjs'],
    ['tools/lib/ui-build-plugins.cjs', 'native/tools/lib/ui-build-plugins.cjs'],
    ['backend/tools/lib/license-supplement.cjs', 'native/tools/lib/license-supplement.cjs'],
    ['backend/tools/lib/license-materials.cjs', 'native/license-materials.cjs'],
    ['backend/tools/lib/generated-materials.cjs', 'native/generated-materials.cjs'],
    ['backend/tools/audit-scaffold-licenses.cjs', 'native/tools/audit-scaffold-licenses.cjs'],
    ['assets/licenses', 'native/assets/licenses'],
    ['platform', 'native/platform'],
    ['ui/native/components', 'native/ui/native/components'],
    ['ui/src/components/native/index.ts', 'native/ui/src/components/native/index.ts'],
    [path.join(target, 'release/crabpad-native.exe'), 'native/crabpad-native.exe'],
    [path.join(target, 'release/crabpad-stylec.exe'), 'native/crabpad-stylec.exe'],
    ['backend/crates/crabpad-runtime/src/vline/native-naive.tbl', 'native/components.tbl'],
    ['assets/fonts', 'native/fonts'],
  ]
  for (const file of nativeGlue) if (!sources.some(([from]) => file === from || file.startsWith(from + '/'))) sources.push([file, 'native/' + file])
  for (const [from] of sources) if (!fs.existsSync(path.resolve(ROOT, from))) throw new Error(`Required starter input missing: ${from}; build runtime first`)
  const copied = new Map()
  const snapshots = new Map([
    ...materialSnapshots,
    [FRAMEWORK_CAPABILITIES_PATH, capabilitySnapshot(FRAMEWORK_CAPABILITIES_PATH, validateFrameworkCapabilities, 'Framework')],
    [CSS_CAPABILITIES_PATH, capabilitySnapshot(CSS_CAPABILITIES_PATH, validateCssCapabilities, 'CSS')],
  ])
  fs.mkdirSync(path.dirname(directory), { recursive: true })
  fs.mkdirSync(directory)
  fs.writeFileSync(path.join(directory, 'INCOMPLETE.txt'), 'Starter generation incomplete\n', { flag: 'wx' })
  for (const [from, to] of sources) copyTree(path.resolve(ROOT, from), path.join(directory, to), snapshots, copied, generatedSources)
  const packages = require('./audit-scaffold-licenses.cjs').cargoPackages()
  require('./lib/license-materials.cjs').captureCargo({ packages, runtime: path.join(directory, 'native/crabpad-native.exe'),
    directory: path.join(directory, 'native/cargo-licenses') })
  copyTree(generatedDirectory, path.join(directory, 'native/generated-components'), snapshots, copied, generatedSources)
  const checkCopies = () => {
    for (const [destination, item] of copied) {
      for (const file of [item.source, destination]) {
        let actual
        try {
          if (!fs.lstatSync(file).isFile() || fs.lstatSync(file).isSymbolicLink()) throw new Error('not a plain file')
          actual = fs.readFileSync(file)
        } catch (error) {
          if (generatedSources.has(item.source)) throw generatedProblem('GENERATED_COPY_HASH_MISMATCH', path.relative(directory, destination).split(path.sep).join('/'), hash(item.value), null)
          throw error
        }
        if (!actual.equals(item.value)) {
          if (generatedSources.has(item.source)) throw generatedProblem('GENERATED_COPY_HASH_MISMATCH', path.relative(directory, destination).split(path.sep).join('/'), hash(item.value), hash(actual))
          throw new Error('Starter copy mismatch: ' + file)
        }
      }
    }
  }
  checkCopies()
  const inherited = readGeneratedMaterials(path.join(directory, 'native/generated-components'), fs.readFileSync(path.join(directory, 'native/components.tbl')))
  for (const [name, value] of generated.contents) if (!inherited.contents.get(name)?.equals(value)) {
    throw generatedProblem('GENERATED_COPY_HASH_MISMATCH', name, hash(value), inherited.contents.has(name) ? hash(inherited.contents.get(name)) : null)
  }
  checkCopies()
  // Removing the marker is the commit point; no fallible I/O follows it.
  fs.unlinkSync(path.join(directory, 'INCOMPLETE.txt'))
  return directory
}

module.exports = { createScaffold }
if (require.main === module) {
  try {
    if (process.argv.length !== 3) throw new Error('Usage: node tools/create-scaffold.cjs <new-directory>')
    console.log(`starter: created ${createScaffold(process.argv[2])}`)
  } catch (error) { console.error(`starter: FAIL ${error.message}`); process.exitCode = 1 }
}
