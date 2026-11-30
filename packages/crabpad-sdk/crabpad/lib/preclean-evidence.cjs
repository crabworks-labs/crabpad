const fs = require('node:fs')
const path = require('node:path')
const evidence = require('./incremental-evidence.cjs')

const extensions = new Set(['.log', '.png', '.bmp', '.json', '.txt', '.md', '.rs', '.wgsl', '.tbl', '.vue',
  '.js', '.cjs', '.mjs', '.ts', '.css', '.html', '.toml', '.lock', '.csv', '.base64', '.ps1', '.cmd'])
const binaries = new Set(['crabpad.exe', 'crabpad-native.exe', 'crabpad-tools.exe', 'crabpad-stylec.exe'])
const caches = new Set(['node_modules', '.git', '.fingerprint', 'incremental'])

function inside(root, file) {
  const relative = path.relative(root, file)
  return relative === '' || relative !== '..' && !relative.startsWith(`..${path.sep}`) && !path.isAbsolute(relative)
}

function preserve(source, destination) {
  source = path.resolve(source)
  destination = path.resolve(destination)
  if (inside(source, destination) || inside(destination, source)) throw new Error('Preservation source/output overlap')
  if (fs.existsSync(destination)) throw new Error(`Preservation output already exists: ${destination}`)
  if (!evidence.plain(source).isDirectory()) throw new Error('Preservation source must be a plain directory')
  const selected = [], links = [], excluded = []
  function scan(directory) {
    for (const name of fs.readdirSync(directory).sort()) {
      const file = path.join(directory, name)
      const relative = path.relative(source, file).replace(/\\/g, '/')
      const stat = fs.lstatSync(file)
      if (stat.isSymbolicLink()) {
        links.push({ path: relative, target: fs.readlinkSync(file) })
      } else if (stat.isDirectory()) {
        if (caches.has(name) || /(?:^|\/)(?:release|debug)\/(?:build|deps)$/.test(relative)) {
          excluded.push({ path: relative, reason: 'regenerable dependency/compiler cache' })
        } else scan(file)
      } else if (!stat.isFile()) {
        throw new Error(`Unsupported preservation input: ${file}`)
      } else if (relative === 'verify/node-test-files.jsonl' || extensions.has(path.extname(file)) || relative.startsWith('release/') && binaries.has(name)) {
        selected.push({ file, relative })
      }
    }
  }
  scan(source)
  evidence.plain(path.dirname(destination))
  fs.mkdirSync(destination)
  fs.writeFileSync(path.join(destination, 'INCOMPLETE.txt'), 'Preservation is incomplete; do not clean its source.\n', { flag: 'wx' })
  const identities = {}
  for (const { file, relative } of selected) {
    const before = evidence.identity(file)
    const output = path.join(destination, 'payload', relative)
    fs.mkdirSync(path.dirname(output), { recursive: true })
    fs.copyFileSync(file, output, fs.constants.COPYFILE_EXCL)
    if (JSON.stringify(before) !== JSON.stringify(evidence.identity(output))
        || JSON.stringify(before) !== JSON.stringify(evidence.identity(file))) {
      throw new Error(`Preservation copy/input mismatch: ${file}`)
    }
    identities[relative] = before
  }
  fs.writeFileSync(path.join(destination, 'preservation.json'), JSON.stringify({ schemaVersion: 1,
    status: 'PRESERVATION_NOT_RELEASE_VALIDATION', source, files: identities, links, excluded,
    caveats: ['Preserves raw evidence and author fixture text/images plus the selected release executables.',
      'Compiler/dependency caches and repeated binary/font payloads are not retained by this selector.',
      'Linked fixtures are recorded, never traversed or copied. Source links must be removed without following them before clean.',
      'Historical failures and incomplete batches stay failures/incomplete; copying does not validate their conclusions.'],
  }, null, 2) + '\n', { flag: 'wx' })
  fs.unlinkSync(path.join(destination, 'INCOMPLETE.txt'))
  return evidence.seal(destination)
}

module.exports = { preserve }
