const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const root = path.resolve(__dirname, path.basename(path.resolve(__dirname, '../..')) === 'backend' ? '../../..' : '../..')
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex')
const normalize = file => process.platform === 'win32' ? file.toLowerCase() : file

function plainBytes(file) {
  file = path.resolve(file)
  const stat = fs.lstatSync(file)
  if (!stat.isFile() || stat.isSymbolicLink() || normalize(fs.realpathSync(file)) !== normalize(file)
      || !stat.size || stat.size > 1024 * 1024) throw new Error(`Required plain bounded license input: ${file}`)
  const bytes = fs.readFileSync(file)
  if (bytes.length !== stat.size) throw new Error(`License input changed: ${file}`)
  return bytes
}

function supplement(packageInfo, ecosystem, index = path.join(root, 'assets/licenses/sources.json'), lockfile = path.join(root, 'ui/package-lock.json')) {
  if (!fs.existsSync(index)) return packageInfo
  const inventory = JSON.parse(plainBytes(index).toString('utf8'))
  if (inventory.schemaVersion !== 1 || !Array.isArray(inventory.packages) || inventory.packages.length > 256) {
    throw new Error('Invalid supplemental license inventory')
  }
  const entries = inventory.packages.filter(entry => entry.ecosystem === ecosystem
    && entry.name === packageInfo.name && entry.version === packageInfo.version)
  if (!entries.length) return packageInfo
  if (entries.length !== 1) throw new Error(`Duplicate supplemental license package: ${packageInfo.name}`)
  const entry = entries[0]
  if (entry.expression !== packageInfo.license || !/^[a-f0-9]{40}$/.test(entry.revision)
      || !/^[a-f0-9]{64}$/.test(entry.manifestSha256) || !Array.isArray(entry.files) || !entry.files.length || entry.files.length > 32) {
    throw new Error(`Supplemental license expression/revision mismatch: ${packageInfo.name}`)
  }
  const manifest = packageInfo.manifest || path.join(packageInfo.directory, 'package.json')
  if (hash(plainBytes(manifest)) !== entry.manifestSha256) throw new Error(`Supplemental license manifest mismatch: ${packageInfo.name}`)
  if (ecosystem === 'cargo') {
    const vcs = JSON.parse(plainBytes(path.join(path.dirname(manifest), '.cargo_vcs_info.json')).toString('utf8'))
    if (vcs.git?.sha1 !== entry.revision) throw new Error(`Supplemental license source revision mismatch: ${packageInfo.name}`)
  } else if (ecosystem === 'npm') {
    const installed = JSON.parse(plainBytes(manifest).toString('utf8'))
    if (installed.name !== entry.name || installed.version !== entry.version || installed.license !== entry.expression
        || !entry.release || typeof entry.release.path !== 'string' || !/^[a-f0-9]{64}$/.test(entry.release.sha256)) {
      throw new Error(`Supplemental npm license identity mismatch: ${packageInfo.name}`)
    }
    const release = JSON.parse(readRelative(entry.release.path, entry.release.sha256).toString('utf8'))
    const lock = JSON.parse(plainBytes(lockfile).toString('utf8'))
    const locked = lock.packages?.[`node_modules/${entry.name}`]
    if (release.name !== entry.name || release.version !== entry.version || release.license !== entry.expression
        || release.gitHead !== entry.revision || typeof release.dist?.integrity !== 'string'
        || !/^sha(?:256|384|512)-[A-Za-z0-9+/]+={0,2}$/.test(release.dist.integrity)
        || locked?.version !== entry.version || release.dist.integrity !== locked.integrity) {
      throw new Error(`Supplemental npm release revision/integrity mismatch: ${packageInfo.name}`)
    }
  } else { throw new Error(`Unknown supplemental license ecosystem: ${ecosystem}`) }

  function readRelative(name, expected) {
    if (typeof name !== 'string' || !name || path.isAbsolute(name) || !/^[A-Za-z0-9._/-]+$/.test(name)
        || name.split('/').some(part => !part || part === '.' || part === '..')) throw new Error('Invalid supplemental license path')
    const bytes = plainBytes(path.join(path.dirname(index), name))
    if (hash(bytes) !== expected) throw new Error(`Supplemental license hash mismatch: ${name}`)
    return bytes
  }
  const seen = new Set()
  const files = entry.files.map(file => {
    const bytes = readRelative(file.path, file.sha256)
    const sourceRevision = file.revision || entry.revision
    if (!/^[a-f0-9]{40}$/.test(sourceRevision)) throw new Error(`Invalid supplemental license source revision: ${file.path}`)
    if (file.installed) {
      const name = file.installed.path
      if (typeof name !== 'string' || !name || path.isAbsolute(name) || !/^[A-Za-z0-9._/-]+$/.test(name)
          || name.split('/').some(part => !part || part === '.' || part === '..') || !/^[a-f0-9]{64}$/.test(file.installed.sha256)
          || hash(plainBytes(path.join(path.dirname(manifest), name))) !== file.installed.sha256) {
        throw new Error(`Supplemental installed vendor license hash/path mismatch: ${file.path}`)
      }
    } else if (file.revision) { throw new Error(`Supplemental vendor source requires installed byte identity: ${file.path}`) }
    let source
    try { source = new URL(file.source) } catch { throw new Error(`Invalid supplemental license source: ${file.path}`) }
    if (seen.has(file.path) || bytes.length !== file.size || source.protocol !== 'https:'
        || source.username || source.password || !source.pathname.split('/').includes(sourceRevision)) {
      throw new Error(`Supplemental license path/source/size mismatch: ${file.path}`)
    }
    seen.add(file.path)
    return { path: path.join(path.dirname(index), file.path), bytes: bytes.length, sha256: hash(bytes),
      source: file.source, sourceRevision, packageRevision: entry.revision,
      ...(file.installed ? { installedPath: file.installed.path, installedSha256: file.installed.sha256 } : {}),
      provenance: 'exact-version supplemental original' }
  })
  return { ...packageInfo, licenseFiles: [...packageInfo.licenseFiles, ...files] }
}

module.exports = { supplement }
