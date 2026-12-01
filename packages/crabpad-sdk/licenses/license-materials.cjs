// Complete original bytes accompany the candidate. A file inventory is not a
// license grant, final linker map or permission to redistribute the application.
//
// Mainstream license inventory (SBOM-style): generated at build time from the actual dependency
// graph — the Cargo package list for the runtime and the npm packages an esbuild bundle really
// consumed — with every original license text stored verbatim and every unresolved input listed.
// The retired "generated components" attestation (self-pinning verifier, A/B byte reproduction,
// raw traces) was removed on 2026-12-01; components.tbl is an ordinary build output of the UI
// compile step and is covered by the dependency declarations below.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { lockedChecksum, lockPackages, verifyArchiveMembers } = require('./cargo-source.cjs')
const { APPROVAL_PATH, isProduct, ownerApproval, expressionReview } = require('./distribution-approval.cjs')
const { captureAssets, verifyAssets } = require('./redistributed-assets.cjs')
const { captureBundleInputs, verifyBundleInputs } = require('./bundle-license-inputs.cjs')
const STATUS = 'INVENTORY_NOT_DISTRIBUTION_CLEARANCE'
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex')
const MAX_TEXT = 1024 * 1024
const MAX_TOTAL = 32 * 1024 * 1024
const MAX_PACKAGES = 768
const CAVEATS = [
  'The selected Windows Cargo normal/build dependency graph is not a final linker map.',
  'Root and exact-version supplemental originals do not certify every vendored/generated notice.',
  'The application distribution license remains a rights-holder decision.',
  'SPDX OR/AND expressions are preserved; no alternative is selected by this tool.',
]

// Leaf-only check (mainstream packaging): the file itself must exist; ancestors are the user's
// filesystem and are followed as laid out. Linked entries inside a snapshot are refused by list().
function plain(file, missing = false) {
  file = path.resolve(file)
  try { return fs.statSync(file) } catch (error) {
    if (missing && error.code === 'ENOENT') return
    throw error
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
const canonical = value => Array.isArray(value) ? value.map(canonical) : value && typeof value === 'object'
  ? Object.fromEntries(Object.keys(value).sort().map(key => [key, canonical(value[key])])) : value
const encoded = value => Buffer.from(JSON.stringify(canonical(value)))
const packageKey = pkg => [pkg.ecosystem, pkg.name, pkg.version].join(String.fromCharCode(0))
function conflict(pkg, subject, expected, actual) {
  throw new Error(`License material conflict: ${pkg.name}@${pkg.version}: ${subject}; expected=${JSON.stringify(expected)}; actual=${JSON.stringify(actual)}`)
}
function addMaterial(contents, name, value) {
  if (contents.has(name) && !contents.get(name).equals(value)) throw new Error(`License material conflict: ${name}: ${hash(contents.get(name))} vs ${hash(value)}`)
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
function combineNpm(previous, incoming) {
  if (previous.manifestSha256 !== incoming.manifestSha256 || previous.sourceIdentitySha256 !== incoming.sourceIdentitySha256
      || previous.license !== incoming.license) {
    conflict(incoming, 'matching package/manifest/archive identity', incoming.sourceIdentitySha256, previous.sourceIdentitySha256)
  }
  const originals = new Map(previous.licenseFiles.map(file => [file.path, file]))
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
function packageIdentity(pkg, ecosystem) {
  if (!pkg || !['cargo', 'npm'].includes(ecosystem) || typeof pkg.name !== 'string' || !pkg.name || pkg.name.length > 240
      || typeof pkg.version !== 'string' || !pkg.version || pkg.version.length > 100
      || pkg.license !== null && typeof pkg.license !== 'string' || !Array.isArray(pkg.licenseFiles)
      || pkg.licenseFiles.length > 64) throw new Error('Invalid license package identity')
  if (ecosystem === 'cargo' && pkg.sourceEvidence) {
    const evidence = pkg.sourceEvidence, lock = evidence.lockDocument
    if (typeof lock === 'string') {
      if (ecosystem !== 'cargo' || !pkg.source?.startsWith('registry+')
          || Object.keys(evidence).sort().join(',') !== 'archive,checksum,lockDocument,lockDocumentSha256'
          || !/^[a-f0-9]{64}$/.test(evidence.checksum || '') || !/^[a-f0-9]{64}$/.test(evidence.lockDocumentSha256 || '')
          || evidence.archive !== null && typeof evidence.archive !== 'string') throw new Error('Invalid Cargo registry source evidence')
    } else if (ecosystem !== 'cargo' || !pkg.source?.startsWith('registry+')
        || Object.keys(evidence).sort().join(',') !== 'checksum,lockDocument,observedArchiveSha256'
        || !lock || Object.keys(lock).sort().join(',') !== 'path,sha256,size'
        || !/^[a-f0-9]{64}$/.test(lock.sha256 || '') || lock.path !== `cargo/locks/${lock.sha256}.lock`
        || !Number.isSafeInteger(lock.size) || lock.size <= 0 || lock.size > MAX_TEXT
        || !/^[a-f0-9]{64}$/.test(evidence.checksum || '')
        || evidence.observedArchiveSha256 !== null && evidence.observedArchiveSha256 !== evidence.checksum) {
      throw new Error('Invalid Cargo registry source evidence')
    }
  }
  return { ecosystem, name: pkg.name, version: pkg.version, license: pkg.license,
    source: pkg.source || null, features: pkg.features || [], licenseFiles: [] }
}
function collect(packages, ecosystem, contents, observe = bytes) {
  const locks = new Map()
  if (!Array.isArray(packages) || packages.length > MAX_PACKAGES) throw new Error('Invalid bounded license package inventory')
  const seen = new Set()
  return packages.map(pkg => {
    const result = packageIdentity(pkg, ecosystem)
    const key = result.name + String.fromCharCode(0) + result.version
    if (seen.has(key) && ecosystem === 'cargo') throw new Error('Duplicate license package: ' + result.name + '@' + result.version)
    seen.add(key)
    const manifest = pkg.manifest || path.join(pkg.directory, 'package.json')
    const manifestBytes = observe(manifest)
    const archiveMembers = [{ member: 'Cargo.toml', value: manifestBytes }]
    result.manifestSha256 = hash(manifestBytes)
    if (ecosystem === 'npm') Object.assign(result, npmSource(pkg, manifestBytes, contents, observe))
    if (ecosystem === 'cargo' && pkg.sourceEvidence) {
      const { lockDocument, lockDocumentSha256, checksum } = pkg.sourceEvidence
      if (!locks.has(lockDocument)) {
        const lock = observe(lockDocument)
        locks.set(lockDocument, { row: addMaterial(contents, `cargo/locks/${hash(lock)}.lock`, lock), packages: lockPackages(lock) })
      }
      const lock = locks.get(lockDocument)
      if (!pkg.source?.startsWith('registry+') || lock.row.sha256 !== lockDocumentSha256 || lockedChecksum(lock.packages, pkg) !== checksum) {
        conflict(pkg, 'exact Cargo.lock evidence', 'matching registry package and checksum', null)
      }
      result.sourceEvidence = { lockDocument: lock.row, checksum, observedArchiveSha256: null }
    }
    for (const file of pkg.licenseFiles) {
      const value = observe(file.path)
      checked(value, { ...file, size: file.bytes })
      if (ecosystem === 'cargo' && pkg.sourceEvidence) {
        const relative = path.relative(path.dirname(manifest), file.path).split(path.sep).join('/')
        if (relative && !relative.split('/').includes('..') && !path.isAbsolute(relative)) {
          archiveMembers.push({ member: relative, value })
        } else if (file.provenance !== 'exact-version supplemental original') {
          throw new Error(`Cargo license outside package: ${pkg.name}@${pkg.version}/${relative}`)
        }
        if (file.installedPath && file.installedPath !== relative) {
          if (!safeName(file.installedPath)) throw new Error(`Invalid installed Cargo license path: ${file.installedPath}`)
          const installed = observe(path.join(path.dirname(manifest), file.installedPath))
          if (hash(installed) !== file.installedSha256) throw new Error(`Installed Cargo license changed: ${pkg.name}@${pkg.version}/${file.installedPath}`)
          archiveMembers.push({ member: file.installedPath, value: installed })
        }
      }
      const name = 'texts/' + hash(value) + '.txt'
      addMaterial(contents, name, value)
      result.licenseFiles.push({ path: name, size: value.length, sha256: hash(value),
        originalName: path.basename(file.path), ...(file.source ? { source: file.source } : {}),
        ...(file.sourceRevision ? { sourceRevision: file.sourceRevision } : {}),
        ...(file.packageRevision ? { packageRevision: file.packageRevision } : {}),
        ...(file.installedPath ? { installedPath: file.installedPath, installedSha256: file.installedSha256 } : {}),
        ...(file.provenance ? { provenance: file.provenance } : {}) })
    }
    if (ecosystem === 'cargo' && pkg.sourceEvidence) {
      result.sourceEvidence.observedArchiveSha256 = verifyArchiveMembers(pkg.sourceEvidence.archive, pkg, pkg.sourceEvidence.checksum, archiveMembers)
    }
    return result
  })
}
function missing(packages, distribution = false) {
  const rows = packages.filter(pkg => !pkg.license || !pkg.licenseFiles.length).map(pkg => ({
    ecosystem: pkg.ecosystem, name: pkg.name, version: pkg.version,
    reason: !pkg.license ? 'no license expression declared' : 'no complete original license/notice found',
  }))
  if (distribution) {
    rows.push(...packages.filter(pkg => pkg.ecosystem === 'npm' && !pkg.source).map(pkg => ({
      ecosystem: pkg.ecosystem, name: pkg.name, version: pkg.version, reason: 'selected npm source identity unresolved (source:null)',
    })))
  }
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
const DISTRIBUTION_KEYS = ['schemaVersion', 'kind', 'status', 'licensesComplete', 'buildId', 'runtimeSha256', 'packages', 'missing', 'files', 'caveats']
const distributionCaveats = product => product ? [
  ...CAVEATS.filter(line => !line.includes('rights-holder decision')),
  'Non-bundle assets have a separate manifest. Pinned local bytes do not establish upstream model or static-font identity.',
  'Notices for generated/vendored dependencies and obligations for models/assets still require review; this is not a redistribution decision.',
] : CAVEATS
function verifyCargoSources(pkg, result, locks, required) {
  const evidence = pkg.sourceEvidence
  if (!evidence) {
    if (required && pkg.source?.startsWith('registry+')) conflict(pkg, 'registry lock evidence', 'exact registry lock entry', null)
    return
  }
  if (Object.keys(pkg).sort().join(',') !== 'ecosystem,features,license,licenseFiles,manifestSha256,name,source,sourceEvidence,version') {
    throw new Error(`Invalid Cargo package inventory fields: ${pkg.name}`)
  }
  const row = evidence.lockDocument
  if (!pkg.source?.startsWith('registry+') || !row || row.path !== `cargo/locks/${row.sha256}.lock` || !result.has(row.path)) {
    conflict(pkg, 'portable Cargo.lock evidence', 'listed lock document', row?.path)
  }
  const lock = result.get(row.path)
  if (!locks.has(row.path)) locks.set(row.path, { row: record(row.path, lock), packages: lockPackages(lock) })
  const actual = locks.get(row.path)
  if (actual.row.sha256 !== row.sha256 || actual.row.size !== row.size || lockedChecksum(actual.packages, pkg) !== evidence.checksum
      || evidence.observedArchiveSha256 !== null && evidence.observedArchiveSha256 !== evidence.checksum) {
    conflict(pkg, 'portable registry checksum', 'matching selected lock entry and archive observation', evidence.checksum)
  }
}
function schema(inventory, kind, runtimeBytes, buildId) {
  if (inventory?.schemaVersion !== 1 || inventory.status !== STATUS || inventory.licensesComplete !== false
      || inventory.kind !== kind || !Array.isArray(inventory.packages) || !inventory.packages.length || inventory.packages.length > MAX_PACKAGES
      || !Array.isArray(inventory.files) || inventory.files.length > 4096 || !Array.isArray(inventory.missing)) {
    throw new Error('Invalid license inventory certification/schema')
  }
  if (inventory.runtimeSha256 !== hash(runtimeBytes)) throw new Error('License material runtime identity mismatch')
  if (kind === 'distribution') {
    const product = isProduct(inventory.packages)
    if (product && !inventory.ownerApproval) throw new Error('CrabPad owner approval evidence is required')
    const keys = product ? [...DISTRIBUTION_KEYS, 'ownerApproval', 'expressionReview', 'bundleInputs', 'assetLicenses'] : DISTRIBUTION_KEYS
    if (JSON.stringify(Object.keys(inventory).sort()) !== JSON.stringify([...keys].sort())) throw new Error('Distribution inventory must carry exactly the declared fields')
    if (inventory.buildId !== buildId) throw new Error('License material build generation mismatch')
  }
}
function load(directory, runtimeBytes, kind, buildId, pending = false) {
  directory = path.resolve(directory)
  const inventoryBytes = bytes(path.join(directory, 'inventory.json'), 2 * MAX_TEXT)
  const inventory = JSON.parse(inventoryBytes.toString('utf8'))
  schema(inventory, kind, runtimeBytes, buildId)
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
  const packages = new Set(), locks = new Map()
  const product = kind === 'distribution' && isProduct(inventory.packages)
  for (const pkg of inventory.packages) {
    packageIdentity(pkg, pkg.ecosystem)
    const key = `${pkg.ecosystem}\0${pkg.name}\0${pkg.version}`
    if (packages.has(key) || !/^[a-f0-9]{64}$/.test(pkg.manifestSha256)
        || kind === 'cargo' && pkg.ecosystem !== 'cargo') throw new Error('Invalid/duplicate license package identity')
    packages.add(key)
    if (pkg.ecosystem === 'cargo') verifyCargoSources(pkg, result, locks, product)
    for (const file of pkg.licenseFiles) {
      if (!result.has(file.path)) throw new Error(`Missing license material: ${file.path}`)
      checked(result.get(file.path), file)
    }
  }
  if (kind === 'distribution') {
    if (product) {
      const approval = ownerApproval(result.get(APPROVAL_PATH), inventory.packages, buildId, inventory.runtimeSha256)
      if (!encoded(approval).equals(encoded(inventory.ownerApproval))) throw new Error('CrabPad owner approval identity mismatch')
      if (!Array.isArray(inventory.expressionReview) || !encoded(expressionReview(inventory.packages)).equals(encoded(inventory.expressionReview))) throw new Error('CrabPad SPDX expression review inventory mismatch')
      if (!Array.isArray(inventory.caveats) || !encoded(distributionCaveats(true)).equals(encoded(inventory.caveats))) throw new Error('CrabPad clearance caveats mismatch')
      verifyBundleInputs(inventory.bundleInputs, result, buildId)
      verifyAssets(inventory.assetLicenses, result)
    }
    if (!result.has('NOTICES.md')) throw new Error('Missing license distribution notices')
    for (const pkg of inventory.packages.filter(pkg => pkg.ecosystem === 'npm')) validateNpmSource(pkg, result)
  }
  if (JSON.stringify(missing(inventory.packages, kind === 'distribution')) !== JSON.stringify(inventory.missing)) throw new Error('License unresolved inventory mismatch')
  return { inventory, contents: result }
}
function write(directory, inventory, contents, runtimeBytes, checkInputs = () => {}) {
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
      const actual = bytes(path.join(directory, name), name === 'inventory.json' ? 2 * MAX_TEXT : MAX_TEXT)
      if (!actual.equals(expected)) throw new Error('License material size/hash mismatch: ' + name)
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
    if (inventory.kind === 'distribution') {
      checkCopies()
      load(directory, runtimeBytes, inventory.kind, inventory.buildId, true)
    }
    checkInputs()
    if (inventory.kind === 'distribution') {
      checkCopies()
      load(directory, runtimeBytes, inventory.kind, inventory.buildId, true)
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
// One distribution inventory per build: the runtime's Cargo snapshot plus the npm packages the
// bundle actually consumed, each with its original license texts. components.tbl is observed so
// the write fails if the compiled component table changes underneath it.
function writeDistribution({ source, buildId, runtime, cargoDirectory, javascript, approval, assetLicenseIndex, bundleMetadata }) {
  if (typeof buildId !== 'string' || !/^[a-zA-Z0-9][a-zA-Z0-9+._-]{0,199}$/.test(buildId)) throw new Error('Invalid license material build ID')
  const observations = new Map()
  const observe = (file, limit = MAX_TEXT) => {
    file = path.resolve(file)
    const value = bytes(file, limit)
    if (observations.has(file) && !observations.get(file).value.equals(value)) throw new Error(`License input changed during capture: ${file}`)
    observations.set(file, { value, limit })
    return value
  }
  const runtimeBytes = observe(runtime, 64 * MAX_TEXT)
  // Candidates that ship a compiled component table bind its bytes; the product package embeds
  // its tables in the executable and has no such file.
  const componentTable = path.join(source, 'components.tbl')
  if (fs.existsSync(componentTable)) observe(componentTable, 64 * MAX_TEXT)
  const cargo = load(cargoDirectory, runtimeBytes, 'cargo')
  const contents = new Map([...cargo.contents].filter(([name]) => name !== 'inventory.json'))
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
    const declared = new Set(javascript.filter(pkg => Array.isArray(pkg.inputs) && !pkg.inputs.length).map(packageKey))
  const packages = [...cargo.inventory.packages, ...[...merged.values()].sort((a, b) => packageKey(a).localeCompare(packageKey(b)))]
  if (packages.length > MAX_PACKAGES) throw new Error('Invalid bounded license package inventory')
  const unresolved = missing(packages, true)
  const product = isProduct(packages)
  const approvalBytes = approval ? observe(approval) : null
  const runtimeSha256 = hash(runtimeBytes)
  const caveats = distributionCaveats(product)
  let productEvidence = {}, assetGroups = []
  if (product) {
    const approved = ownerApproval(approvalBytes, packages, buildId, runtimeSha256)
    contents.set(APPROVAL_PATH, approvalBytes)
    if (!assetLicenseIndex || !bundleMetadata) throw new Error('CrabPad asset and esbuild license evidence is required')
    const assetLicenses = captureAssets(source, assetLicenseIndex, contents)
    assetGroups = verifyAssets(assetLicenses, contents)
    const bundleInputs = captureBundleInputs(bundleMetadata, contents)
    verifyBundleInputs(bundleInputs, contents, buildId, source)
    productEvidence = { ownerApproval: approved, expressionReview: expressionReview(packages), bundleInputs, assetLicenses }
  }
  const notices = [
    '# Third-party original license materials', '', STATUS, '',
    'This inventory does not grant a main-project license or certify redistribution. Missing inputs remain listed below.', '',
    ...(product ? ['## CrabPad application owner approval', '',
      `swords approved distribution of CrabPad-owned application material under Apache-2.0. Evidence: ${APPROVAL_PATH} (SHA-256: ${productEvidence.ownerApproval.evidence.sha256}).`,
      'This is a record of the owner statement, not a signature or a third-party grant.',
      `Build: ${buildId}; runtime SHA-256: ${runtimeSha256}.`,
      `Compound/legacy expressions pending review: ${productEvidence.expressionReview.length} (see inventory.json).`, ''] : []),
    ...caveats.map(value => '- ' + value), '', '## Dependency declarations', '',
    ...packages.map(pkg => '- ' + pkg.ecosystem + ' ' + pkg.name + '@' + pkg.version + ': ' + (pkg.license || 'UNRESOLVED') + '; original texts: ' + (pkg.licenseFiles.map(file => file.path).join(', ') || 'MISSING')
      + (declared.has(packageKey(pkg)) ? '; role: declared input of components.tbl (not consumed by the bundle)' : '')),
    '', '## Compiled component data', '',
    '- components.tbl is a build output of the UI compile step; its inputs are the npm packages declared above (component library) and are not redistributed as source.',
    ...(product ? ['', '## Other shipped assets', '',
      ...assetGroups.map(group => `- ${group.id}: ${group.license}. ${group.evidence} Materials: ${group.materials.map(row => `asset-texts/${row.sha256}.txt`).join(', ')}.`),
      '', `Asset identities and sources: ${productEvidence.assetLicenses.path}. Actual bundle input names: ${productEvidence.bundleInputs.path}.`] : []),
    '', '## Unresolved inputs', '', ...unresolved.map(pkg => '- ' + pkg.ecosystem + ' ' + pkg.name + '@' + pkg.version + ': ' + pkg.reason), '',
  ].join('\n')
  contents.set('NOTICES.md', Buffer.from(notices))
  const checkInputs = () => {
    for (const [file, item] of observations) {
      const value = bytes(file, item.limit)
      if (!item.value.equals(value)) throw new Error(`License input changed during capture: ${file}`)
    }
  }
  checkInputs()
  return write(path.join(source, 'third-party'), { schemaVersion: 1, kind: 'distribution', status: STATUS, licensesComplete: false,
    buildId, runtimeSha256, packages, missing: unresolved, caveats, ...productEvidence }, contents, runtimeBytes, checkInputs)
}
function readDistribution(source, runtimeBytes, buildId) {
  const { inventory, contents } = load(path.join(source, 'third-party'), runtimeBytes, 'distribution', buildId)
  if (isProduct(inventory.packages)) {
    verifyBundleInputs(inventory.bundleInputs, contents, buildId, source)
    verifyAssets(inventory.assetLicenses, contents, source)
  }
  return new Map([...contents].map(([name, value]) => ['third-party/' + name, value]))
}

module.exports = { captureCargo, writeDistribution, readDistribution }
