const { testTempRoot } = require('../helpers/project-temp.cjs')
const { test, before: beforeAll, after: afterAll } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const materials = require('../../licenses/license-materials.cjs')
const root = path.resolve(__dirname, '../../../..')
const FROZEN_SOURCE = "// Complete original bytes accompany the candidate. A file inventory is not a\n// license grant, final linker map or permission to redistribute the application.\nconst fs = require('node:fs')\nconst path = require('node:path')\nconst crypto = require('node:crypto')\nconst STATUS = 'INVENTORY_NOT_DISTRIBUTION_CLEARANCE'\nconst hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex')\nconst samePath = value => process.platform === 'win32' ? value.toLowerCase() : value\nconst MAX_TEXT = 1024 * 1024\nconst MAX_TOTAL = 32 * 1024 * 1024\nconst MAX_PACKAGES = 768\nconst CAVEATS = [\n  'The selected Windows Cargo normal/build dependency graph is not a final linker map.',\n  'Root and exact-version supplemental originals do not certify every vendored/generated notice.',\n  'The application distribution license remains a rights-holder decision.',\n  'SPDX OR/AND expressions are preserved; no alternative is selected by this tool.',\n]\n\nfunction plain(file, missing = false) {\n  file = path.resolve(file)\n  let current = path.parse(file).root\n  for (const part of file.slice(current.length).split(path.sep).filter(Boolean)) {\n    current = path.join(current, part)\n    let stat\n    try { stat = fs.lstatSync(current) } catch (error) {\n      if (missing && error.code === 'ENOENT') return\n      throw error\n    }\n    if (stat.isSymbolicLink() || samePath(fs.realpathSync(current)) !== samePath(current)) {\n      throw new Error(`Linked license material path: ${current}`)\n    }\n  }\n}\nfunction bytes(file, limit = MAX_TEXT) {\n  plain(file)\n  const stat = fs.lstatSync(file)\n  if (!stat.isFile() || !stat.size || stat.size > limit) throw new Error(`Required bounded nonempty license input: ${file}`)\n  const value = fs.readFileSync(file)\n  if (value.length !== stat.size) throw new Error(`License input changed: ${file}`)\n  return value\n}\nfunction safeName(name) {\n  return typeof name === 'string' && name.length > 0 && name.length <= 240 && /^[A-Za-z0-9._/-]+$/.test(name)\n    && !path.isAbsolute(name) && name.split('/').every(part => part && part !== '.' && part !== '..')\n}\nfunction record(name, value) { return { path: name, size: value.length, sha256: hash(value) } }\nfunction checked(value, row) {\n  if (!row || value.length !== row.size || hash(value) !== row.sha256) throw new Error(`License material size/hash mismatch: ${row?.path}`)\n}\nfunction packageIdentity(pkg, ecosystem) {\n  if (!pkg || !['cargo', 'npm'].includes(ecosystem) || typeof pkg.name !== 'string' || !pkg.name || pkg.name.length > 240\n      || typeof pkg.version !== 'string' || !pkg.version || pkg.version.length > 100\n      || pkg.license !== null && typeof pkg.license !== 'string' || !Array.isArray(pkg.licenseFiles)\n      || pkg.licenseFiles.length > 64) throw new Error('Invalid license package identity')\n  return { ecosystem, name: pkg.name, version: pkg.version, license: pkg.license,\n    source: pkg.source || null, features: pkg.features || [], licenseFiles: [] }\n}\nfunction collect(packages, ecosystem, contents) {\n  if (!Array.isArray(packages) || packages.length > MAX_PACKAGES) throw new Error('Invalid bounded license package inventory')\n  const seen = new Set()\n  return packages.map(pkg => {\n    const result = packageIdentity(pkg, ecosystem)\n    const key = `${result.name}\\0${result.version}`\n    if (seen.has(key)) throw new Error(`Duplicate license package: ${result.name}@${result.version}`)\n    seen.add(key)\n    const manifest = pkg.manifest || path.join(pkg.directory, 'package.json')\n    result.manifestSha256 = hash(bytes(manifest))\n    for (const file of pkg.licenseFiles) {\n      const value = bytes(file.path)\n      checked(value, { ...file, size: file.bytes })\n      const name = `texts/${hash(value)}.txt`\n      contents.set(name, value)\n      result.licenseFiles.push({ path: name, size: value.length, sha256: hash(value),\n        originalName: path.basename(file.path), ...(file.source ? { source: file.source } : {}),\n        ...(file.sourceRevision ? { sourceRevision: file.sourceRevision } : {}),\n        ...(file.packageRevision ? { packageRevision: file.packageRevision } : {}),\n        ...(file.installedPath ? { installedPath: file.installedPath, installedSha256: file.installedSha256 } : {}),\n        ...(file.provenance ? { provenance: file.provenance } : {}) })\n    }\n    return result\n  })\n}\nfunction missing(packages) {\n  return packages.filter(pkg => !pkg.license || !pkg.licenseFiles.length).map(pkg => ({\n    ecosystem: pkg.ecosystem, name: pkg.name, version: pkg.version,\n    reason: !pkg.license ? 'no license expression declared' : 'no complete original license/notice found',\n  }))\n}\nfunction list(directory, prefix = '', found = []) {\n  if (prefix.split('/').length > 8 || found.length > 4096) throw new Error('License material inventory limit')\n  plain(path.join(directory, prefix))\n  for (const entry of fs.readdirSync(path.join(directory, prefix), { withFileTypes: true })) {\n    const name = prefix ? `${prefix}/${entry.name}` : entry.name\n    if (!safeName(name) || entry.isSymbolicLink()) throw new Error(`Invalid license material path: ${name}`)\n    if (entry.isDirectory()) list(directory, name, found)\n    else if (entry.isFile()) found.push(name)\n    else throw new Error(`Invalid license material type: ${name}`)\n  }\n  return found.sort()\n}\nfunction schema(inventory, kind, runtimeBytes, buildId) {\n  if (inventory?.schemaVersion !== 1 || inventory.status !== STATUS || inventory.licensesComplete !== false\n      || inventory.kind !== kind || !Array.isArray(inventory.packages) || !inventory.packages.length || inventory.packages.length > MAX_PACKAGES\n      || !Array.isArray(inventory.files) || inventory.files.length > 4096 || !Array.isArray(inventory.missing)) {\n    throw new Error('Invalid license inventory certification/schema')\n  }\n  if (inventory.runtimeSha256 !== hash(runtimeBytes)) throw new Error('License material runtime identity mismatch')\n  if (kind === 'distribution' && inventory.buildId !== buildId) throw new Error('License material build generation mismatch')\n}\nfunction load(directory, runtimeBytes, kind, buildId, pending = false) {\n  directory = path.resolve(directory)\n  const inventoryBytes = bytes(path.join(directory, 'inventory.json'), 2 * MAX_TEXT)\n  const inventory = JSON.parse(inventoryBytes.toString('utf8'))\n  schema(inventory, kind, runtimeBytes, buildId)\n  const result = new Map([['inventory.json', inventoryBytes]])\n  const names = new Set(['inventory.json', 'incomplete.txt'])\n  let total = 0\n  for (const row of inventory.files) {\n    if (!safeName(row.path) || names.has(row.path.toLowerCase()) || !Number.isSafeInteger(row.size) || row.size <= 0\n        || row.size > MAX_TEXT || !/^[a-f0-9]{64}$/.test(row.sha256)) throw new Error('Invalid license material file entry')\n    names.add(row.path.toLowerCase())\n    const value = bytes(path.join(directory, row.path))\n    checked(value, row)\n    total += value.length\n    if (total > MAX_TOTAL) throw new Error('License material snapshot exceeds 32 MiB')\n    result.set(row.path, value)\n  }\n  if (JSON.stringify(list(directory)) !== JSON.stringify([...result.keys(), ...(pending ? ['INCOMPLETE.txt'] : [])].sort())) {\n    throw new Error('License material file set mismatch')\n  }\n  const packages = new Set()\n  for (const pkg of inventory.packages) {\n    packageIdentity(pkg, pkg.ecosystem)\n    const key = `${pkg.ecosystem}\\0${pkg.name}\\0${pkg.version}`\n    if (packages.has(key) || !/^[a-f0-9]{64}$/.test(pkg.manifestSha256)\n        || kind === 'cargo' && pkg.ecosystem !== 'cargo') throw new Error('Invalid/duplicate license package identity')\n    packages.add(key)\n    for (const file of pkg.licenseFiles) {\n      if (!result.has(file.path)) throw new Error(`Missing license material: ${file.path}`)\n      checked(result.get(file.path), file)\n    }\n  }\n  if (JSON.stringify(missing(inventory.packages)) !== JSON.stringify(inventory.missing)) throw new Error('License unresolved inventory mismatch')\n  if (kind === 'distribution' && !result.has('NOTICES.md')) throw new Error('Missing license distribution notices')\n  return { inventory, contents: result }\n}\nfunction write(directory, inventory, contents, runtimeBytes) {\n  directory = path.resolve(directory)\n  plain(directory, true)\n  if (fs.existsSync(directory)) throw new Error(`License output already exists; refusing overwrite: ${directory}`)\n  const files = [...contents].map(([name, value]) => record(name, value)).sort((a, b) => a.path.localeCompare(b.path))\n  if (files.reduce((sum, row) => sum + row.size, 0) > MAX_TOTAL) throw new Error('License material output exceeds 32 MiB')\n  inventory.files = files\n  fs.mkdirSync(path.dirname(directory), { recursive: true })\n  fs.mkdirSync(directory)\n  const marker = path.join(directory, 'INCOMPLETE.txt')\n  fs.writeFileSync(marker, 'INCOMPLETE license material snapshot\\n', { flag: 'wx' })\n  try {\n    for (const [name, value] of contents) {\n      if (!safeName(name)) throw new Error(`Invalid license output path: ${name}`)\n      const file = path.join(directory, name)\n      fs.mkdirSync(path.dirname(file), { recursive: true })\n      fs.writeFileSync(file, value, { flag: 'wx' })\n    }\n    fs.writeFileSync(path.join(directory, 'inventory.json'), JSON.stringify(inventory, null, 2) + '\\n', { flag: 'wx' })\n    load(directory, runtimeBytes, inventory.kind, inventory.buildId, true)\n    fs.unlinkSync(marker)\n    return inventory\n  } catch (error) {\n    try { fs.appendFileSync(marker, `FAILED: ${error.message}\\n`) } catch { /* keep the original marker */ }\n    throw error\n  }\n}\nfunction captureCargo({ packages, runtime, directory }) {\n  if (!Array.isArray(packages) || !packages.length) throw new Error('Missing nonempty Cargo license package inventory')\n  const runtimeBytes = bytes(runtime, 64 * MAX_TEXT)\n  const contents = new Map()\n  const inventoryPackages = collect(packages, 'cargo', contents)\n  return write(directory, { schemaVersion: 1, kind: 'cargo', status: STATUS, licensesComplete: false,\n    runtimeSha256: hash(runtimeBytes), packages: inventoryPackages, missing: missing(inventoryPackages), caveats: CAVEATS }, contents, runtimeBytes)\n}\nfunction writeDistribution({ source, buildId, runtime, cargoDirectory, javascript }) {\n  if (typeof buildId !== 'string' || !/^[a-zA-Z0-9][a-zA-Z0-9+._-]{0,199}$/.test(buildId)) throw new Error('Invalid license material build ID')\n  const runtimeBytes = bytes(runtime, 64 * MAX_TEXT)\n  const cargo = load(cargoDirectory, runtimeBytes, 'cargo')\n  const contents = new Map([...cargo.contents].filter(([name]) => name.startsWith('texts/')))\n  const packages = [...cargo.inventory.packages, ...collect(javascript, 'npm', contents)]\n  const unresolved = missing(packages)\n  const notices = [\n    '# Third-party original license materials', '', STATUS, '',\n    'This inventory does not grant a main-project license or certify redistribution. Missing inputs remain listed below.', '',\n    ...CAVEATS.map(value => `- ${value}`), '', '## Dependency declarations', '',\n    ...packages.map(pkg => `- ${pkg.ecosystem} ${pkg.name}@${pkg.version}: ${pkg.license || 'UNRESOLVED'}; original texts: ${pkg.licenseFiles.map(file => file.path).join(', ') || 'MISSING'}`),\n    '', '## Unresolved inputs', '', ...unresolved.map(pkg => `- ${pkg.ecosystem} ${pkg.name}@${pkg.version}: ${pkg.reason}`), '',\n  ].join('\\n')\n  contents.set('NOTICES.md', Buffer.from(notices))\n  return write(path.join(source, 'third-party'), { schemaVersion: 1, kind: 'distribution', status: STATUS, licensesComplete: false,\n    buildId, runtimeSha256: hash(runtimeBytes), packages, missing: unresolved, caveats: CAVEATS }, contents, runtimeBytes)\n}\nfunction readDistribution(source, runtimeBytes, buildId) {\n  const { contents } = load(path.join(source, 'third-party'), runtimeBytes, 'distribution', buildId)\n  return new Map([...contents].map(([name, value]) => [`third-party/${name}`, value]))\n}\n\nmodule.exports = { captureCargo, writeDistribution, readDistribution }\n"
const Module = require('node:module')
const reference = new Module(path.join(root, 'packages/crabpad-sdk/crabpad/lib/.frozen-license-materials.cjs'), module)
reference.filename = reference.id
reference.paths = Module._nodeModulePaths(path.dirname(reference.filename))
reference._compile(FROZEN_SOURCE, reference.filename)
const frozen = reference.exports
const hash = value => crypto.createHash('sha256').update(value).digest('hex')

function distributionFixture(t) {
  fs.mkdirSync(testTempRoot(root), { recursive: true })
  const directory = fs.mkdtempSync(path.join(testTempRoot(root), 'generated-distribution-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  const manifest = path.join(directory, 'Cargo.toml')
  fs.writeFileSync(manifest, '[package]\nname="fixture-root"\nversion="0.1.0"\n')
  const runtime = path.join(directory, 'runtime.exe')
  fs.writeFileSync(runtime, 'MZ TEST-ONLY non-executable distribution fixture')
  const cargoDirectory = path.join(directory, 'cargo')
  materials.captureCargo({ packages: [{ name: 'fixture-root', version: '0.1.0', license: null,
    manifest, licenseFiles: [] }], runtime, directory: cargoDirectory })
  const source = path.join(directory, 'target/build/fixture-generation')
  fs.mkdirSync(source, { recursive: true })
  const componentBytes = Buffer.from('#component-table-v1\nfixture unchanged header\n')
  fs.writeFileSync(path.join(source, 'components.tbl'), componentBytes)
  return { directory, source, runtime, cargoDirectory, javascript: [], buildId: 'fixture-generation', componentBytes }
}

function issue(code, subject, expected, actual) {
  return error => {
    const rows = error.issues || [error]
    assert.equal(error.code, code, 'failure must identify the generated subcriterion')
    assert.ok(rows.some(row => row.code === code && row.subject === subject
      && row.expected === expected && row.actual === actual),
    'failure must carry subject/expected/actual: ' + JSON.stringify(rows))
    return true
  }
}

test('distribution writer rejects missing generatedDirectory instead of silently ignoring it', t => {
  const f = distributionFixture(t)
  const generatedDirectory = path.join(f.directory, 'missing-generated')
  assert.throws(() => materials.writeDistribution({ ...f, generatedDirectory }),
    issue('GENERATED_PROVENANCE_MISSING', 'generated/components.v1.json', 'required supported companion', null),
    'old writer ignored generatedDirectory and finalized a provenance-free distribution')
  assert.equal(fs.existsSync(path.join(f.source, 'third-party')), false, 'missing provenance fails before publication')
})

test('new reader rejects a legacy distribution-v1 downgrade with explicit schema attribution', t => {
  const f = distributionFixture(t)
  const legacy = frozen.writeDistribution(f)
  assert.equal(legacy.schemaVersion, 1, 'the frozen writer is the original v1 behavior, not a synthesized inventory')
  assert.throws(() => materials.readDistribution(f.source, fs.readFileSync(f.runtime), f.buildId,
    { componentBytes: f.componentBytes }),
  issue('GENERATED_SCHEMA_UNSUPPORTED', 'distribution inventory schemaVersion', 2, 1),
  'old reader accepted a v1 distribution while ignoring the generated requirement')
})

test('frozen v1 material reader retains its exact reviewed source identity', () => {
  assert.equal(hash(Buffer.from(FROZEN_SOURCE)),
    '18c427b529bf2ae51c4666f3f33a5dabe70935a59fd35ae1a7dcf3b7350c53ac')
})

function tinyTool(t, name, files, overrides = {}, fixtureRoot) {
  const directory = fixtureRoot || fs.mkdtempSync(path.join(testTempRoot(root), 'generated-tool-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  for (const [file, value] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(path.join(directory, file)), { recursive: true })
    fs.writeFileSync(path.join(directory, file), value)
  }
  const script = path.join(root, name)
  const source = fs.readFileSync(script, 'utf8')
  const calls = []
  const fromScript = require('node:module').createRequire(script)
  const localRequire = value => {
    if (Object.hasOwn(overrides, value)) return overrides[value](directory, calls)
    if (path.isAbsolute(value) && overrides.fixtureRequire) {
      const fixture = overrides.fixtureRequire(directory, calls)(value)
      if (fixture !== null) return fixture
    }
    if (path.isAbsolute(value) && value.includes('node_modules')) {
      calls.push('compiler/bundler')
      const error = new Error('fixture reached compiler/bundler before generated preflight')
      error.code = 'ERR_FIXTURE_BUILD_BYPASS'
      throw error
    }
    return fromScript(value)
  }
  localRequire.resolve = value => path.resolve(directory, 'native/project', value)
  const mod = { exports: {} }
  require('node:vm').runInNewContext(source, { require: localRequire, module: mod, exports: mod.exports,
    __dirname: path.join(directory, path.dirname(name)),
    __filename: path.join(directory, name === 'packages/crabpad-sdk/export/create-scaffold.cjs' ? name : 'native/project/scaffold-project.cjs'),
    process: { env: { ...process.env, CARGO_TARGET_DIR: path.join(directory, 'target'), CRABPAD_NODE_MODULES: path.join(directory, 'node_modules') },
      platform: process.platform, argv: [], exitCode: 0 }, Buffer, console: { log() {}, error() {} } }, { filename: script })
  const api = mod.exports.NativeProject ? new mod.exports.NativeProject(directory, path.join(directory, 'node_modules')) : mod.exports
  return { directory, calls, api }
}

test('creator fixture fails missing fixed provenance before copies or Cargo capture without target fallback', t => {
  const names = ['packages/crabpad-sdk/templates/vue/package.json', 'packages/crabpad-sdk/export/framework-capabilities.json', 'packages/crabpad-sdk/export/css-capabilities.json',
    'packages/crabpad-sdk/testing/test-runner.cjs', 'packages/crabpad-sdk/testing/node-test-gate.cjs', 'packages/crabpad-sdk/testing/node-file-receipts.cjs',
    'packages/crabpad-sdk/project/scaffold-project.cjs', 'packages/crabpad-sdk/project/scaffold-package.cjs', 'packages/crabpad-sdk/project/scaffold-dev.cjs', 'packages/crabpad-sdk/project/scaffold-watch.cjs',
    'packages/crabpad-sdk/build/ui-build-plugins.cjs', 'packages/crabpad-sdk/licenses/license-supplement.cjs', 'packages/crabpad-sdk/licenses/license-materials.cjs',
    'packages/crabpad-sdk/licenses/audit-scaffold-licenses.cjs', 'assets/licenses/LICENSE', 'packages/crabpad-sdk/vue-native/runtime/starter-runtime.js',
    'packages/crabpad-sdk/vue-native/vue-native.js', 'packages/crabpad-sdk/vue-native/cssr-native.js',
    'ui/src/components/native/index.ts', 'target/release/crabpad-native.exe', 'target/release/crabpad-stylec.exe',
    'backend/crates/crabpad-runtime/src/vline/native-naive.tbl', 'assets/fonts/OFL.txt']
  const files = Object.fromEntries(names.map(name => [name, name.endsWith('.json') ? '{}' : 'TEST-ONLY tiny fixture\n']))
  const f = tinyTool(t, 'packages/crabpad-sdk/export/create-scaffold.cjs', files, {
    './framework-capabilities.cjs': directory => ({ FRAMEWORK_CAPABILITIES_PATH: path.join(directory, 'packages/crabpad-sdk/export/framework-capabilities.json'), validateFrameworkCapabilities() {} }),
    './css-capabilities.cjs': directory => ({ CSS_CAPABILITIES_PATH: path.join(directory, 'packages/crabpad-sdk/export/css-capabilities.json'), validateCssCapabilities() {} }),
    './cargo-licenses.cjs': (directory, calls) => ({ cargoPackages() { calls.push('Cargo capture'); return [] } }),
    '../licenses/license-materials.cjs': () => ({ captureCargo() {} }),
  })
  fs.mkdirSync(path.join(f.directory, 'target/previous-generated/generated'), { recursive: true })
  fs.writeFileSync(path.join(f.directory, 'target/previous-generated/generated/components.v1.json'), '{}')
  const output = path.join(f.directory, 'new-starter')
  assert.throws(() => f.api.createScaffold(output),
    issue('GENERATED_PROVENANCE_MISSING', 'generated/components.v1.json', 'required supported companion', null),
    'old creator ignored missing canonical provenance and finalized the tiny starter')
  assert.equal(fs.existsSync(output), false)
  assert.deepEqual(f.calls, [], 'preflight must not reach any Cargo job')
})

test('author build fixture fails missing inherited provenance before bundler work or pointer publication', async t => {
  const f = tinyTool(t, 'packages/crabpad-sdk/project/scaffold-project.cjs', {
    'native.config.json': '{"entry":"App.vue"}', 'App.vue': '<template><div /></template>',
    'native/components.tbl': '#fixture table\n', 'target/current.txt': 'previous-generation\n',
  }, { './scaffold-dev.cjs': () => require('../../project/scaffold-dev.cjs') })
  await assert.rejects(f.api.build(), issue('GENERATED_PROVENANCE_MISSING', 'generated/components.v1.json', 'required supported companion', null))
  assert.deepEqual(f.calls, [], 'missing provenance must fail before requiring any bundler/compiler')
  assert.equal(fs.readFileSync(path.join(f.directory, 'target/current.txt'), 'utf8'), 'previous-generation\n')
  assert.equal(fs.existsSync(path.join(f.directory, 'target/build')), false)
})

// Wiring-only probes stop at the reader boundary. They are not distribution or
// generated provenance fixtures and never pretend that synthetic tables are real.
function packageContextFixture(t) {
  const projectRoot = fs.mkdtempSync(path.join(testTempRoot(root), 'generated-package-context-'))
  t.after(() => fs.rmSync(projectRoot, { recursive: true, force: true }))
  const buildId = 'context-fixture'
  const source = path.join(projectRoot, 'target/build', buildId)
  const runtime = path.join(projectRoot, 'native/crabpad-native.exe')
  const componentBytes = Buffer.from([0, 255, 128, 254, 10])
  const assets = new Map([
    ['app.cjs', Buffer.from('/*! crabpad-build-id: ' + buildId + ' */\nfixture')], ['author.tbl', Buffer.alloc(0)],
    ['components.tbl', componentBytes], ['build-id.txt', Buffer.from(buildId + '\n')], ['native.config.json', Buffer.from('{}')],
    ['fonts/NotoSansSC-Regular.ttf', Buffer.from('test font')], ['fonts/NotoSansSC-Bold.ttf', Buffer.from('test font')],
    ['fonts/OFL.txt', Buffer.from('test font license')],
  ])
  const row = (name, value) => ({ path: name, size: value.length, sha256: hash(value) })
  const put = (base, name, value) => {
    fs.mkdirSync(path.dirname(path.join(base, name)), { recursive: true })
    fs.writeFileSync(path.join(base, name), value)
  }
  for (const [name, value] of assets) put(source, name, value)
  const manifest = Buffer.from(JSON.stringify({ buildId, runtimeAbi: 1, styleAbi: 2, assets: [...assets].map(([name, value]) => row(name, value)) }))
  put(source, 'assets.manifest.json', manifest)
  put(projectRoot, 'native/crabpad-native.exe', Buffer.from('MZ test-only runtime'))
  const candidate = path.join(projectRoot, 'target/package', buildId)
  const payload = new Map([...assets, ['assets.manifest.json', manifest], ['crabpad-native.exe', fs.readFileSync(runtime)]])
  for (const [name, value] of payload) put(candidate, name, value)
  put(candidate, 'distribution.manifest.json', JSON.stringify({ schemaVersion: 1, buildId, runtimeAbi: 1, styleAbi: 2,
    status: 'CANDIDATE_ONLY', runtimeVerified: false, licensesComplete: false, files: [...payload].map(([name, value]) => row(name, value)) }))
  const script = path.join(root, 'packages/crabpad-sdk/project/scaffold-package.cjs')
  const code = fs.readFileSync(script, 'utf8')
  assert.equal(code.split("const { readDistribution } = require('../licenses/license-materials.cjs')").length, 2, 'only the existing reader boundary is intercepted')
  assert.equal(code.split('readDistribution(').length, 3, 'the two existing reader integration calls stay independently covered')
  const mod = { exports: {} }
  const localRequire = value => value === '../licenses/license-materials.cjs' ? { readDistribution(directory, runtimeBytes, actualBuildId, context) {
    assert.ok(context && Buffer.isBuffer(context.componentBytes), 'old package reader omitted the actual captured components Buffer')
    assert.ok(context.componentBytes.equals(componentBytes), 'reader context must preserve actual binary component bytes, not a manifest hash or UTF8 conversion')
    assert.equal(actualBuildId, buildId)
    const error = new Error('wiring fixture stopped after capturing the actual component bytes')
    error.code = 'ERR_FIXTURE_CONTEXT_CAPTURED'
    throw error
  } } : require(value)
  require('node:vm').runInNewContext(code, { require: localRequire, module: mod, exports: mod.exports, Buffer,
    __dirname: path.dirname(script), __filename: script, process, console }, { filename: script })
  return { api: mod.exports, projectRoot, source, runtime, candidate }
}
for (const mode of ['source preflight', 'candidate verifier']) test('package ' + mode + ' supplies actual captured component bytes to material reader', t => {
  const f = packageContextFixture(t)
  assert.throws(() => mode === 'source preflight'
    ? f.api.packageStandalone({ projectRoot: f.projectRoot, source: f.source, runtime: f.runtime, outDir: path.join(f.projectRoot, 'target/package/source-preflight-context') })
    : f.api.verifyStandaloneCandidate(f.candidate), error => { assert.equal(error.code, 'ERR_FIXTURE_CONTEXT_CAPTURED', error.message); return true },
  'both existing package readers must supply actual component Buffer context before continuing')
})

test('Cargo v1 capture remains byte-identical to the frozen reader contract', t => {
  const f = distributionFixture(t)
  const directory = path.join(f.directory, 'frozen-cargo')
  const pkg = { name: 'fixture-root', version: '0.1.0', license: null, manifest: path.join(f.directory, 'Cargo.toml'), licenseFiles: [] }
  const expected = frozen.captureCargo({ packages: [pkg], runtime: f.runtime, directory })
  const actual = JSON.parse(fs.readFileSync(path.join(f.cargoDirectory, 'inventory.json'), 'utf8'))
  assert.equal(actual.kind, 'cargo')
  assert.equal(actual.schemaVersion, 1)
  assert.equal(Object.hasOwn(actual, 'generatedComponents'), false)
  assert.deepEqual(actual, expected)
  assert.ok(fs.readFileSync(path.join(f.cargoDirectory, 'inventory.json')).equals(fs.readFileSync(path.join(directory, 'inventory.json'))))
  assert.equal(frozen.writeDistribution({ ...f, source: path.join(f.directory, 'frozen-compatible-distribution') }).schemaVersion, 1,
    'the exact old reader must still accept the unchanged Cargo v1 snapshot')
})

const generatedFixture = require('./helpers/generated-material-fixture.cjs')
const { writeInputs } = require('./helpers/generated-material-inputs.cjs')
// One captured generated-material fixture per file (create + capture ≈ 3.3 s, almost all of it
// per-segment path validation). Tests share its snapshot read-only; `f.snapshot` always points at
// that shared capture. A test that has to write into the fixture's repo inputs (authorInputs,
// the tiny creator/build tools rooted in the repo) asks for `{ repo: true }` and receives a
// private root holding every declared input byte (writeInputs), so appended bytes, replaced
// lock/manifest files and conflict mutations never reach the shared fixture. The one test whose
// subject is deleting the fixture root asks for `{ owned: true }` and captures its own.
let G, Gbase
beforeAll(() => {
  fs.mkdirSync(testTempRoot(root), { recursive: true })
  Gbase = fs.mkdtempSync(path.join(testTempRoot(root), 'generated-distribution-shared-'))
  G = generatedFixture.createGeneratedMaterialFixture(path.join(Gbase, 'fixture'))
  G.snapshot = G.capture()
})
afterAll(() => { if (Gbase) fs.rmSync(Gbase, { recursive: true, force: true }) })
function withGenerated(t, { repo = false, owned = false } = {}) {
  const f = distributionFixture(t)
  if (owned) {
    f.generated = generatedFixture.createGeneratedMaterialFixture(path.join(f.directory, 'owned-fixture'))
    f.generated.snapshot = f.generated.capture()
  } else if (repo) {
    const { root, roots } = writeInputs(G, fs.mkdtempSync(path.join(f.directory, 'repo-inputs-')))
    f.generated = { ...G, root, args: { ...G.args, roots } }
  } else f.generated = G
  f.snapshot = f.generated.snapshot
  f.generatedDirectory = f.generated.directory
  f.componentBytes = f.generated.args.componentBytes
  fs.writeFileSync(path.join(f.source, 'components.tbl'), f.componentBytes)
  return f
}
function generatedFailure(code, subject) {
  return error => {
    assert.equal(error.code, code, error.message)
    const rows = error.issues || [error]
    assert.ok(rows.some(row => row.kind === 'generated' && row.componentPath === 'components.tbl' && row.code === code
      && (!subject || row.subject.includes(subject)) && Object.hasOwn(row, 'expected') && Object.hasOwn(row, 'actual')),
    'generated failure must retain criterion, subject, expected and sampled actual truth')
    return true
  }
}
function authorInputs(f, extra = false) {
  const record = f.generated.args.runEvidence
  const ui = path.join(f.generated.args.roots.repo, 'ui')
  const put = (file, value) => {
    fs.mkdirSync(path.dirname(file), { recursive: true })
    fs.writeFileSync(file, value)
  }
  for (const pkg of record.packages) {
    const association = record.associations.find(row => row.packageId === pkg.id)
    put(path.join(ui, 'node_modules', pkg.name, 'LICENSE'), f.generated.files.get(association.originals[0].path))
  }
  const names = ['node_modules/naive-ui/es/button/src/styles/index.cssr.mjs', 'node_modules/vueuc/es/binder/src/Follower.js']
  const lockfile = path.join(ui, 'package-lock.json')
  const lock = JSON.parse(fs.readFileSync(lockfile, 'utf8'))
  lock.packages['node_modules/unconsumed-fixture'] = { version: '99.0.0', license: 'MIT',
    resolved: 'https://example.invalid/unconsumed-99.tgz', integrity: 'sha512-' + Buffer.alloc(64, 13).toString('base64') }
  if (extra) {
    const installed = path.join(ui, 'node_modules/fixture-consumed')
    put(path.join(installed, 'package.json'), JSON.stringify({ name: 'fixture-consumed', version: '1.2.3',
      license: '(MIT OR Apache-2.0) AND BSD-3-Clause', dependencies: { 'unconsumed-fixture': '99.0.0', lodash: '^4.17.21' } }))
    put(path.join(installed, 'index.js'), 'TEST-ONLY actual consumed input')
    put(path.join(installed, 'LICENSE'), 'TEST-ONLY complete original, no real package grant.\n')
    lock.packages['node_modules/fixture-consumed'] = { version: '1.2.3', license: '(MIT OR Apache-2.0) AND BSD-3-Clause',
      resolved: 'https://example.invalid/consumed-1.2.3.tgz', integrity: 'sha512-' + Buffer.alloc(64, 15).toString('base64') }
    names.push('node_modules/fixture-consumed/index.js')
  }
  put(lockfile, JSON.stringify(lock))
  const metafile = path.join(f.directory, 'actual-metafile.json')
  put(metafile, JSON.stringify({ absWorkingDir: ui, inputs: Object.fromEntries(names.map(name => [name, { bytes: fs.readFileSync(path.join(ui, name)).length }])) }))
  return { ui, lockfile, metafile, javascript: require('../../licenses/audit-scaffold-licenses.cjs').jsPackages(metafile, { lockfile }) }
}
function runtimeResources(f) {
  const values = new Map([
    ['app.cjs', Buffer.from('/*! crabpad-build-id: ' + f.buildId + ' */\nvoid 0')], ['author.tbl', Buffer.alloc(0)],
    ['components.tbl', f.componentBytes], ['build-id.txt', Buffer.from(f.buildId + '\n')], ['native.config.json', Buffer.from('{}')],
    ['fonts/NotoSansSC-Regular.ttf', Buffer.from('TEST-ONLY font regular')], ['fonts/NotoSansSC-Bold.ttf', Buffer.from('TEST-ONLY font bold')],
    ['fonts/OFL.txt', Buffer.from('TEST-ONLY font notice')],
  ])
  for (const [name, value] of values) {
    fs.mkdirSync(path.dirname(path.join(f.source, name)), { recursive: true })
    fs.writeFileSync(path.join(f.source, name), value)
  }
  const assets = [...values].map(([name, value]) => ({ path: name, size: value.length, sha256: hash(value) }))
  fs.writeFileSync(path.join(f.source, 'assets.manifest.json'), JSON.stringify({ buildId: f.buildId, runtimeAbi: 1, styleAbi: 2, assets }))
  return assets
}

test('generated-only distribution v2 binds all four contributors and two complete original streams without clearance', t => {
  const f = withGenerated(t)
  const inventory = materials.writeDistribution(f)
  assert.equal(inventory.schemaVersion, 2)
  assert.equal(inventory.kind, 'distribution')
  assert.equal(inventory.status, 'INVENTORY_NOT_DISTRIBUTION_CLEARANCE')
  assert.equal(inventory.licensesComplete, false)
  assert.equal(inventory.generatedComponents.componentPath, 'components.tbl')
  assert.equal(inventory.generatedComponents.companion.path, 'generated/components.v1.json')
  assert.equal(inventory.generatedComponents.derivationSha256, f.snapshot.companion.derivationSha256)
  const npm = inventory.packages.filter(pkg => pkg.ecosystem === 'npm')
  assert.deepEqual(npm.map(pkg => pkg.name).sort(), ['@css-render/plugin-bem', 'css-render', 'naive-ui', 'vueuc'])
  assert.deepEqual(npm.flatMap(pkg => pkg.associations).map(row => row.role).sort(), ['adapted-glue', 'direct-style-data', 'transform', 'transform'])
  const originals = new Set(npm.flatMap(pkg => pkg.licenseFiles).map(row => row.sha256))
  assert.deepEqual([...originals].sort(), [generatedFixture.O1, generatedFixture.O2].sort())
  for (const pkg of npm) for (const row of pkg.licenseFiles) {
    assert.equal(row.size, 1065)
    assert.equal(hash(fs.readFileSync(path.join(f.source, 'third-party', row.path))), row.sha256)
  }
  assert.deepEqual(inventory.missing.map(pkg => pkg.name), ['fixture-root'])
  assert.throws(() => frozen.readDistribution(f.source, fs.readFileSync(f.runtime), f.buildId), /schema/i,
    'the exact 18c reader cannot accept v2 by ignoring generated fields')
  const read = materials.readDistribution(f.source, fs.readFileSync(f.runtime), f.buildId, { componentBytes: fs.readFileSync(path.join(f.source, 'components.tbl')) })
  for (const name of f.snapshot.contents.keys()) assert.ok(read.has('third-party/' + name))
  assert.match(read.get('third-party/NOTICES.md').toString('utf8'), /DECLARED_COMPONENT_PIPELINE/)
})

test('actual npm inputs merge with four generated identities independent of unrelated lock content and manifest dependencies', t => {
  const f = withGenerated(t, { repo: true }), actual = authorInputs(f, true)
  const inventory = materials.writeDistribution({ ...f, javascript: actual.javascript })
  const npm = inventory.packages.filter(pkg => pkg.ecosystem === 'npm')
  assert.equal(npm.length, 5)
  assert.equal(npm.some(pkg => pkg.name === 'unconsumed-fixture' || pkg.name === 'lodash'), false,
    'unconsumed manifest/lock dependencies do not become owners')
  for (const name of ['naive-ui', 'vueuc', 'css-render', '@css-render/plugin-bem']) assert.equal(npm.filter(pkg => pkg.name === name).length, 1)
  assert.equal(npm.find(pkg => pkg.name === 'fixture-consumed').license, '(MIT OR Apache-2.0) AND BSD-3-Clause')
  assert.deepEqual(inventory.missing.map(pkg => pkg.name), ['fixture-root'])
  assert.equal(JSON.stringify(inventory).includes(f.generated.args.roots.repo), false)
  materials.readDistribution(f.source, fs.readFileSync(f.runtime), f.buildId, { componentBytes: fs.readFileSync(path.join(f.source, 'components.tbl')) })
})

for (const kind of ['archive identity', 'manifest identity', 'consumed input', 'complete original']) test('same generated npm package rejects conflicting ' + kind, t => {
  const f = withGenerated(t, { repo: true }), actual = authorInputs(f)
  if (kind === 'archive identity') {
    const lock = JSON.parse(fs.readFileSync(actual.lockfile, 'utf8'))
    lock.packages['node_modules/naive-ui'].resolved = 'https://example.invalid/replaced-same-version.tgz'
    fs.writeFileSync(actual.lockfile, JSON.stringify(lock))
    actual.javascript = require('../../licenses/audit-scaffold-licenses.cjs').jsPackages(actual.metafile, { lockfile: actual.lockfile })
  } else if (kind === 'manifest identity') {
    const file = path.join(actual.ui, 'node_modules/naive-ui/package.json')
    const manifest = JSON.parse(fs.readFileSync(file, 'utf8'))
    manifest.description = 'changed same-version source manifest'
    fs.writeFileSync(file, JSON.stringify(manifest))
    actual.javascript = require('../../licenses/audit-scaffold-licenses.cjs').jsPackages(actual.metafile, { lockfile: actual.lockfile })
  } else if (kind === 'consumed input') fs.appendFileSync(path.join(actual.ui, 'node_modules/naive-ui/es/button/src/styles/index.cssr.mjs'), 'changed')
  else {
    fs.appendFileSync(path.join(actual.ui, 'node_modules/naive-ui/LICENSE'), 'wrong original stream')
    actual.javascript = require('../../licenses/audit-scaffold-licenses.cjs').jsPackages(actual.metafile, { lockfile: actual.lockfile })
  }
  assert.throws(() => materials.writeDistribution({ ...f, javascript: actual.javascript }), generatedFailure('GENERATED_MATERIAL_CONFLICT', 'naive-ui@2.45.3'))
  assert.equal(fs.existsSync(path.join(f.source, 'third-party')), false, 'conflict must precede output claim')
})

test('new reader requires actual component Buffer context instead of a trusted manifest digest', t => {
  const f = withGenerated(t)
  materials.writeDistribution(f)
  assert.throws(() => materials.readDistribution(f.source, fs.readFileSync(f.runtime), f.buildId, { componentBytes: { sha256: hash(f.componentBytes) } }),
    generatedFailure('GENERATED_PROVENANCE_MISSING', 'actual components.tbl Buffer'))
})

test('changed component body with unchanged header and refreshed resource manifest cannot downgrade the generated binding', t => {
  const f = withGenerated(t)
  runtimeResources(f)
  materials.writeDistribution(f)
  const file = path.join(f.source, 'components.tbl')
  const changed = Buffer.concat([f.componentBytes, Buffer.from('changed body only')])
  fs.writeFileSync(file, changed)
  const manifestFile = path.join(f.source, 'assets.manifest.json')
  const manifest = JSON.parse(fs.readFileSync(manifestFile, 'utf8'))
  Object.assign(manifest.assets.find(row => row.path === 'components.tbl'), { size: changed.length, sha256: hash(changed) })
  fs.writeFileSync(manifestFile, JSON.stringify(manifest))
  assert.throws(() => materials.readDistribution(f.source, fs.readFileSync(f.runtime), f.buildId, { componentBytes: fs.readFileSync(file) }),
    generatedFailure('GENERATED_ASSET_HASH_MISMATCH', 'components.tbl'))
})

test('portable v2 candidate carries exact auxiliary closure and verifies without source development directories', t => {
  const f = withGenerated(t, { owned: true }), actual = authorInputs(f, true)
  const originalAssets = runtimeResources(f)
  materials.writeDistribution({ ...f, javascript: actual.javascript })
  const { packageStandalone, verifyStandaloneCandidate } = require('../../project/scaffold-package.cjs')
  const result = packageStandalone({ projectRoot: f.directory, source: f.source, runtime: f.runtime })
  const manifest = JSON.parse(fs.readFileSync(path.join(result.directory, 'distribution.manifest.json'), 'utf8'))
  assert.equal(manifest.schemaVersion, 1)
  assert.equal(result.status, 'CANDIDATE_ONLY')
  assert.equal(result.runtimeVerified, false)
  assert.equal(result.licensesComplete, false)
  const resource = JSON.parse(fs.readFileSync(path.join(result.directory, 'assets.manifest.json'), 'utf8'))
  assert.equal(resource.runtimeAbi, 1)
  assert.equal(resource.styleAbi, 2)
  assert.deepEqual(resource.assets, originalAssets)
  assert.equal(resource.assets.length, 8)
  assert.equal(resource.assets.some(row => row.path.startsWith('third-party/') || row.path.startsWith('generated-components/')), false)
  for (const name of f.snapshot.contents.keys()) assert.ok(manifest.files.some(row => row.path === 'third-party/' + name))
  const relocated = path.join(f.directory, 'relocated candidate')
  fs.renameSync(result.directory, relocated)
  fs.rmSync(f.generated.root, { recursive: true, force: true })
  fs.rmSync(f.source, { recursive: true, force: true })
  assert.equal(verifyStandaloneCandidate(relocated, f.buildId).status, 'CANDIDATE_ONLY')
})

test('distribution writer cannot finalize using stale supplied component bytes after its source table changed', t => {
  const f = withGenerated(t)
  fs.appendFileSync(path.join(f.source, 'components.tbl'), 'source changed after Buffer capture')
  assert.throws(() => materials.writeDistribution(f), generatedFailure('GENERATED_ASSET_HASH_MISMATCH', 'components.tbl'))
  assert.equal(fs.existsSync(path.join(f.source, 'third-party')), false)
})

function creatorDataFixture(t) {
  const f = withGenerated(t, { repo: true }), repo = f.generated.args.roots.repo
  const names = ['packages/crabpad-sdk/templates/vue/package.json', 'packages/crabpad-sdk/export/framework-capabilities.json', 'packages/crabpad-sdk/export/css-capabilities.json',
    'packages/crabpad-sdk/testing/test-runner.cjs', 'packages/crabpad-sdk/testing/node-test-gate.cjs', 'packages/crabpad-sdk/testing/node-file-receipts.cjs',
    'packages/crabpad-sdk/project/scaffold-project.cjs', 'packages/crabpad-sdk/project/scaffold-package.cjs', 'packages/crabpad-sdk/project/scaffold-dev.cjs', 'packages/crabpad-sdk/project/scaffold-watch.cjs',
    'packages/crabpad-sdk/build/ui-build-plugins.cjs', 'packages/crabpad-sdk/licenses/license-supplement.cjs', 'packages/crabpad-sdk/licenses/license-materials.cjs', 'packages/crabpad-sdk/licenses/generated-materials.cjs',
    'packages/crabpad-sdk/licenses/audit-scaffold-licenses.cjs', 'packages/crabpad-sdk/vue-native/runtime/starter-runtime.js',
    'packages/crabpad-sdk/vue-native/vue-native.js', 'packages/crabpad-sdk/vue-native/cssr-native.js',
    'ui/src/components/native/index.ts', 'target/release/crabpad-native.exe', 'target/release/crabpad-stylec.exe',
    'assets/fonts/OFL.txt', 'assets/fonts/NotoSansSC-Regular.ttf', 'assets/fonts/NotoSansSC-Bold.ttf']
  const files = Object.fromEntries(names.filter(name => !fs.existsSync(path.join(repo, name)))
    .map(name => [name, name.endsWith('.json') ? '{}' : 'TEST-ONLY tiny non-executable fixture\n']))
  files['backend/crates/crabpad-runtime/src/vline/native-naive.tbl'] = f.componentBytes
  for (const [name, value] of f.snapshot.contents) files['assets/licenses/generated-components/' + name] = value
  const loaded = tinyTool(t, 'packages/crabpad-sdk/export/create-scaffold.cjs', files, {
    './framework-capabilities.cjs': directory => ({ FRAMEWORK_CAPABILITIES_PATH: path.join(directory, 'packages/crabpad-sdk/export/framework-capabilities.json'), validateFrameworkCapabilities() {} }),
    './css-capabilities.cjs': directory => ({ CSS_CAPABILITIES_PATH: path.join(directory, 'packages/crabpad-sdk/export/css-capabilities.json'), validateCssCapabilities() {} }),
    './cargo-licenses.cjs': (directory, calls) => ({ cargoPackages() { calls.push('FIXTURE_ONLY no Cargo process'); return [] } }),
    '../licenses/license-materials.cjs': () => ({ captureCargo() {} }),
  }, repo)
  return { ...f, ...loaded, componentSource: path.join(repo, 'backend/crates/crabpad-runtime/src/vline/native-naive.tbl'),
    output: path.join(f.directory, 'tiny starter') }
}
function buildDataFixture(t) {
  const f = withGenerated(t, { repo: true }), repo = f.generated.args.roots.repo
  const config = { entry: 'src/components/crabpad.js', title: 'Fixture App', width: 720, height: 480,
    colorScheme: 'dark', reducedMotion: 'reduce' }
  const files = { 'crabpad.config.cjs': `module.exports = ${JSON.stringify(config)}\n`,
    'src/components/crabpad.js': 'export default { render() {} }\n',
    'package.json': '{"name":"TEST-ONLY-starter"}', 'target/current.txt': 'previous-generation\n',
    'native/components.tbl': f.componentBytes, 'native/fonts/OFL.txt': 'fixture OFL',
    'native/fonts/NotoSansSC-Regular.ttf': 'fixture regular', 'native/fonts/NotoSansSC-Bold.ttf': 'fixture bold' }
  for (const [name, value] of f.snapshot.contents) files['native/generated-components/' + name] = value
  for (const name of ['generated-materials.cjs', 'license-materials.cjs', 'scaffold-dev.cjs']) {
    const folder = name.startsWith('scaffold-') ? 'project' : 'licenses'
    files[`native/${folder}/${name}`] = fs.readFileSync(path.join(root, 'packages/crabpad-sdk', folder, name))
  }
  for (const input of f.snapshot.companion.inputs.filter(row => row.root === 'repo' && row.role === 'native-glue')) {
    files['native/' + input.path] = fs.readFileSync(path.join(repo, input.path))
  }
  let selectedEntrySource = ''
  const loaded = tinyTool(t, 'packages/crabpad-sdk/project/scaffold-project.cjs', files, {
    './scaffold-dev.cjs': () => require('../../project/scaffold-dev.cjs'),
    'node:child_process': (directory, calls) => ({ spawnSync(file, args) {
      calls.push('FIXTURE_ONLY no native process: ' + path.basename(file))
      if (args[0] === '--audit-css') return { status: 0, stdout: JSON.stringify({ declarations: [], failures: 0 }), stderr: '' }
      if (path.basename(file) === 'crabpad-stylec.exe') fs.writeFileSync(args[1], '')
      else assert.ok(args.includes('--check'), 'the fixture never starts a native window')
      return { status: 0, stdout: 'TEST-ONLY stub command', stderr: '' }
    } }),
    '../build/ui-build-plugins.cjs': () => ({ NativeUiCompiler: class {
      naiveEsmPlugin = { name: 'fixture' }
      createNativeVuePlugin() { return { name: 'fixture' } }
      createVueSfcPlugin() { return { name: 'fixture' } }
    } }),
    fixtureRequire: (directory, calls) => value => {
      const name = value.split(path.sep).join('/')
      if (name.endsWith('/node_modules/esbuild')) return { async build(options) {
        calls.push('FIXTURE_ONLY no real bundler')
        selectedEntrySource = fs.readFileSync(options.entryPoints[0], 'utf8')
        for (const plugin of options.plugins) if (plugin.setup) plugin.setup({
          onLoad(filter, read) { read({ path: path.join(options.absWorkingDir, 'src/components/crabpad.js'), namespace: 'file' }) },
        })
        fs.writeFileSync(options.outfile, 'void 0')
        return { metafile: { inputs: { 'src/components/crabpad.js': { bytes: 28 } } } }
      } }
      if (name.endsWith('/node_modules/@vue/compiler-sfc')) return { parse() { return { descriptor: { styles: [] }, errors: [] } } }
      return null
    },
  }, repo)
  return { ...f, ...loaded, config, selectedEntrySource: () => selectedEntrySource,
    componentSource: path.join(repo, 'native/components.tbl') }
}
function forbidIoAfterCommit(t, marker, operation) {
  let committed = false, after = 0
  const unlink = fs.unlinkSync
  t.mock.method(fs, 'unlinkSync', file => { unlink(file); if (file === marker) committed = true })
  for (const name of ['readFileSync', 'writeFileSync', 'appendFileSync', 'lstatSync', 'realpathSync', 'readdirSync', 'copyFileSync', 'mkdirSync', 'existsSync']) {
    const original = fs[name]
    t.mock.method(fs, name, (...args) => { if (committed) { after++; throw new Error('fallible I/O after incomplete marker removal: ' + name) } return original(...args) })
  }
  assert.doesNotThrow(operation)
  assert.equal(committed, true)
  assert.equal(after, 0)
  t.mock.restoreAll()
}

test('creator data fixture copies fixed canonical provenance and actual GLUE before its final marker with no later I/O', t => {
  const f = creatorDataFixture(t)
  forbidIoAfterCommit(t, path.join(f.output, 'INCOMPLETE.txt'), () => f.api.createScaffold(f.output))
  const inherited = require('../../licenses/generated-materials.cjs').readGeneratedMaterials(path.join(f.output, 'native/generated-components'),
    fs.readFileSync(path.join(f.output, 'native/components.tbl')))
  for (const [name, value] of f.snapshot.contents) assert.ok(inherited.contents.get(name).equals(value))
  for (const input of f.snapshot.companion.inputs.filter(row => row.root === 'repo' && row.role === 'native-glue')) {
    assert.equal(hash(fs.readFileSync(path.join(f.output, 'native', input.path))), input.bytes.sha256)
  }
  assert.deepEqual(f.calls, ['FIXTURE_ONLY no Cargo process'])
})

test('creator attributes changed component copy and retains incomplete output', t => {
  const f = creatorDataFixture(t), write = fs.writeFileSync
  let changed = false
  t.mock.method(fs, 'writeFileSync', (file, ...args) => {
    write(file, ...args)
    if (!changed && file === path.join(f.output, 'native/components.tbl')) { changed = true; fs.appendFileSync(file, 'bad copied table') }
  })
  assert.throws(() => f.api.createScaffold(f.output), generatedFailure('GENERATED_COPY_HASH_MISMATCH', 'components.tbl'))
  assert.equal(fs.existsSync(path.join(f.output, 'INCOMPLETE.txt')), true)
})

test('creator late source and original material drift cannot remove the original marker', t => {
  const f = creatorDataFixture(t), write = fs.writeFileSync
  let changed = false
  t.mock.method(fs, 'writeFileSync', (file, ...args) => {
    write(file, ...args)
    if (file === path.join(f.output, 'native/generated-components/generated/components.v1.json')) {
      changed = true
      fs.appendFileSync(f.componentSource, 'late source drift')
    }
  })
  assert.throws(() => f.api.createScaffold(f.output), generatedFailure('GENERATED_COPY_HASH_MISMATCH'))
  assert.equal(changed, true)
  assert.equal(fs.existsSync(path.join(f.output, 'INCOMPLETE.txt')), true)
})

test('distribution writer precommit guards copied generated metadata and keeps its incomplete marker', t => {
  const f = withGenerated(t), write = fs.writeFileSync
  const companion = path.join(f.source, 'third-party/generated/components.v1.json')
  let changed = false
  t.mock.method(fs, 'writeFileSync', (file, ...args) => {
    write(file, ...args)
    if (!changed && file === companion) { changed = true; fs.appendFileSync(file, '\n') }
  })
  assert.throws(() => materials.writeDistribution(f), generatedFailure('GENERATED_COPY_HASH_MISMATCH', 'generated/components.v1.json'))
  assert.equal(fs.existsSync(path.join(f.source, 'third-party/INCOMPLETE.txt')), true)
})

test('distribution writer removes its marker only after every fallible material/source check', t => {
  const f = withGenerated(t)
  forbidIoAfterCommit(t, path.join(f.source, 'third-party/INCOMPLETE.txt'), () => materials.writeDistribution(f))
})

function starterFailure(code, subject) {
  return error => {
    assert.equal(error.code, code, error.message)
    const rows = error.issues || [error]
    assert.ok(rows.some(row => row.kind === 'starter' && row.code === code
      && (!subject || row.subject.includes(subject)) && Object.hasOwn(row, 'expected') && Object.hasOwn(row, 'actual')),
    'starter failure must retain criterion, subject, expected and sampled actual truth')
    return true
  }
}

test('build entry rejects an incomplete starter root before any bundler, compiler or native work', async t => {
  const f = buildDataFixture(t)
  fs.writeFileSync(path.join(f.directory, 'INCOMPLETE.txt'), 'Starter generation incomplete\nFAILED: prior fixture run\n')
  await assert.rejects(f.api.build(), starterFailure('STARTER_INCOMPLETE', 'INCOMPLETE.txt'))
  assert.deepEqual(f.calls, [], 'an incomplete starter root must be refused before any bundler/compiler/native work')
  assert.equal(fs.existsSync(path.join(f.directory, 'target/build')), false)
  assert.equal(fs.readFileSync(path.join(f.directory, 'target/current.txt'), 'utf8'), 'previous-generation\n')
})

test('build data fixture publishes only the sealed generation copy and carries actual source watches and metadata', async t => {
  const f = buildDataFixture(t), watched = [], metadata = []
  const output = await f.api.build(false, { onInput: file => watched.push(file), onBuilt: files => metadata.push(...files) })
  assert.ok(f.selectedEntrySource().includes(JSON.stringify(path.join(f.directory, f.config.entry))),
    'bundle bootstrap imports the configured component entry')
  assert.deepEqual(JSON.parse(fs.readFileSync(path.join(output, 'native.config.json'), 'utf8')), f.config,
    'generated runtime config retains its established JSON shape and values')
  assert.ok(watched.includes(path.join(f.directory, 'crabpad.config.cjs')), 'project config is part of the source snapshot and watch set')
  assert.equal(fs.readFileSync(path.join(f.directory, 'target/current.txt'), 'utf8').trim(), path.basename(output))
  const inherited = require('../../licenses/generated-materials.cjs').readGeneratedMaterials(path.join(output, 'generated-components'),
    fs.readFileSync(path.join(output, 'components.tbl')))
  for (const [name, value] of f.snapshot.contents) {
    assert.ok(inherited.contents.get(name).equals(value))
    const source = path.join(f.directory, 'native/generated-components', name)
    assert.ok(watched.includes(source), 'actual generated source watch: ' + name)
    assert.ok(metadata.includes(source), 'inherited build metadata: ' + name)
  }
  assert.ok(watched.includes(f.componentSource))
  assert.ok(metadata.includes(f.componentSource))
  const resources = JSON.parse(fs.readFileSync(path.join(output, 'assets.manifest.json'), 'utf8'))
  assert.equal(resources.runtimeAbi, 1)
  assert.equal(resources.styleAbi, 2)
  assert.equal(resources.assets.length, 8)
  assert.equal(resources.assets.some(row => row.path.startsWith('generated-components/')), false)
  assert.ok(f.calls.every(value => value.startsWith('FIXTURE_ONLY')))
})

for (const phase of ['component copy', 'last source check', 'last copied-material check']) test('build rejects ' + phase + ' drift before replacing current-generation pointer', async t => {
  const f = buildDataFixture(t), copy = fs.copyFileSync, write = fs.writeFileSync
  let changed = false
  t.mock.method(fs, 'copyFileSync', (from, to, ...args) => {
    copy(from, to, ...args)
    if (from === f.componentSource) {
      if (phase === 'component copy') { changed = true; fs.appendFileSync(to, 'bad copy') }
      if (phase === 'last source check') { changed = true; fs.appendFileSync(from, 'changed source') }
    }
  })
  t.mock.method(fs, 'writeFileSync', (file, value, ...args) => {
    write(file, value, ...args)
    if (phase === 'last copied-material check' && file.startsWith(path.join(f.directory, 'target/current.txt') + '.')) {
      changed = true
      fs.appendFileSync(path.join(f.directory, 'target/build', value.trim(), 'generated-components/generated/components.v1.json'), '\n')
    }
  })
  await assert.rejects(f.api.build(), generatedFailure('GENERATED_COPY_HASH_MISMATCH'))
  assert.equal(changed, true, 'the intended final commit surface must be reached')
  assert.equal(fs.readFileSync(path.join(f.directory, 'target/current.txt'), 'utf8'), 'previous-generation\n')
})

for (const phase of ['copied metadata', 'late target table']) test('candidate ' + phase + ' cannot remove its incomplete marker', t => {
  const f = withGenerated(t)
  runtimeResources(f)
  materials.writeDistribution(f)
  const options = { projectRoot: f.directory, source: f.source, runtime: f.runtime }
  const out = path.join(f.directory, 'target/package', f.buildId)
  const copy = fs.copyFileSync, read = fs.readFileSync
  let changed = false
  t.mock.method(fs, 'copyFileSync', (from, to, ...args) => {
    copy(from, to, ...args)
    if (phase === 'copied metadata' && to === path.join(out, 'third-party/generated/components.v1.json')) {
      changed = true; fs.appendFileSync(to, '\n')
    }
  })
  t.mock.method(fs, 'readFileSync', (file, ...args) => {
    const value = read(file, ...args)
    if (phase === 'late target table' && file === path.join(out, 'INCOMPLETE.txt')) {
      changed = true; fs.appendFileSync(path.join(out, 'components.tbl'), 'late target drift')
    }
    return value
  })
  assert.throws(() => require('../../project/scaffold-package.cjs').packageStandalone(options), generatedFailure('GENERATED_COPY_HASH_MISMATCH'))
  assert.equal(changed, true)
  assert.equal(fs.existsSync(path.join(out, 'INCOMPLETE.txt')), true)
})
