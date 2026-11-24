// Complete original bytes accompany the candidate. A file inventory is not a
// license grant, final linker map or permission to redistribute the application.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const STATUS = 'INVENTORY_NOT_DISTRIBUTION_CLEARANCE'
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex')
const samePath = value => process.platform === 'win32' ? value.toLowerCase() : value
const MAX_TEXT = 1024 * 1024
const MAX_TOTAL = 32 * 1024 * 1024
const MAX_PACKAGES = 768
const CAVEATS = [
  'The selected Windows Cargo normal/build dependency graph is not a final linker map.',
  'Root and exact-version supplemental originals do not certify every vendored/generated notice.',
  'The application distribution license remains a rights-holder decision.',
  'SPDX OR/AND expressions are preserved; no alternative is selected by this tool.',
]

function plain(file, missing = false) {
  file = path.resolve(file)
  let current = path.parse(file).root
  for (const part of file.slice(current.length).split(path.sep).filter(Boolean)) {
    current = path.join(current, part)
    let stat
    try { stat = fs.lstatSync(current) } catch (error) {
      if (missing && error.code === 'ENOENT') return
      throw error
    }
    if (stat.isSymbolicLink() || samePath(fs.realpathSync(current)) !== samePath(current)) {
      throw new Error(`Linked license material path: ${current}`)
    }
  }
}
function bytes(file, limit = MAX_TEXT) {
  plain(file)
  const stat = fs.lstatSync(file)
  if (!stat.isFile() || !stat.size || stat.size > limit) throw new Error(`Required bounded nonempty license input: ${file}`)
  const value = fs.readFileSync(file)
  if (value.length !== stat.size) throw new Error(`License input changed: ${file}`)
  return value
}
function safeName(name) {
  return typeof name === 'string' && name.length > 0 && name.length <= 240 && /^[A-Za-z0-9._/-]+$/.test(name)
    && !path.isAbsolute(name) && name.split('/').every(part => part && part !== '.' && part !== '..')
}
function record(name, value) { return { path: name, size: value.length, sha256: hash(value) } }
function checked(value, row) {
  if (!row || value.length !== row.size || hash(value) !== row.sha256) throw new Error(`License material size/hash mismatch: ${row?.path}`)
}
const COMPANION = 'generated/components.v1.json'
const canonical = value => Array.isArray(value) ? value.map(canonical) : value && typeof value === 'object'
  ? Object.fromEntries(Object.keys(value).sort().map(key => [key, canonical(value[key])])) : value
const encoded = value => Buffer.from(JSON.stringify(canonical(value)))
const packageKey = pkg => [pkg.ecosystem, pkg.name, pkg.version].join(String.fromCharCode(0))
function generatedError(code, subject, expected, actual) {
  const issue = { kind: 'generated', code, componentPath: 'components.tbl', subject, expected, actual }
  const error = new Error(code + ': ' + subject + '; expected=' + JSON.stringify(expected) + '; actual=' + JSON.stringify(actual))
  Object.assign(error, issue, { issues: [issue] })
  return error
}
function conflict(pkg, subject, expected, actual) {
  throw generatedError('GENERATED_MATERIAL_CONFLICT', pkg.name + '@' + pkg.version + ': ' + subject, expected, actual)
}
function addMaterial(contents, name, value) {
  if (contents.has(name) && !contents.get(name).equals(value)) throw generatedError('GENERATED_MATERIAL_CONFLICT', name, hash(contents.get(name)), hash(value))
  contents.set(name, value)
  return record(name, value)
}
function metadata(contents, directory, value) {
  return addMaterial(contents, directory + '/' + hash(value) + '.json', value)
}
function sourceIdentity(pkg, manifest, resolved, integrity, gitHead) {
  return hash(encoded({ ecosystem: 'npm', name: pkg.name, version: pkg.version,
    manifest: { size: manifest.length, sha256: hash(manifest) }, resolved, integrity, gitHead }))
}
function selectedSource(pkg, manifest, lock, lockKey) {
  const declared = JSON.parse(manifest.toString('utf8'))
  const selected = JSON.parse(lock.toString('utf8')).packages?.[lockKey]
  if (!safeName(lockKey.replaceAll('@', '')) || !selected || declared.name !== pkg.name || declared.version !== pkg.version
      || (declared.license ?? null) !== pkg.license || selected.version !== pkg.version
      || selected.name && selected.name !== pkg.name || selected.license && selected.license !== pkg.license
      || typeof selected.resolved !== 'string' || !selected.resolved || typeof selected.integrity !== 'string'
      || !/^sha(?:256|384|512)-[A-Za-z0-9+/]+={0,2}$/.test(selected.integrity)) conflict(pkg, 'selected manifest/archive identity', 'matching actual manifest and lock entry', null)
  if (declared.gitHead && selected.gitHead && declared.gitHead !== selected.gitHead) conflict(pkg, 'selected revision', declared.gitHead, selected.gitHead)
  const gitHead = selected.gitHead || declared.gitHead || null
  if (gitHead !== null && (typeof gitHead !== 'string' || !/^[a-f0-9]{40}$/.test(gitHead))) conflict(pkg, 'selected revision', '40 lowercase hex or null', gitHead)
  return { selected, resolved: selected.resolved, integrity: selected.integrity, gitHead,
    sourceIdentitySha256: sourceIdentity(pkg, manifest, selected.resolved, selected.integrity, gitHead) }
}
function npmSource(pkg, manifest, contents, observe) {
  if (!pkg.sourceEvidence) return { source: null, sourceIdentitySha256: null, associations: [] }
  const carrier = pkg.sourceEvidence
  const lock = observe(carrier.lockDocument)
  const lockKey = path.relative(path.dirname(path.resolve(carrier.lockDocument)), path.resolve(pkg.directory)).split(path.sep).join('/')
  if (lockKey !== carrier.lockKey || path.resolve(carrier.manifest) !== path.resolve(pkg.manifest || path.join(pkg.directory, 'package.json'))
      || hash(manifest) !== carrier.manifestSha256 || hash(lock) !== carrier.lockDocumentSha256) conflict(pkg, 'actual metadata bytes', 'unchanged manifest/selected lock evidence', null)
  const actual = selectedSource(pkg, manifest, lock, lockKey)
  const selected = encoded(actual.selected)
  if (hash(selected) !== carrier.lockEntrySha256 || actual.sourceIdentitySha256 !== carrier.sourceIdentitySha256
      || actual.resolved !== carrier.resolved || actual.integrity !== carrier.integrity || actual.gitHead !== carrier.gitHead) {
    conflict(pkg, 'selected source identity', carrier.sourceIdentitySha256, actual.sourceIdentitySha256)
  }
  return { source: { manifest: metadata(contents, 'npm/manifests', manifest), lockDocument: metadata(contents, 'npm/locks', lock),
    lockKey, lockEntry: metadata(contents, 'npm/lock-entries', selected), resolved: actual.resolved,
    integrity: actual.integrity, gitHead: actual.gitHead }, sourceIdentitySha256: actual.sourceIdentitySha256, associations: [] }
}
function validateNpmSource(pkg, contents) {
  if (pkg.source === null) {
    if (pkg.sourceIdentitySha256 !== null || !Array.isArray(pkg.associations) || pkg.associations.length) conflict(pkg, 'unresolved source metadata', 'source:null, identity:null, no associations', null)
    return
  }
  const source = pkg.source
  const keys = ['manifest', 'lockDocument', 'lockKey', 'lockEntry', 'resolved', 'integrity', 'gitHead']
  if (!source || JSON.stringify(Object.keys(source).sort()) !== JSON.stringify(keys.sort()) || !Array.isArray(pkg.associations)) conflict(pkg, 'portable source schema', 'exact PackageSource and associations', null)
  const get = row => {
    if (!row || JSON.stringify(Object.keys(row).sort()) !== JSON.stringify(['path', 'sha256', 'size']) || !contents.has(row.path)) conflict(pkg, 'portable source material', 'listed complete metadata', row?.path || null)
    const value = contents.get(row.path)
    checked(value, row)
    return value
  }
  const manifest = get(source.manifest), lock = get(source.lockDocument), selected = get(source.lockEntry)
  const actual = selectedSource(pkg, manifest, lock, source.lockKey)
  if (!selected.equals(encoded(actual.selected)) || hash(manifest) !== pkg.manifestSha256
      || actual.sourceIdentitySha256 !== pkg.sourceIdentitySha256 || source.resolved !== actual.resolved
      || source.integrity !== actual.integrity || source.gitHead !== actual.gitHead) conflict(pkg, 'portable selected source identity', pkg.sourceIdentitySha256, actual.sourceIdentitySha256)
}
function combineNpm(previous, incoming, requireOriginals = false) {
  if (previous.manifestSha256 !== incoming.manifestSha256 || previous.sourceIdentitySha256 !== incoming.sourceIdentitySha256
      || previous.license !== incoming.license || requireOriginals && (!previous.source || !incoming.source)) {
    conflict(incoming, 'matching package/manifest/archive identity', incoming.sourceIdentitySha256, previous.sourceIdentitySha256)
  }
  const originals = new Map(previous.licenseFiles.map(file => [file.path, file]))
  if (requireOriginals) for (const file of incoming.licenseFiles) {
    const actual = originals.get(file.path)
    if (!actual || actual.size !== file.size || actual.sha256 !== file.sha256) conflict(incoming, 'complete required original ' + file.path, file.sha256, actual?.sha256 || null)
  }
  for (const file of incoming.licenseFiles) {
    const actual = originals.get(file.path)
    if (actual && (actual.size !== file.size || actual.sha256 !== file.sha256
        || actual.sourceRevision && file.sourceRevision && actual.sourceRevision !== file.sourceRevision
        || actual.packageRevision && file.packageRevision && actual.packageRevision !== file.packageRevision)) conflict(incoming, 'original association ' + file.path, file.sha256, actual.sha256)
    if (!actual) originals.set(file.path, file)
  }
  const associations = new Map([...(previous.associations || []), ...(incoming.associations || [])].map(row => [encoded(row).toString('utf8'), row]))
  return { ...previous, licenseFiles: [...originals.values()].sort((a, b) => a.path.localeCompare(b.path)),
    associations: [...associations.values()].sort((a, b) => encoded(a).compare(encoded(b))) }
}
function availableInputs(pkg, generatedPackage, companion, observe) {
  const marker = 'node_modules/' + generatedPackage.name + '/'
  for (const input of companion.inputs.filter(row => row.packageId === generatedPackage.id)) {
    const index = input.path.lastIndexOf(marker)
    if (index < 0) continue // native adaptation/source associations are not npm module loads
    const relative = input.path.slice(index + marker.length)
    let value
    try { value = observe(path.join(pkg.directory, relative), 64 * MAX_TEXT) }
    catch (error) { conflict(pkg, 'required available input ' + relative, input.bytes.sha256, null) }
    if (value.length !== input.bytes.size || hash(value) !== input.bytes.sha256) conflict(pkg, 'consumed input ' + relative,
      input.bytes.sha256 + '/' + input.bytes.size, hash(value) + '/' + value.length)
  }
}
function generatedPackages(snapshot) {
  return snapshot.companion.packages.map(pkg => {
    const associations = snapshot.companion.associations.filter(row => row.packageId === pkg.id)
    const originals = new Map(associations.flatMap(row => row.originals).map(row => [row.path, row]))
    return { ...packageIdentity({ ...pkg, licenseFiles: [...originals.values()] }, 'npm'), source: pkg.source,
      sourceIdentitySha256: pkg.sourceIdentitySha256, manifestSha256: pkg.source.manifest.sha256,
      licenseFiles: [...originals.values()].sort((a, b) => a.path.localeCompare(b.path)), associations }
  })
}
function validateGenerated(inventory, snapshot, contents) {
  const entry = inventory.generatedComponents
  if (!entry) throw generatedError('GENERATED_PROVENANCE_MISSING', 'generatedComponents', 'required generated entry', null)
  if (JSON.stringify(Object.keys(entry).sort()) !== JSON.stringify(['companion', 'componentPath', 'derivationSha256'])
      || entry.componentPath !== 'components.tbl' || entry.companion?.path !== COMPANION
      || entry.derivationSha256 !== snapshot.companion.derivationSha256) throw generatedError('GENERATED_SCHEMA_UNSUPPORTED', 'generatedComponents', 'supported exact generated entry', null)
  checked(contents.get(COMPANION), entry.companion)
  for (const [name, value] of snapshot.contents) {
    if (!contents.get(name)?.equals(value)) throw generatedError('GENERATED_COPY_HASH_MISMATCH', name, hash(value), contents.has(name) ? hash(contents.get(name)) : null)
  }
  for (const expected of generatedPackages(snapshot)) {
    const actual = inventory.packages.find(pkg => packageKey(pkg) === packageKey(expected))
    if (!actual || actual.manifestSha256 !== expected.manifestSha256 || actual.sourceIdentitySha256 !== expected.sourceIdentitySha256
        || actual.license !== expected.license || !actual.source) conflict(expected, 'required generated npm identity', expected.sourceIdentitySha256, actual?.sourceIdentitySha256 || null)
    for (const original of expected.licenseFiles) {
      const row = actual.licenseFiles.find(file => file.path === original.path)
      if (!row || row.size !== original.size || row.sha256 !== original.sha256) conflict(expected, 'required original ' + original.path, original.sha256, row?.sha256 || null)
    }
    if (!encoded(actual.associations).equals(encoded(expected.associations))) conflict(expected, 'distinct generated associations', encoded(expected.associations).toString('utf8'), encoded(actual.associations).toString('utf8'))
  }
  const generatedKeys = new Set(generatedPackages(snapshot).map(packageKey))
  for (const pkg of inventory.packages.filter(pkg => pkg.ecosystem === 'npm' && !generatedKeys.has(packageKey(pkg)))) {
    if (pkg.associations.length) conflict(pkg, 'unclaimed generated association', 'no generated association', null)
  }
}
function packageIdentity(pkg, ecosystem) {
  if (!pkg || !['cargo', 'npm'].includes(ecosystem) || typeof pkg.name !== 'string' || !pkg.name || pkg.name.length > 240
      || typeof pkg.version !== 'string' || !pkg.version || pkg.version.length > 100
      || pkg.license !== null && typeof pkg.license !== 'string' || !Array.isArray(pkg.licenseFiles)
      || pkg.licenseFiles.length > 64) throw new Error('Invalid license package identity')
  return { ecosystem, name: pkg.name, version: pkg.version, license: pkg.license,
    source: pkg.source || null, features: pkg.features || [], licenseFiles: [] }
}
function collect(packages, ecosystem, contents, observe = bytes) {
  if (!Array.isArray(packages) || packages.length > MAX_PACKAGES) throw new Error('Invalid bounded license package inventory')
  const seen = new Set()
  return packages.map(pkg => {
    const result = packageIdentity(pkg, ecosystem)
    const key = result.name + String.fromCharCode(0) + result.version
    if (seen.has(key) && ecosystem === 'cargo') throw new Error('Duplicate license package: ' + result.name + '@' + result.version)
    seen.add(key)
    const manifest = pkg.manifest || path.join(pkg.directory, 'package.json')
    const manifestBytes = observe(manifest)
    result.manifestSha256 = hash(manifestBytes)
    if (ecosystem === 'npm') Object.assign(result, npmSource(pkg, manifestBytes, contents, observe))
    for (const file of pkg.licenseFiles) {
      const value = observe(file.path)
      checked(value, { ...file, size: file.bytes })
      const name = 'texts/' + hash(value) + '.txt'
      addMaterial(contents, name, value)
      result.licenseFiles.push({ path: name, size: value.length, sha256: hash(value),
        originalName: path.basename(file.path), ...(file.source ? { source: file.source } : {}),
        ...(file.sourceRevision ? { sourceRevision: file.sourceRevision } : {}),
        ...(file.packageRevision ? { packageRevision: file.packageRevision } : {}),
        ...(file.installedPath ? { installedPath: file.installedPath, installedSha256: file.installedSha256 } : {}),
        ...(file.provenance ? { provenance: file.provenance } : {}) })
    }
    return result
  })
}
function missing(packages, distribution = false, issues = []) {
  const rows = packages.filter(pkg => !pkg.license || !pkg.licenseFiles.length).map(pkg => ({
    ecosystem: pkg.ecosystem, name: pkg.name, version: pkg.version,
    reason: !pkg.license ? 'no license expression declared' : 'no complete original license/notice found',
  }))
  if (!distribution) return rows
  rows.push(...packages.filter(pkg => pkg.ecosystem === 'npm' && !pkg.source).map(pkg => ({
    ecosystem: pkg.ecosystem, name: pkg.name, version: pkg.version, reason: 'selected npm source identity unresolved (source:null)',
  })), ...issues)
  return rows.sort((a, b) => encoded(a).compare(encoded(b)))
}
function list(directory, prefix = '', found = []) {
  if (prefix.split('/').length > 8 || found.length > 4096) throw new Error('License material inventory limit')
  plain(path.join(directory, prefix))
  for (const entry of fs.readdirSync(path.join(directory, prefix), { withFileTypes: true })) {
    const name = prefix ? `${prefix}/${entry.name}` : entry.name
    if (!safeName(name) || entry.isSymbolicLink()) throw new Error(`Invalid license material path: ${name}`)
    if (entry.isDirectory()) list(directory, name, found)
    else if (entry.isFile()) found.push(name)
    else throw new Error(`Invalid license material type: ${name}`)
  }
  return found.sort()
}
function schema(inventory, kind, runtimeBytes, buildId, context) {
  if (kind === 'distribution' && inventory?.schemaVersion !== 2) throw generatedError('GENERATED_SCHEMA_UNSUPPORTED', 'distribution inventory schemaVersion', 2, inventory?.schemaVersion ?? null)
  if (inventory?.schemaVersion !== (kind === 'distribution' ? 2 : 1) || inventory.status !== STATUS || inventory.licensesComplete !== false
      || inventory.kind !== kind || !Array.isArray(inventory.packages) || !inventory.packages.length || inventory.packages.length > MAX_PACKAGES
      || !Array.isArray(inventory.files) || inventory.files.length > 4096 || !Array.isArray(inventory.missing)) {
    throw new Error('Invalid license inventory certification/schema')
  }
  if (inventory.runtimeSha256 !== hash(runtimeBytes)) throw new Error('License material runtime identity mismatch')
  if (kind === 'distribution') {
    const keys = ['schemaVersion', 'kind', 'status', 'licensesComplete', 'buildId', 'runtimeSha256', 'packages', 'missing', 'files', 'caveats', 'generatedComponents']
    if (!inventory.generatedComponents) throw generatedError('GENERATED_PROVENANCE_MISSING', 'generatedComponents', 'required generated entry', null)
    if (JSON.stringify(Object.keys(inventory).sort()) !== JSON.stringify(keys.sort())) throw generatedError('GENERATED_SCHEMA_UNSUPPORTED', 'distribution inventory keys', 'exact v2 fields', null)
    if (!Buffer.isBuffer(context?.componentBytes)) throw generatedError('GENERATED_PROVENANCE_MISSING', 'actual components.tbl Buffer', 'required componentBytes context', null)
    if (inventory.buildId !== buildId) throw new Error('License material build generation mismatch')
  }
}
function load(directory, runtimeBytes, kind, buildId, pending = false, context) {
  directory = path.resolve(directory)
  const inventoryBytes = bytes(path.join(directory, 'inventory.json'), 2 * MAX_TEXT)
  const inventory = JSON.parse(inventoryBytes.toString('utf8'))
  schema(inventory, kind, runtimeBytes, buildId, context)
  const result = new Map([['inventory.json', inventoryBytes]])
  const names = new Set(['inventory.json', 'incomplete.txt'])
  let total = 0
  for (const row of inventory.files) {
    if (!safeName(row.path) || names.has(row.path.toLowerCase()) || !Number.isSafeInteger(row.size) || row.size <= 0
        || row.size > MAX_TEXT || !/^[a-f0-9]{64}$/.test(row.sha256)) throw new Error('Invalid license material file entry')
    names.add(row.path.toLowerCase())
    const value = bytes(path.join(directory, row.path))
    checked(value, row)
    total += value.length
    if (total > MAX_TOTAL) throw new Error('License material snapshot exceeds 32 MiB')
    result.set(row.path, value)
  }
  if (JSON.stringify(list(directory)) !== JSON.stringify([...result.keys(), ...(pending ? ['INCOMPLETE.txt'] : [])].sort())) {
    throw new Error('License material file set mismatch')
  }
  const packages = new Set()
  for (const pkg of inventory.packages) {
    packageIdentity(pkg, pkg.ecosystem)
    const key = `${pkg.ecosystem}\0${pkg.name}\0${pkg.version}`
    if (packages.has(key) || !/^[a-f0-9]{64}$/.test(pkg.manifestSha256)
        || kind === 'cargo' && pkg.ecosystem !== 'cargo') throw new Error('Invalid/duplicate license package identity')
    packages.add(key)
    for (const file of pkg.licenseFiles) {
      if (!result.has(file.path)) throw new Error(`Missing license material: ${file.path}`)
      checked(result.get(file.path), file)
    }
  }
  let generated
  if (kind === 'distribution') {
    if (!result.has('NOTICES.md')) throw new Error('Missing license distribution notices')
    for (const pkg of inventory.packages.filter(pkg => pkg.ecosystem === 'npm')) validateNpmSource(pkg, result)
    generated = pending && context.snapshot ? context.snapshot : require('./generated-materials.cjs').readGeneratedMaterials(directory, context.componentBytes)
    validateGenerated(inventory, generated, result)
  }
  if (JSON.stringify(missing(inventory.packages, kind === 'distribution', generated?.companion.missing || [])) !== JSON.stringify(inventory.missing)) throw new Error('License unresolved inventory mismatch')
  return { inventory, contents: result }
}
function write(directory, inventory, contents, runtimeBytes, context, checkInputs = () => {}) {
  directory = path.resolve(directory)
  plain(directory, true)
  if (fs.existsSync(directory)) throw new Error(`License output already exists; refusing overwrite: ${directory}`)
  const files = [...contents].map(([name, value]) => record(name, value)).sort((a, b) => a.path.localeCompare(b.path))
  if (files.reduce((sum, row) => sum + row.size, 0) > MAX_TOTAL) throw new Error('License material output exceeds 32 MiB')
  inventory.files = files
  const inventoryBytes = Buffer.from(JSON.stringify(inventory, null, 2) + '\n')
  if (inventoryBytes.length > 2 * MAX_TEXT || files.length > 4095) throw new Error('License material inventory exceeds limits')
  const checkCopies = () => {
    for (const [name, expected] of [...contents, ['inventory.json', inventoryBytes]]) {
      const generated = context?.snapshot?.contents.has(name)
      let actual
      try { actual = bytes(path.join(directory, name), name === 'inventory.json' ? 2 * MAX_TEXT : MAX_TEXT) }
      catch (error) {
        if (generated) throw generatedError('GENERATED_COPY_HASH_MISMATCH', name, hash(expected), null)
        throw error
      }
      if (!actual.equals(expected)) {
        if (generated) throw generatedError('GENERATED_COPY_HASH_MISMATCH', name, hash(expected), hash(actual))
        throw new Error('License material size/hash mismatch: ' + name)
      }
    }
  }
  checkInputs()
  fs.mkdirSync(path.dirname(directory), { recursive: true })
  fs.mkdirSync(directory)
  const marker = path.join(directory, 'INCOMPLETE.txt')
  fs.writeFileSync(marker, 'INCOMPLETE license material snapshot\n', { flag: 'wx' })
  try {
    for (const [name, value] of contents) {
      if (!safeName(name)) throw new Error(`Invalid license output path: ${name}`)
      const file = path.join(directory, name)
      fs.mkdirSync(path.dirname(file), { recursive: true })
      fs.writeFileSync(file, value, { flag: 'wx' })
    }
    fs.writeFileSync(path.join(directory, 'inventory.json'), inventoryBytes, { flag: 'wx' })
    if (inventory.kind === 'distribution') checkCopies()
    load(directory, runtimeBytes, inventory.kind, inventory.buildId, true, context)
    checkInputs()
    if (inventory.kind === 'distribution') {
      checkCopies()
      load(directory, runtimeBytes, inventory.kind, inventory.buildId, true, context)
    }
    // Removing the marker is the commit point; no fallible I/O follows it.
    fs.unlinkSync(marker)
    return inventory
  } catch (error) {
    try { fs.appendFileSync(marker, `FAILED: ${error.message}\n`) } catch { /* keep the original marker */ }
    throw error
  }
}
function captureCargo({ packages, runtime, directory }) {
  if (!Array.isArray(packages) || !packages.length) throw new Error('Missing nonempty Cargo license package inventory')
  const runtimeBytes = bytes(runtime, 64 * MAX_TEXT)
  const contents = new Map()
  const inventoryPackages = collect(packages, 'cargo', contents)
  return write(directory, { schemaVersion: 1, kind: 'cargo', status: STATUS, licensesComplete: false,
    runtimeSha256: hash(runtimeBytes), packages: inventoryPackages, missing: missing(inventoryPackages), caveats: CAVEATS }, contents, runtimeBytes)
}
function writeDistribution({ source, buildId, runtime, cargoDirectory, javascript, generatedDirectory, componentBytes }) {
  if (typeof buildId !== 'string' || !/^[a-zA-Z0-9][a-zA-Z0-9+._-]{0,199}$/.test(buildId)) throw new Error('Invalid license material build ID')
  if (typeof generatedDirectory !== 'string' || !generatedDirectory || !fs.existsSync(path.join(generatedDirectory, COMPANION))) {
    throw generatedError('GENERATED_PROVENANCE_MISSING', COMPANION, 'required supported companion', null)
  }
  if (!Buffer.isBuffer(componentBytes)) throw generatedError('GENERATED_PROVENANCE_MISSING', 'actual components.tbl Buffer', 'required componentBytes', null)
  const { readGeneratedMaterials } = require('./generated-materials.cjs')
  const snapshot = readGeneratedMaterials(generatedDirectory, componentBytes)
  const observations = new Map()
  const observe = (file, limit = MAX_TEXT) => {
    file = path.resolve(file)
    const value = bytes(file, limit)
    if (observations.has(file) && !observations.get(file).value.equals(value)) throw generatedError('GENERATED_SOURCE_IDENTITY_MISMATCH', file, hash(observations.get(file).value), hash(value))
    observations.set(file, { value, limit })
    return value
  }
  const runtimeBytes = observe(runtime, 64 * MAX_TEXT)
  const actualComponent = observe(path.join(source, 'components.tbl'), 64 * MAX_TEXT)
  if (!actualComponent.equals(componentBytes)) throw generatedError('GENERATED_ASSET_HASH_MISMATCH', 'components.tbl', hash(componentBytes), hash(actualComponent))
  const cargo = load(cargoDirectory, runtimeBytes, 'cargo')
  const contents = new Map([...cargo.contents].filter(([name]) => name.startsWith('texts/')))
  for (const [name, value] of snapshot.contents) addMaterial(contents, name, value)
  const actual = collect(javascript, 'npm', contents, observe)
  const merged = new Map()
  const installations = new Map()
  for (let index = 0; index < actual.length; index++) {
    const pkg = actual[index], live = javascript[index], key = packageKey(pkg)
    if (merged.has(key)) {
      for (const other of installations.get(key)) for (const name of (live.inputs || []).filter(name => (other.inputs || []).includes(name))) {
        const left = observe(path.join(live.directory, name), 64 * MAX_TEXT), right = observe(path.join(other.directory, name), 64 * MAX_TEXT)
        if (!left.equals(right)) conflict(pkg, 'overlapping actual input ' + name, hash(right), hash(left))
      }
      merged.set(key, combineNpm(merged.get(key), pkg))
      installations.get(key).push(live)
    } else { merged.set(key, pkg); installations.set(key, [live]) }
  }
  for (const pkg of generatedPackages(snapshot)) {
    const key = packageKey(pkg)
    if (merged.has(key)) {
      for (const live of installations.get(key)) availableInputs(live, snapshot.companion.packages.find(row => row.name === pkg.name && row.version === pkg.version), snapshot.companion, observe)
      merged.set(key, combineNpm(merged.get(key), pkg, true))
    } else merged.set(key, pkg) // portable rows: never collect an absent original dev directory
  }
  const packages = [...cargo.inventory.packages, ...[...merged.values()].sort((a, b) => packageKey(a).localeCompare(packageKey(b)))]
  if (packages.length > MAX_PACKAGES) throw new Error('Invalid bounded license package inventory')
  const unresolved = missing(packages, true, snapshot.companion.missing)
  const notices = [
    '# Third-party original license materials', '', STATUS, '',
    'This inventory does not grant a main-project license or certify redistribution. Missing inputs remain listed below.', '',
    ...CAVEATS.map(value => '- ' + value), '', '## Dependency declarations', '',
    ...packages.map(pkg => '- ' + pkg.ecosystem + ' ' + pkg.name + '@' + pkg.version + ': ' + (pkg.license || 'UNRESOLVED') + '; original texts: ' + (pkg.licenseFiles.map(file => file.path).join(', ') || 'MISSING')),
    '', '## Generated component data', '',
    '- components.tbl; companion: ' + COMPANION + '; derivation: ' + snapshot.companion.derivationSha256,
    '- DECLARED_COMPONENT_PIPELINE only. Absent dev source/tool bytes remain BUILD_TIME_ONLY; allInputsAudited:false; semanticOriginalAudited:false.',
    ...snapshot.companion.associations.map(row => {
      const pkg = snapshot.companion.packages.find(pkg => pkg.id === row.packageId)
      return '- npm ' + pkg.name + '@' + pkg.version + ': ' + row.role + '; complete originals: ' + row.originals.map(file => file.path).join(', ')
    }), '', '## Unresolved inputs', '', ...unresolved.map(pkg => '- ' + (pkg.ecosystem || pkg.kind) + ' ' + (pkg.name || pkg.subject) + (pkg.version ? '@' + pkg.version : '') + ': ' + (pkg.reason || pkg.code)), '',
  ].join('\n')
  contents.set('NOTICES.md', Buffer.from(notices))
  const checkInputs = () => {
    for (const [file, item] of observations) {
      const value = bytes(file, item.limit)
      if (!item.value.equals(value)) throw generatedError('GENERATED_COPY_HASH_MISMATCH', file, hash(item.value), hash(value))
    }
    const current = readGeneratedMaterials(generatedDirectory, componentBytes)
    for (const [name, value] of snapshot.contents) if (!current.contents.get(name)?.equals(value)) throw generatedError('GENERATED_COPY_HASH_MISMATCH', name, hash(value), current.contents.has(name) ? hash(current.contents.get(name)) : null)
  }
  checkInputs()
  return write(path.join(source, 'third-party'), { schemaVersion: 2, kind: 'distribution', status: STATUS, licensesComplete: false,
    buildId, runtimeSha256: hash(runtimeBytes), generatedComponents: { componentPath: 'components.tbl',
      companion: record(COMPANION, snapshot.contents.get(COMPANION)), derivationSha256: snapshot.companion.derivationSha256 },
    packages, missing: unresolved, caveats: CAVEATS }, contents, runtimeBytes, { componentBytes, snapshot }, checkInputs)
}
function readDistribution(source, runtimeBytes, buildId, context) {
  const { contents } = load(path.join(source, 'third-party'), runtimeBytes, 'distribution', buildId, false, context)
  return new Map([...contents].map(([name, value]) => ['third-party/' + name, value]))
}

module.exports = { captureCargo, writeDistribution, readDistribution }
