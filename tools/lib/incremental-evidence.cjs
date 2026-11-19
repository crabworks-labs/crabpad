const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')

const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex')
const normalized = file => process.platform === 'win32' ? file.toLowerCase() : file
function plain(file) {
  file = path.resolve(file)
  const stat = fs.lstatSync(file)
  if (stat.isSymbolicLink() || normalized(fs.realpathSync(file)) !== normalized(file)) {
    throw new Error(`Linked evidence path: ${file}`)
  }
  if (!stat.isFile() && !stat.isDirectory()) throw new Error(`Unsupported evidence path: ${file}`)
  return stat
}
function inside(root, file) {
  const relative = path.relative(root, file)
  if (relative === '..' || relative.startsWith(`..${path.sep}`) || path.isAbsolute(relative)) {
    throw new Error(`Evidence path outside root: ${file}`)
  }
  return relative.replace(/\\/g, '/')
}
function files(directory) {
  if (!plain(directory).isDirectory()) throw new Error(`Evidence directory required: ${directory}`)
  return fs.readdirSync(directory).sort().flatMap(name => {
    const file = path.join(directory, name)
    return plain(file).isDirectory() ? files(file) : [file]
  })
}
function identity(file) {
  if (!plain(file).isFile()) throw new Error(`Evidence file required: ${file}`)
  const bytes = fs.readFileSync(file)
  return { size: bytes.length, sha256: digest(bytes) }
}
function writeNew(file, value) {
  fs.writeFileSync(file, JSON.stringify(value, null, 2) + '\n', { flag: 'wx' })
}
function inputFiles(root, target) {
  const extensions = new Set(['.rs', '.wgsl', '.tbl', '.js', '.mjs', '.ts', '.cjs', '.vue', '.css', '.py', '.ps1', '.json', '.base64', '.toml', '.md', '.ttf', '.otf', '.txt'])
  const directories = ['src', 'crates/crabpad-runtime/src', 'crates/crabpad-runtime/tests',
    'crates/crabpad-runtime/examples', 'crates/crabpad-stylec/src', 'crates/crabpad-stylec/tests',
    'ui/native', 'ui/src', 'ui/tests', 'platform', 'tools', 'templates/vue', 'assets/fonts', 'assets/licenses']
  const selected = directories.flatMap(name => files(path.join(root, name)).filter(file => extensions.has(path.extname(file))))
  for (const name of ['crabpad.js', 'Cargo.toml', 'Cargo.lock', 'build.rs', 'AGENTS.md', '.gitignore',
    'crates/crabpad-runtime/Cargo.toml', 'crates/crabpad-stylec/Cargo.toml', 'ui/package.json', 'ui/package-lock.json']) selected.push(path.join(root, name))
  for (const name of ['crabpad.exe', 'crabpad-native.exe', 'crabpad-tools.exe', 'crabpad-stylec.exe']) selected.push(path.join(target, 'release', name))
  for (const name of ['app-bundle.cjs', 'app-full-bundle.cjs', 'chrome-bundle.cjs', 'ui-bundle.cjs', 'vue-bundle.cjs', 'assets.manifest.json', 'build-id.txt']) selected.push(path.join(target, 'bundles', name))
  return [...new Set(selected)].sort()
}
function snapshot({ root, directory, selected, phase }) {
  root = path.resolve(root)
  directory = path.resolve(directory)
  if (!['before', 'after'].includes(phase)) throw new Error('Expected before or after snapshot')
  const entries = {}
  for (const file of selected) {
    const relative = inside(root, path.resolve(file))
    if (relative in entries) throw new Error(`Duplicate evidence input: ${relative}`)
    entries[relative] = identity(file)
    if (phase === 'before') {
      const destination = path.join(directory, 'final-inputs', relative)
      fs.mkdirSync(path.dirname(destination), { recursive: true })
      fs.copyFileSync(file, destination, fs.constants.COPYFILE_EXCL)
      if (JSON.stringify(identity(destination)) !== JSON.stringify(entries[relative])) throw new Error(`Evidence copy mismatch: ${file}`)
    }
  }
  writeNew(path.join(directory, `inputs-${phase}.json`), entries)
  if (phase === 'after') {
    const before = JSON.parse(fs.readFileSync(path.join(directory, 'inputs-before.json'), 'utf8'))
    const drift = [...new Set([...Object.keys(before), ...Object.keys(entries)])].sort()
      .filter(name => JSON.stringify(before[name]) !== JSON.stringify(entries[name]))
    writeNew(path.join(directory, 'input-drift.json'), drift)
    if (drift.length) throw new Error(`Evidence input drift: ${drift.join(', ')}`)
  }
  return { inputs: Object.keys(entries).length, phase }
}
function seal(directory) {
  directory = path.resolve(directory)
  const manifest = path.join(directory, 'checksums.json')
  if (fs.existsSync(manifest)) throw new Error(`Evidence already sealed: ${directory}`)
  const entries = Object.fromEntries(files(directory).map(file => [inside(directory, file), identity(file)]))
  writeNew(manifest, { schemaVersion: 1, files: entries })
  return check(directory)
}
function check(directory) {
  directory = path.resolve(directory)
  const manifest = path.join(directory, 'checksums.json')
  identity(manifest)
  const value = JSON.parse(fs.readFileSync(manifest, 'utf8'))
  if (value.schemaVersion !== 1 || !value.files || typeof value.files !== 'object' || Array.isArray(value.files)) {
    throw new Error('Invalid evidence checksum inventory')
  }
  const current = Object.fromEntries(files(directory).filter(file => file !== manifest)
    .map(file => [inside(directory, file), identity(file)]))
  const changed = [...new Set([...Object.keys(value.files), ...Object.keys(current)])].sort()
    .filter(name => JSON.stringify(value.files[name]) !== JSON.stringify(current[name]))
  if (changed.length) throw new Error(`Evidence checksum mismatch: ${changed.join(', ')}`)
  return { files: Object.keys(current).length, bytes: Object.values(current).reduce((sum, value) => sum + value.size, 0), mismatches: 0 }
}
function archive(source, destination) {
  check(source)
  if (fs.existsSync(destination)) throw new Error(`Evidence archive already exists: ${destination}`)
  plain(path.dirname(destination))
  fs.mkdirSync(destination)
  for (const file of files(source)) {
    const output = path.join(destination, inside(source, file))
    fs.mkdirSync(path.dirname(output), { recursive: true })
    fs.copyFileSync(file, output, fs.constants.COPYFILE_EXCL)
  }
  return check(destination)
}

module.exports = { plain, files, identity, inputFiles, snapshot, seal, check, archive }
