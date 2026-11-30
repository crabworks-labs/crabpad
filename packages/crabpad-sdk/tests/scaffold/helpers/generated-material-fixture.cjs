'use strict'
const { testTempRoot } = require('../../helpers/project-temp.cjs')
// Data-only fixture. Every source/evidence byte is an actual temporary file;
// nothing executes the production generator or mutates installed node_modules.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const REPO = path.resolve(__dirname, '../../../../..')
const MODULE = path.join(REPO, 'packages/crabpad-sdk/licenses/generated-materials.cjs')
const COMPANION = 'generated/components.v1.json'
const PIPELINE = 'extract-naive-styles/1'
const O1 = '2c99595f1c2723ceb24fd513bb3ae2bbc90927f8e43039b940320eae2842c528'
const O2 = '306f57de421d7ef77f7dc145e1234f9c0ec76b710d28769b4d98ef3c4f8a64bd'
const STYLE_PATHS = [
  'es/_styles/global/index.cssr.mjs',
  ...['button', 'card', 'alert', 'message', 'notification', 'checkbox', 'switch', 'tag', 'data-table']
    .map(name => 'es/' + name + '/src/styles/index.cssr.mjs'),
  'es/form/src/styles/form.cssr.mjs', 'es/form/src/styles/form-item.cssr.mjs',
  'es/input/src/styles/input.cssr.mjs', 'es/radio/src/styles/radio.cssr.mjs',
  'es/radio/src/styles/radio-group.cssr.mjs',
  ...['divider', 'spin', 'icon', 'empty', 'pagination'].map(name => 'es/' + name + '/src/styles/index.cssr.mjs'),
  ...['close', 'loading', 'wave', 'icon', 'clear'].map(name => 'es/_internal/' + name + '/src/styles/index.cssr.mjs'),
  ...['select', 'popover', 'dropdown'].map(name => 'es/' + name + '/src/styles/index.cssr.mjs'),
  ...['selection', 'select-menu', 'scrollbar'].map(name => 'es/_internal/' + name + '/src/styles/index.cssr.mjs'),
  'es/modal/src/styles/index.cssr.mjs', 'es/slider/src/styles/index.cssr.mjs',
]
function digest(value) { return { size: value.length, sha256: crypto.createHash('sha256').update(value).digest('hex') } }
function fileRow(name, value) { return { path: name, ...digest(value) } }
function canonicalJSON(value, key = '') {
  if (Array.isArray(value)) {
    const rows = value.map(row => JSON.parse(canonicalJSON(row)))
    if (key !== 'argv' && key !== 'runs') rows.sort((a, b) => {
      const id = row => row && typeof row === 'object' ? row.id ?? row.path ?? row.inputId ?? row.packageId ?? JSON.stringify(row) : String(row)
      const x = id(a), y = id(b)
      return x < y ? -1 : x > y ? 1 : 0
    })
    return JSON.stringify(rows)
  }
  if (value && typeof value === 'object') {
    const result = Object.create(null)
    for (const name of Object.keys(value).sort()) result[name] = JSON.parse(canonicalJSON(value[name], name))
    return JSON.stringify(result)
  }
  return JSON.stringify(value)
}
function canonicalDigest(value) { return digest(Buffer.from(canonicalJSON(value))).sha256 }
function sourceIdentity(pkg) {
  return canonicalDigest({ ecosystem: 'npm', name: pkg.name, version: pkg.version,
    manifest: { size: pkg.source.manifest.size, sha256: pkg.source.manifest.sha256 },
    resolved: pkg.source.resolved, integrity: pkg.source.integrity, gitHead: pkg.source.gitHead })
}
function inputIdentity(record) {
  return canonicalDigest({ pipeline: record.pipeline,
    inputs: record.inputs.map(({ id, root, path: inputPath, role, bytes, packageId }) => ({ id, root, path: inputPath, role, bytes, packageId })),
    packages: record.packages.map(({ id, ecosystem, name, version, license, sourceIdentitySha256 }) => ({ id, ecosystem, name, version, license, sourceIdentitySha256 })),
    adaptations: record.adaptations, execution: record.execution })
}
function derivationIdentity(record, trace, proofs) {
  const v = record.verification
  return canonicalDigest({ pipeline: record.pipeline, inputsSha256: record.inputsSha256,
    component: record.component, associations: record.associations,
    verification: { state: v.state, traceSchemaVersion: v.traceSchemaVersion, verifier: v.verifier,
      declaredEntries: v.declaredEntries, events: trace.events, sourceProofs: proofs.flatMap(proof => proof.files),
      normallyClosed: v.normallyClosed, droppedEvents: v.droppedEvents, returnedSourceDisk: v.returnedSourceDisk } })
}
function ordinaryFixturePath(file, directory = false) {
  const resolved = path.resolve(file), scratch = testTempRoot(REPO)
  if (resolved !== scratch && !resolved.startsWith(scratch + path.sep)) throw new Error('Generated fixture scratch must remain under the external project temp root')
  let current = path.parse(resolved).root
  const root = fs.lstatSync(current)
  if (!root.isDirectory() || root.isSymbolicLink()) throw new Error('Fixture requires ordinary unlinked root: ' + current)
  const parts = resolved.slice(current.length).split(path.sep).filter(Boolean)
  for (let i = 0; i < parts.length; i++) {
    const spelling = fs.readdirSync(current).find(name => name.toLowerCase() === parts[i].toLowerCase())
    if (spelling !== undefined && spelling !== parts[i]) throw new Error('Fixture requires case-correct ordinary path: ' + resolved)
    current = path.join(current, parts[i]); let stat
    try { stat = fs.lstatSync(current) } catch (e) { if (e.code === 'ENOENT') return resolved; throw e }
    if (stat.isSymbolicLink()) throw new Error('Fixture rejects symbolic/junction/link path: ' + current)
    if (i < parts.length - 1 || directory) { if (!stat.isDirectory()) throw new Error('Fixture requires ordinary directory ancestor: ' + current) }
    else if (!stat.isFile() || stat.nlink !== 1) throw new Error('Fixture requires ordinary single-link file: ' + current)
  }
  return resolved
}
function createGeneratedMaterialFixture(baseDirectory) {
  const base = path.resolve(baseDirectory || path.join(testTempRoot(REPO), 'generated-material-fixtures'))
  const scratch = testTempRoot(REPO) + path.sep
  if (!base.startsWith(scratch)) throw new Error('Generated fixture scratch must remain under the external project temp root')
  ordinaryFixturePath(base, true); fs.mkdirSync(base, { recursive: true }); ordinaryFixturePath(base, true)
  const root = fs.mkdtempSync(path.join(base, 'fixture-')); ordinaryFixturePath(root, true)
  const roots = { repo: path.join(root, 'source'), node: path.join(root, 'node'), compiler: path.join(root, 'compiler') }
  const evidenceDirectory = path.join(root, 'evidence')
  const outDir = path.join(root, 'snapshot')
  const files = new Map()
  const write = (file, value) => {
    ordinaryFixturePath(file); ordinaryFixturePath(path.dirname(file), true)
    fs.mkdirSync(path.dirname(file), { recursive: true }); ordinaryFixturePath(path.dirname(file), true); ordinaryFixturePath(file)
    if (fs.existsSync(file)) fs.readFileSync(file)
    fs.writeFileSync(file, value); ordinaryFixturePath(file)
    return value
  }
  const writeMaterial = (name, value) => {
    const data = Buffer.isBuffer(value) ? value : Buffer.from(value)
    files.set(name, data); write(path.join(evidenceDirectory, name), data)
    return fileRow(name, data)
  }
  const writeJSON = (name, value, canonical = false) => writeMaterial(name,
    Buffer.from((canonical ? canonicalJSON(value) : JSON.stringify(value, null, 2)) + (canonical ? '' : '\n')))
  const inputs = []
  const addInput = (id, inputPath, role, packageId = null, snapshotPath = null, text = null, rootId = 'repo') => {
    const data = Buffer.from(text ?? '// fixture ' + id + '\n')
    write(path.join(roots[rootId], inputPath), data)
    const row = { id, root: rootId, path: inputPath, role, bytes: digest(data), packageId,
      snapshot: snapshotPath ? writeMaterial(snapshotPath, data) : null }
    inputs.push(row); return row
  }
  const producer = addInput('producer', 'packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs', 'producer')
  addInput('js-encoder', 'packages/crabpad-sdk/crabpad/tools/vue-nativec/tbl.mjs', 'js-encoder')
  addInput('radio-lowering', 'packages/crabpad-sdk/crabpad/tools/vue-nativec/radio-decoration.mjs', 'radio-lowering')
  for (const [i, name] of STYLE_PATHS.entries()) addInput('style-' + String(i).padStart(2, '0'),
    'ui/node_modules/naive-ui/' + name, 'style-module', 'naive-ui')
  addInput('css-render-helper', 'ui/node_modules/css-render/lib/index.js', 'import-helper', 'css-render')
  addInput('bem-helper', 'ui/node_modules/@css-render/plugin-bem/lib/index.js', 'import-helper', 'css-render-bem')
  const follower = addInput('follower-original', 'ui/node_modules/vueuc/es/binder/src/Follower.js',
    'follower-original', 'vueuc', 'sources/vueuc/Follower.js')
  const glue = addInput('native-glue', 'tools/helpers/native-glue.js', 'native-glue', null, 'sources/native-glue.js')
  addInput('rust-driver', 'backend/crates/crabpad-tools/src/styles.rs', 'rust-driver')
  addInput('css-parser', 'backend/crates/crabpad-stylec/src/css.rs', 'css-parser')
  addInput('table-encoder', 'backend/crates/crabpad-stylec/src/table.rs', 'table-encoder')
  addInput('source-verifier', 'packages/crabpad-sdk/crabpad/tools/materials/trace-generated-modules.cjs', 'source-verifier')
  addInput('node', 'node.exe', 'node-executable', null, null, 'fixture executable: Node\n', 'node')
  addInput('compiler', 'crabpad-tools.exe', 'compiler-executable', null, null, 'fixture executable: Rust CSS compiler\n', 'compiler')
  const specs = [
    ['naive-ui', 'naive-ui', '2.45.3', 'direct-style-data', O1],
    ['vueuc', 'vueuc', '0.4.66', 'adapted-glue', O2],
    ['css-render', 'css-render', '0.15.14', 'transform', O2],
    ['css-render-bem', '@css-render/plugin-bem', '0.15.14', 'transform', O2],
  ]
  const lock = { name: 'generated-material-fixture', lockfileVersion: 3, packages: { '': { name: 'generated-material-fixture', version: '1.0.0' } } }
  const manifests = new Map()
  for (const [id, name, version] of specs) {
    const manifest = { name, version, license: 'MIT', main: 'lib/index.js',
      ...(name.includes('css-render') ? { gitHead: '9345145da71707d1d05a99c1d3a6e89315ac0574' } : {}) }
    const entry = { version, license: 'MIT', resolved: 'https://registry.npmjs.org/' + name + '/-/' + name.replace('@css-render/', '') + '-' + version + '.tgz',
      integrity: 'sha512-' + Buffer.alloc(64, id.length).toString('base64') }
    lock.packages['node_modules/' + name] = entry
    const data = Buffer.from(JSON.stringify(manifest, null, 2) + '\n')
    const input = addInput('manifest-' + id, 'ui/node_modules/' + name + '/package.json', 'manifest', id, 'metadata/manifests/' + id + '.json', data)
    manifests.set(id, { manifest, row: input.snapshot })
  }
  const lockData = Buffer.from(JSON.stringify(lock, null, 2) + '\n')
  const lockInput = addInput('lock-document', 'ui/package-lock.json', 'lock', null, 'metadata/package-lock.json', lockData)
  const originals = new Map()
  for (const [sha, staged] of [[O1, 'naive-ui-2.45.3-LICENSE.txt'], [O2, 'vueuc-0.4.66-LICENSE.txt']]) {
    const data = fs.readFileSync(path.join(REPO, 'assets/licenses', staged))
    if (data.length !== 1065 || digest(data).sha256 !== sha) throw new Error('Fixture original staging identity mismatch: ' + staged)
    originals.set(sha, writeMaterial('texts/' + sha + '.txt', data))
  }
  const packages = specs.map(([id, name, version]) => {
    const entry = lock.packages['node_modules/' + name]
    const source = { manifest: manifests.get(id).row, lockDocument: lockInput.snapshot, lockKey: 'node_modules/' + name,
      lockEntry: writeJSON('metadata/lock/' + id + '.json', entry, true), resolved: entry.resolved, integrity: entry.integrity,
      gitHead: manifests.get(id).manifest.gitHead || null }
    const pkg = { id, ecosystem: 'npm', name, version, license: 'MIT', source, sourceIdentitySha256: '' }
    pkg.sourceIdentitySha256 = sourceIdentity(pkg)
    return pkg
  })
  for (const [id, , , , sha] of specs) addInput('license-' + id, 'assets/licenses/' + (sha === O1 ? 'naive-ui-2.45.3-LICENSE.txt' : 'vueuc-0.4.66-LICENSE.txt'),
    'license-original', id, 'texts/' + sha + '.txt', files.get('texts/' + sha + '.txt'))
  const componentBytes = Buffer.from('CRABPAD_COMPONENT_TABLE\tversion=2\trules=3\nfixture-declared-data\n')
  const execution = { nodeVersion: process.version, platform: process.platform, architecture: process.arch,
    argv: ['--require', '${repo}/packages/crabpad-sdk/crabpad/tools/materials/trace-generated-modules.cjs', '${repo}/packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs', '${repo}',
      '--out-root', '${output}', '--tools', '${compiler}/crabpad-tools.exe'],
    settings: { CRABPAD_UI_ROOT: '${repo}/ui', CRABPAD_NAIVE_ROOT: '${repo}/ui/node_modules/naive-ui',
      CRABPAD_OUT_ROOT: '${output}', TEMP: '${output}/.tmp/te', TMP: '${output}/.tmp/te',
      NODE_DISABLE_COMPILE_CACHE: '1', NODE_OPTIONS: null, timeoutMs: 120000 } }
  // A sentinel avoids template interpolation in the agent's writer; the runtime
  // fixture always exposes the literal stable root notation, never controls.
  const rootTokens = value => typeof value === 'string' ? value.replaceAll('\u0000', '$').replaceAll('$', '$') : value
  execution.argv = execution.argv.map(rootTokens)
  for (const name of Object.keys(execution.settings)) execution.settings[name] = rootTokens(execution.settings[name])
  const declared = inputs.filter(row => ['producer', 'js-encoder', 'radio-lowering', 'style-module'].includes(row.role)).map(row => row.id).sort()
  const record = { schemaVersion: 1, kind: 'generated-components', status: 'INVENTORY_NOT_DISTRIBUTION_CLEARANCE', licensesComplete: false,
    component: fileRow('components.tbl', componentBytes), pipeline: PIPELINE, inputs, packages,
    associations: specs.map(([id, , , role, sha]) => ({ packageId: id, componentPath: 'components.tbl', role, originals: [originals.get(sha)] })),
    adaptations: [{ id: 'vueuc-follower-native-glue', ownerPackageId: 'vueuc', originalInputId: follower.id,
      nativeInputIds: [producer.id, glue.id], description: 'The three hardcoded native GLUE rules adapt the original vueuc Follower positioning/pointer-events shell; source association is not a claim of module loading.' }],
    execution, inputsSha256: '', derivationSha256: '', reproduction: { runs: [], byteEqual: true },
    verification: { state: 'UNVERIFIED', traceSchemaVersion: 2, trace: null, sourceProofs: [],
      verifier: digest(fs.readFileSync(MODULE)), events: 0, declaredEntries: declared, fileLoads: 0, verifiedFiles: 0,
      normallyClosed: true, droppedEvents: 0, returnedSourceDisk: 'VERIFIED' },
    scope: 'DECLARED_COMPONENT_PIPELINE', allInputsAudited: false, semanticOriginalAudited: false, missing: [] }
  let trace, proofs
  function refreshIdentities() {
    for (const pkg of packages) pkg.sourceIdentitySha256 = sourceIdentity(pkg)
    record.inputsSha256 = inputIdentity(record)
    const observed = inputs.filter(row => ['producer', 'js-encoder', 'radio-lowering', 'style-module', 'import-helper'].includes(row.role))
    const rawEvents = observed.map(row => ({ url: 'file:///' + path.join(roots[row.root], row.path).replaceAll('\\', '/'),
      path: path.join(roots[row.root], row.path), format: row.role === 'import-helper' ? 'commonjs' : 'module',
      sourceBytes: row.bytes.size, sourceSha256: row.bytes.sha256, fileSourceCovered: true }))
    for (const builtin of ['node:fs', 'node:path', 'node:url', 'node:child_process']) rawEvents.push({ url: builtin, path: null, format: 'builtin', sourceBytes: null, sourceSha256: null, fileSourceCovered: true })
    const rawTrace = { schemaVersion: 1, mechanism: 'node:module.registerHooks synchronous load around nextLoad',
      node: execution.nodeVersion, execPath: path.join(roots.node, 'node.exe'), repo: roots.repo, exitCode: 0,
      closedNormally: true, attempted: rawEvents.length, eventCount: rawEvents.length, dropped: 0, maxEvents: 10000, events: rawEvents }
    const rawRow = writeJSON('raw/module-loads-v2.json', rawTrace)
    trace = { schemaVersion: 2, kind: 'generated-module-trace', pipeline: PIPELINE, binding: 'NORMALIZED_DECLARED_CHECKPOINT', raw: rawRow,
      inputsSha256: record.inputsSha256, verifier: record.verification.verifier, nodeVersion: execution.nodeVersion,
      declaredEntries: declared, normallyClosed: true, droppedEvents: 0,
      events: rawEvents.map((row, i) => ({ id: 'event-' + String(i).padStart(6, '0'), inputId: row.path ? observed[i].id : null,
        builtin: row.path ? null : row.url, format: row.format, returnedSource: row.path ? { size: row.sourceBytes, sha256: row.sourceSha256 } : null })) }
    record.verification.trace = writeJSON('evidence/trace.v2.json', trace)
    record.verification.events = trace.events.length; record.verification.fileLoads = observed.length; record.verification.verifiedFiles = observed.length
    const rawResults = observed.map(row => ({ path: row.path, expected: { bytes: row.bytes.size, sha256: row.bytes.sha256 },
      observed: { bytes: row.bytes.size, sha256: row.bytes.sha256, exists: true }, match: true }))
    const rawProof = { schemaVersion: 1, status: 'PASS_OBSERVED_RETURNED_SOURCE_MATCHES_CURRENT_DISK', started: '2026-11-15T16:59:17.255Z', finished: '2026-11-15T16:59:43.089Z',
      input: { path: 'frozen/resumed-observed-module-inputs-01.json', sha256: digest(Buffer.from(JSON.stringify(rawResults))).sha256 },
      traceIdentity: { sha256: rawRow.sha256, bytes: rawRow.size, eventCount: rawEvents.length }, checked: observed.length, matched: observed.length, results: rawResults, fullOSAndNonmoduleReadClosureVerified: false }
    const proof = { schemaVersion: 2, kind: 'generated-source-proof', binding: 'NORMALIZED_DECLARED_CHECKPOINT',
      raw: writeJSON('raw/module-disk-proof-01.json', rawProof), trace: { size: record.verification.trace.size, sha256: record.verification.trace.sha256 },
      inputsSha256: record.inputsSha256, verifier: record.verification.verifier,
      files: observed.map(row => ({ inputId: row.id, returnedSource: row.bytes, disk: row.bytes })) }
    proofs = [proof]; record.verification.sourceProofs = [writeJSON('evidence/source-proof.v2.json', proof)]
    const compiler = inputs.find(row => row.role === 'compiler-executable').bytes
    record.reproduction.runs = ['A', 'B'].map(label => {
      const runName = label.toLowerCase(), out = path.join(root, 'frozen/run-' + runName)
      const rawReceipt = { status: 'GENERATION_AND_TRACE_SHAPE_PASS', attempt: 1, run: runName,
        exe: path.join(roots.node, 'node.exe'), args: ['--require', path.join(roots.repo, 'packages/crabpad-sdk/crabpad/tools/materials/trace-generated-modules.cjs'),
          path.join(roots.repo, 'packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs'), roots.repo, '--out-root', out, '--tools', path.join(roots.compiler, 'crabpad-tools.exe')],
        cwd: roots.repo, TEMP: path.join(out, '.tmp/te'), TMP: path.join(out, '.tmp/te'),
        explicitRoots: { uiRoot: path.join(roots.repo, 'ui'), naiveRoot: path.join(roots.repo, 'ui/node_modules/naive-ui'), outRoot: out },
        trace: { path: 'frozen/run-' + runName + '/module-loads-v2.json', bytes: rawRow.size, sha256: rawRow.sha256,
          node: execution.nodeVersion, eventCount: rawEvents.length, closedNormally: true, dropped: 0,
          expectedEntryCount: declared.length, missingExpectedModuleEntries: [], uncoveredFileLoads: [], error: null,
          traceShapeHealthy: true, returnedSourceVsDiskVerification: 'pending independent OPS hash checks', allOSAndNonmoduleReadClosureVerified: false },
        started: '2026-11-15T16:45:11.297Z', noRetry: true, finished: '2026-11-15T16:45:13.790Z', generatorInvocations: 1,
        exitCode: 0, signal: null, error: null,
        stdout: { path: 'frozen/run-' + runName + '/generator.stdout.log', bytes: 7, sha256: digest(Buffer.from('fixture')).sha256 },
        stderr: { path: 'frozen/run-' + runName + '/generator.stderr.log', bytes: 0, sha256: digest(Buffer.alloc(0)).sha256 },
        artifact: { path: 'frozen/run-' + runName + '/components.tbl', bytes: componentBytes.length, sha256: digest(componentBytes).sha256 },
        diagnostic: { path: 'frozen/run-' + runName + '/diagnostic.json', bytes: 2, sha256: digest(Buffer.from('{}')).sha256 },
        compilerBefore: { bytes: compiler.size, sha256: compiler.sha256 }, compilerAfter: { bytes: compiler.size, sha256: compiler.sha256 },
        inputChanges: [], artifactMatchesInherited: true, legalOrHistoricGenerationClearanceClaimed: false, noInheritedTableOverwrite: true }
      const receipt = { schemaVersion: 1, kind: 'generated-run-receipt', pipeline: PIPELINE, binding: 'NORMALIZED_DECLARED_CHECKPOINT',
        raw: writeJSON('raw/run-' + runName + '.receipt.json', rawReceipt), label, exitCode: 0, signal: null, error: null,
        inputsSha256: record.inputsSha256, output: digest(componentBytes), trace: { size: record.verification.trace.size, sha256: record.verification.trace.sha256 },
        verifier: record.verification.verifier, execution }
      return { label, receipt: writeJSON('evidence/run-' + runName + '.receipt.json', receipt), exitCode: 0,
        inputsSha256: record.inputsSha256, output: digest(componentBytes) }
    })
    record.derivationSha256 = derivationIdentity(record, trace, proofs)
    return record
  }
  function rehashEvidence() {
    const update = row => Object.assign(row, fileRow(row.path, fs.readFileSync(path.join(evidenceDirectory, row.path))))
    update(record.verification.trace)
    for (const row of record.verification.sourceProofs) {
      const proof = JSON.parse(fs.readFileSync(path.join(evidenceDirectory, row.path), 'utf8'))
      proof.trace = { size: record.verification.trace.size, sha256: record.verification.trace.sha256 }
      writeJSON(row.path, proof); update(row)
    }
    for (const run of record.reproduction.runs) {
      const receipt = JSON.parse(fs.readFileSync(path.join(evidenceDirectory, run.receipt.path), 'utf8'))
      receipt.trace = { size: record.verification.trace.size, sha256: record.verification.trace.sha256 }
      writeJSON(run.receipt.path, receipt); update(run.receipt)
    }
    trace = JSON.parse(fs.readFileSync(path.join(evidenceDirectory, record.verification.trace.path), 'utf8'))
    proofs = record.verification.sourceProofs.map(row => JSON.parse(fs.readFileSync(path.join(evidenceDirectory, row.path), 'utf8')))
    record.derivationSha256 = derivationIdentity(record, trace, proofs)
    return record
  }
  refreshIdentities()
  const args = { outDir, evidenceDirectory, componentBytes, runBytes: { A: Buffer.from(componentBytes), B: Buffer.from(componentBytes) }, runEvidence: record, roots }
  return { args, root, directory: outDir, inputs, files, writeJSON, refreshIdentities, rehashEvidence,
    capture: () => require(MODULE).captureGeneratedMaterials(args), companionPath: COMPANION }
}
module.exports = { createGeneratedMaterialFixture, canonicalJSON, canonicalDigest, digest, fileRow,
  sourceIdentity, inputIdentity, derivationIdentity, STYLE_PATHS, COMPANION, PIPELINE, O1, O2 }
