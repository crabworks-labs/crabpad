'use strict'
const { test, before, after } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const cp = require('node:child_process')
const crypto = require('node:crypto')
const generated = require('../../licenses/generated-materials.cjs')
const fixture = require('./helpers/generated-material-fixture.cjs')
const { COMPANION, digest, fileRow } = fixture
const ROOT = path.resolve(__dirname, '../../../..')
const MODULE = path.resolve(ROOT, 'packages/crabpad-sdk/licenses/generated-materials.cjs')
const json = file => JSON.parse(fs.readFileSync(file, 'utf8'))
const BASE = path.join(require('../helpers/project-temp.cjs').testTempRoot(ROOT), 'generated-material-fixtures')
// One template per file: the fixture is built and captured once in `before`; every case
// clones it (private bytes, private record, same write/refresh/rehash/capture closures).
// `fresh` keeps the independent factory for cases whose subject is two separate builds.
let TEMPLATE, PROBE
const create = () => fixture.cloneGeneratedMaterialFixture(TEMPLATE, BASE)
const captured = () => fixture.cloneGeneratedMaterialFixture(TEMPLATE, BASE, { captured: true })
const fresh = () => fixture.createGeneratedMaterialFixture(BASE)
const PROBE_SOURCE = "'use strict';const fs=require('node:fs');const m=require(process.argv[2]);const q=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));try{const b=Buffer.from(q.component,'base64');let r;if(q.mode==='capture'){const a=q.args;r=m.captureGeneratedMaterials({outDir:a.outDir,evidenceDirectory:a.evidenceDirectory,componentBytes:Buffer.from(a.component,'base64'),runBytes:{A:Buffer.from(a.A,'base64'),B:Buffer.from(a.B,'base64')},runEvidence:a.runEvidence,roots:a.roots})}else if(q.mode==='inspect'){r=m.inspectGeneratedMaterials(q.directory,b);if(r.issues.length){console.log(JSON.stringify({issues:r.issues}));process.exitCode=1;return}}else r=m.readGeneratedMaterials(q.directory,b);console.log(JSON.stringify({ok:true,files:r.contents.size}))}catch(e){console.log(JSON.stringify({code:e.code,issues:e.issues,message:e.message}));process.exitCode=1}"
before(() => {
  TEMPLATE = fixture.buildGeneratedMaterialTemplate()
  PROBE = path.join(TEMPLATE.base, 'probe.cjs'); fs.writeFileSync(PROBE, PROBE_SOURCE)
})
after(() => { for (const directory of [TEMPLATE?.base, BASE]) fs.rmSync(directory, { recursive: true, force: true }) })
function changeJSON(file, change) { const value = json(file); change(value); fs.writeFileSync(file, JSON.stringify(value, null, 2) + '\n'); return value }
function attributed(thunk, code, subject = null) {
  let error; try { thunk() } catch (caught) { error = caught }
  assert.ok(error, 'attribution expected=' + code + ' actual=NO_FAILURE')
  assert.equal(error.code, code, 'attribution expected=' + code + ' actual=' + error.code + ': ' + error.message)
  assert.ok(Array.isArray(error.issues) && error.issues.length, 'attribution expected=structured issues actual=' + error.message)
  const issue = error.issues.find(row => row.code === code)
  assert.ok(issue, 'attribution expected issue=' + code + ' actual=' + JSON.stringify(error.issues))
  assert.equal(issue.kind, 'generated'); assert.equal(issue.componentPath, 'components.tbl')
  assert.equal(typeof issue.subject, 'string'); assert.ok(issue.subject.length > 0)
  if (subject) assert.match(issue.subject, subject)
  for (const key of ['expected', 'actual']) assert.ok(Object.hasOwn(issue, key) && (issue[key] === null || ['string', 'number', 'boolean'].includes(typeof issue[key])), 'missing/scalar attribution ' + key)
  assert.notEqual(issue.expected, issue.actual, 'attribution must distinguish the failing predicate')
  return issue
}
function blackBox(f, mode = 'read', modulePath = MODULE) {
  const request = path.join(f.root, 'probe-request.json')
  const q = { mode, directory: f.directory, component: f.args.componentBytes.toString('base64'), args: { ...f.args, componentBytes: undefined, runBytes: undefined,
    component: f.args.componentBytes.toString('base64'), A: f.args.runBytes.A.toString('base64'), B: f.args.runBytes.B.toString('base64') } }
  fs.writeFileSync(request, JSON.stringify(q))
  const r = cp.spawnSync(process.execPath, [PROBE, modulePath, request], { encoding: 'utf8', windowsHide: true, timeout: 20000 })
  assert.equal(r.error, undefined, 'probe process error ' + r.error); assert.equal(r.signal, null)
  return { exitCode: r.status, value: JSON.parse(r.stdout.trim()), stderr: r.stderr }
}
function portableFailure(f, code, subject) {
  const issue = attributed(() => generated.readGeneratedMaterials(f.directory, f.args.componentBytes), code, subject), probe = blackBox(f)
  assert.equal(probe.exitCode, 1, 'black-box expected exit=1 actual=' + probe.exitCode)
  assert.ok(probe.value.issues.some(row => row.code === code && row.subject === issue.subject && row.expected === issue.expected && row.actual === issue.actual), JSON.stringify(probe.value))
  return issue
}
function updateCompanion(f, change) { return changeJSON(path.join(f.directory, COMPANION), change) }
function replaceEvidence(f, which, change) {
  const row = which === 'trace' ? f.args.runEvidence.verification.trace : f.args.runEvidence.verification.sourceProofs[0]
  changeJSON(path.join(f.args.evidenceDirectory, row.path), change); f.rehashEvidence()
}
test('GREEN independent capture: four associations, two originals, false clearance, exact companion map', () => {
  const f = create(); let snapshot
  assert.doesNotThrow(() => { snapshot = f.capture() }, 'expected=validated snapshot actual=TDD boundary failure')
  assert.deepEqual(Object.keys(snapshot).sort(), ['companion', 'contents']); assert.ok(snapshot.contents instanceof Map)
  assert.ok(snapshot.contents.has(COMPANION)); assert.equal(snapshot.contents.has('components.tbl'), false)
  assert.equal(snapshot.companion.associations.length, 4)
  assert.equal([...snapshot.contents.keys()].filter(name => name.startsWith('texts/')).length, 2)
  for (const key of ['allInputsAudited', 'semanticOriginalAudited', 'licensesComplete']) assert.equal(snapshot.companion[key], false)
  assert.equal(snapshot.companion.status, 'INVENTORY_NOT_DISTRIBUTION_CLEARANCE')
  assert.equal(snapshot.companion.verification.verifiedFiles, snapshot.companion.verification.fileLoads)
  assert.equal(snapshot.companion.verification.events, snapshot.companion.verification.fileLoads + 4)
  assert.equal(fs.existsSync(path.join(f.directory, 'INCOMPLETE.txt')), false)
  const probe = blackBox(f); assert.equal(probe.exitCode, 0); assert.equal(probe.value.ok, true)
})
test('GREEN relocation: missing dev sources remain explicitly BUILD_TIME_ONLY', () => {
  const f = captured(), to = path.join(f.root, 'relocated'); fs.cpSync(f.directory, to, { recursive: true })
  for (const directory of Object.values(f.args.roots)) fs.renameSync(directory, directory + '-unavailable')
  const read = generated.readGeneratedMaterials(to, f.args.componentBytes)
  assert.equal(read.companion.derivationSha256, f.snapshot.companion.derivationSha256)
  const buildTimeOnly = read.companion.inputs.filter(row => row.snapshot === null).map(row => ({ id: row.id, state: 'BUILD_TIME_ONLY' }))
  assert.ok(buildTimeOnly.some(row => row.id === 'node' && row.state === 'BUILD_TIME_ONLY')); assert.ok(buildTimeOnly.some(row => row.id === 'producer'))
  assert.deepEqual(generated.inspectGeneratedMaterials(to, f.args.componentBytes).issues, [])
})
test('GREEN canonical identity excludes raw dates and scratch paths but preserves effective argv order', () => {
  const a = fresh(), b = fresh(); assert.equal(a.args.runEvidence.inputsSha256, b.args.runEvidence.inputsSha256)
  assert.equal(a.args.runEvidence.derivationSha256, b.args.runEvidence.derivationSha256)
  const r = structuredClone(a.args.runEvidence); r.inputs.reverse(); r.packages.reverse(); r.associations.reverse()
  assert.equal(fixture.inputIdentity(r), a.args.runEvidence.inputsSha256); r.execution.argv.reverse()
  assert.notEqual(fixture.inputIdentity(r), a.args.runEvidence.inputsSha256)
  const raw = path.join(a.args.evidenceDirectory, 'raw/run-a.receipt.json')
  changeJSON(raw, row => { row.started = '2026-11-16T00:00:00.000Z'; row.finished = '2026-11-16T00:00:01.000Z' })
  changeJSON(path.join(a.args.evidenceDirectory, a.args.runEvidence.reproduction.runs[0].receipt.path), row => { row.raw = fileRow(row.raw.path, fs.readFileSync(raw)) })
  a.rehashEvidence(); assert.equal(a.args.runEvidence.derivationSha256, b.args.runEvidence.derivationSha256); assert.doesNotThrow(() => a.capture())
})
test('missing companion and pending verification are distinct structured nonzero failures', () => {
  const f = create(); fs.mkdirSync(f.directory); portableFailure(f, 'GENERATED_PROVENANCE_MISSING', /companion/)
  const inspected = generated.inspectGeneratedMaterials(f.directory, f.args.componentBytes); assert.equal(inspected.snapshot, null); assert.equal(inspected.issues[0].code, 'GENERATED_PROVENANCE_MISSING')
  const g = captured(); updateCompanion(g, row => { row.verification.state = 'UNVERIFIED'; row.verification.returnedSourceDisk = 'PENDING' })
  portableFailure(g, 'GENERATED_SOURCE_VERIFICATION_PENDING', /module-v2 returned source versus disk/)
})
for (const [name, change] of [
  ['version', row => { row.schemaVersion = 99 }], ['pipeline', row => { row.pipeline = 'extract-naive-styles/9' }],
  ['extra top field', row => { row.success = true }], ['extra nested field', row => { row.component.count = 3 }],
  ['clearance', row => { row.licensesComplete = true }], ['all-inputs', row => { row.allInputsAudited = true }], ['semantic-original', row => { row.semanticOriginalAudited = true }],
]) test('closed schema rejects ' + name, () => { const f = captured(); updateCompanion(f, change); portableFailure(f, 'GENERATED_SCHEMA_UNSUPPORTED') })
test('duplicate JSON keys fail rather than last-key-wins', () => {
  const f = captured(), file = path.join(f.directory, COMPANION), source = fs.readFileSync(file, 'utf8')
  fs.writeFileSync(file, source.replace('"schemaVersion": 1', '"schemaVersion": 99,"schemaVersion": 1')); portableFailure(f, 'GENERATED_SCHEMA_UNSUPPORTED', /duplicate JSON key/)
})
test('actual table hash changes even with unchanged header/count', () => { const f = captured(); f.args.componentBytes[f.args.componentBytes.length - 2] ^= 1; portableFailure(f, 'GENERATED_ASSET_HASH_MISMATCH', /components.tbl/) })
for (const [name, mutate, code] of [
  ['missing', file => fs.unlinkSync(file), 'GENERATED_ORIGINAL_MISSING'],
  ['truncated', file => fs.writeFileSync(file, fs.readFileSync(file).subarray(0, 1020)), 'GENERATED_ORIGINAL_HASH_MISMATCH'],
  ['generic MIT', file => fs.writeFileSync(file, 'MIT License\nCopyright nobody\n'), 'GENERATED_ORIGINAL_HASH_MISMATCH'],
]) test('complete original rejects ' + name, () => { const f = captured(), row = f.snapshot.companion.associations[0].originals[0]; mutate(path.join(f.directory, row.path)); portableFailure(f, code, /naive-ui|TuSimple/) })
test('four associations cannot collapse just because three share original bytes', () => { const f = captured(); updateCompanion(f, row => { row.associations.pop() }); portableFailure(f, 'GENERATED_MATERIAL_CONFLICT') })
for (const role of ['producer', 'js-encoder', 'radio-lowering', 'import-helper', 'style-module', 'follower-original', 'native-glue', 'rust-driver', 'css-parser', 'table-encoder', 'compiler-executable', 'node-executable', 'manifest', 'lock', 'source-verifier']) test('live independent disk hash for ' + role, () => {
  const f = create(), input = f.inputs.find(row => row.role === role), file = path.join(f.args.roots[input.root], input.path)
  fs.writeFileSync(file, Buffer.concat([fs.readFileSync(file), Buffer.from('mutated')]))
  attributed(() => f.capture(), 'GENERATED_SOURCE_IDENTITY_MISMATCH', new RegExp(input.id))
  const probe = blackBox(f, 'capture'); assert.equal(probe.exitCode, 1); assert.equal(probe.value.code, 'GENERATED_SOURCE_IDENTITY_MISMATCH'); assert.equal(fs.existsSync(f.directory), false)
})
for (const name of ['sources/native-glue.js', 'sources/vueuc/Follower.js', 'metadata/package-lock.json', 'metadata/manifests/naive-ui.json']) test('portable transported bytes changed: ' + name, () => {
  const f = captured(), file = path.join(f.directory, name); fs.writeFileSync(file, Buffer.concat([fs.readFileSync(file), Buffer.from('changed')])); portableFailure(f, 'GENERATED_SOURCE_IDENTITY_MISMATCH')
})
test('selected lock bytes must equal canonical selection from full lock document', () => {
  const f = create(), source = f.args.runEvidence.packages[0].source, file = path.join(f.args.evidenceDirectory, source.lockEntry.path), entry = json(file)
  entry.resolved += '-other-revision'; fs.writeFileSync(file, fixture.canonicalJSON(entry)); Object.assign(source.lockEntry, fileRow(source.lockEntry.path, fs.readFileSync(file)))
  attributed(() => f.capture(), 'GENERATED_MATERIAL_CONFLICT', /selected lock/)
})
test('same name/version with different source identity is not merged', () => { const f = captured(); updateCompanion(f, row => { row.packages[0].sourceIdentitySha256 = '0'.repeat(64) }); portableFailure(f, 'GENERATED_MATERIAL_CONFLICT', /source identity/) })
test('Follower/native GLUE adaptation is explicit and cannot change owner', () => {
  const f = captured(); updateCompanion(f, row => { row.adaptations = [] }); portableFailure(f, 'GENERATED_SOURCE_VERIFICATION_PENDING', /Follower/)
  const g = captured(); updateCompanion(g, row => { row.adaptations[0].ownerPackageId = 'naive-ui' }); portableFailure(g, 'GENERATED_MATERIAL_CONFLICT', /Follower/)
})
for (const [name, change] of [
  ['A != B', f => { f.args.runBytes.A = Buffer.from('other table') }], ['A = B != inherited', f => { f.args.runBytes.A = f.args.runBytes.B = Buffer.from('other table') }],
  ['different input digest', f => { f.args.runEvidence.reproduction.runs[1].inputsSha256 = '0'.repeat(64) }], ['nonzero run', f => { f.args.runEvidence.reproduction.runs[0].exitCode = 7 }],
  ['wrong A/B order', f => { f.args.runEvidence.reproduction.runs.reverse() }],
]) test('reproduction rejects ' + name, () => { const f = create(); change(f); attributed(() => f.capture(), 'GENERATED_REPRODUCIBILITY_MISMATCH') })
test('raw nonzero receipt is not promoted by normalized success flags', () => {
  const f = create(), raw = path.join(f.args.evidenceDirectory, 'raw/run-a.receipt.json'); changeJSON(raw, row => { row.exitCode = 9 })
  changeJSON(path.join(f.args.evidenceDirectory, f.args.runEvidence.reproduction.runs[0].receipt.path), row => { row.raw = fileRow(row.raw.path, fs.readFileSync(raw)) }); f.rehashEvidence()
  attributed(() => f.capture(), 'GENERATED_REPRODUCIBILITY_MISMATCH', /receipt/)
})
for (const [name, which, change, code] of [
  ['missing proof', 'proof', row => { row.files.pop() }, 'GENERATED_SOURCE_VERIFICATION_PENDING'], ['fake disk digest', 'proof', row => { row.files[0].disk.sha256 = '0'.repeat(64) }, 'GENERATED_SOURCE_IDENTITY_MISMATCH'],
  ['missing trace entry', 'trace', row => { row.events.shift() }, 'GENERATED_SOURCE_VERIFICATION_PENDING'], ['unclosed trace', 'trace', row => { row.normallyClosed = false }, 'GENERATED_SOURCE_VERIFICATION_PENDING'],
  ['dropped event', 'trace', row => { row.droppedEvents = 1 }, 'GENERATED_SOURCE_VERIFICATION_PENDING'], ['unresolved load', 'trace', row => { row.events[0].returnedSource = null }, 'GENERATED_SOURCE_VERIFICATION_PENDING'],
  ['unknown proof version', 'proof', row => { row.schemaVersion = 9 }, 'GENERATED_SCHEMA_UNSUPPORTED'],
]) test('strict parser rejects ' + name, () => { const f = create(); replaceEvidence(f, which, change); attributed(() => f.capture(), code) })
test('forged all-green counters do not replace distinct file proof set', () => { const f = captured(); updateCompanion(f, row => { row.verification.verifiedFiles = row.verification.events }); portableFailure(f, 'GENERATED_SOURCE_VERIFICATION_PENDING', /verified files/) })
test('exact closure rejects unlisted files, traversal, case collision, junction/link', () => {
  const f = captured(); fs.writeFileSync(path.join(f.directory, 'unlisted.txt'), 'unlisted'); portableFailure(f, 'GENERATED_FILE_SET_MISMATCH')
  const g = captured(); updateCompanion(g, row => { row.inputs[0].path = '../escape' }); portableFailure(g, 'GENERATED_PATH_INVALID')
  const h = captured(); updateCompanion(h, row => { row.inputs.push({ ...row.inputs[0], id: 'case-alias', path: row.inputs[0].path.toUpperCase() }) }); portableFailure(h, 'GENERATED_PATH_INVALID')
  const j = captured(), from = path.join(j.directory, 'sources'), to = from + '-actual'; fs.renameSync(from, to); fs.symlinkSync(to, from, process.platform === 'win32' ? 'junction' : 'dir'); assert.match(portableFailure(j, 'GENERATED_PATH_INVALID', /sources/).actual, /linked|junction/)
})
test('missing live input remains nonzero with no output', () => { const f = create(), row = f.inputs.find(row => row.id === 'producer'); fs.unlinkSync(path.join(f.args.roots[row.root], row.path)); attributed(() => f.capture(), 'GENERATED_SOURCE_IDENTITY_MISMATCH', /producer/); assert.equal(fs.existsSync(f.directory), false) })
test('transported material cap is 1MiB independently of source executable cap', () => { const f = create(), row = f.inputs.find(row => row.id === 'native-glue').snapshot; fs.writeFileSync(path.join(f.args.evidenceDirectory, row.path), Buffer.alloc(1024 * 1024 + 1)); attributed(() => f.capture(), 'GENERATED_INPUT_TOO_LARGE') })
test('86989128-byte Node source hashes without transport; >128MiB rejects before read', () => {
  const f = create(), row = f.inputs.find(row => row.id === 'node'), file = path.join(f.args.roots.node, row.path), fd = fs.openSync(file, 'w'), hash = crypto.createHash('sha256'), block = Buffer.alloc(1024 * 1024)
  let n = 86989128; try { while (n) { const part = block.subarray(0, Math.min(n, block.length)); fs.writeSync(fd, part); hash.update(part); n -= part.length } } finally { fs.closeSync(fd) }
  row.bytes = { size: 86989128, sha256: hash.digest('hex') }; f.refreshIdentities(); assert.doesNotThrow(() => f.capture()); assert.equal(row.snapshot, null)
  const g = create(), node = g.inputs.find(row => row.id === 'node'); fs.truncateSync(path.join(g.args.roots.node, node.path), 128 * 1024 * 1024 + 1); attributed(() => g.capture(), 'GENERATED_INPUT_TOO_LARGE')
})
test('source drift after copy retains marker and attributed copy-race failure', () => {
  const f = create(), input = f.inputs.find(row => row.id === 'producer'), source = path.join(f.args.roots[input.root], input.path), original = fs.writeFileSync; let mutated = false
  fs.writeFileSync = function(file, value, options) { const result = original.call(this, file, value, options); if (!mutated && String(file).endsWith('components.v1.json')) { mutated = true; original(source, 'changed during capture') } return result }
  try { attributed(() => f.capture(), 'GENERATED_COPY_HASH_MISMATCH', /producer/) } finally { fs.writeFileSync = original }
  assert.equal(mutated, true); assert.equal(fs.existsSync(path.join(f.directory, 'INCOMPLETE.txt')), true)
})
test('copied available bytes changed before pending verification retain marker', () => {
  const f = create(), original = fs.writeFileSync; let mutated = false
  fs.writeFileSync = function(file, value, options) { const result = original.call(this, file, value, options); if (!mutated && String(file).startsWith(f.directory) && String(file).endsWith('native-glue.js')) { mutated = true; original(file, 'copy changed') } return result }
  try { attributed(() => f.capture(), 'GENERATED_COPY_HASH_MISMATCH') } finally { fs.writeFileSync = original }
  assert.equal(mutated, true); assert.equal(fs.existsSync(path.join(f.directory, 'INCOMPLETE.txt')), true)
})
test('exclusive output never overwrites an existing snapshot', () => { const f = captured(), before = fs.readFileSync(path.join(f.directory, COMPANION)); attributed(() => f.capture(), 'GENERATED_OUTPUT_EXISTS'); assert.deepEqual(fs.readFileSync(path.join(f.directory, COMPANION)), before) })
test('no fallible I/O remains after marker removal', () => {
  const f = create(), originalUnlink = fs.unlinkSync, originals = {}, names = ['readFileSync', 'openSync', 'lstatSync', 'readdirSync', 'realpathSync']; let removed = false
  for (const name of names) { originals[name] = fs[name]; fs[name] = function(...args) { assert.equal(removed, false, 'fallible ' + name + ' after marker removal'); return originals[name].apply(this, args) } }
  fs.unlinkSync = function(file) { const result = originalUnlink.call(this, file); if (String(file).endsWith('INCOMPLETE.txt')) removed = true; return result }
  try { assert.doesNotThrow(() => f.capture()) } finally { fs.unlinkSync = originalUnlink; for (const name of names) fs[name] = originals[name] }
  assert.equal(removed, true)
})
test('real short-circuit verifier mutation collapses the black-box checker', () => {
  const f = captured(); updateCompanion(f, row => { row.verification.returnedSourceDisk = 'PENDING' }); const baseline = blackBox(f)
  assert.equal(baseline.exitCode, 1); assert.equal(baseline.value.code, 'GENERATED_SOURCE_VERIFICATION_PENDING')
  const mutant = path.join(f.root, 'mutant-generated-materials.cjs'), source = fs.readFileSync(MODULE, 'utf8')
  fs.writeFileSync(mutant, source + '\nmodule.exports.readGeneratedMaterials=()=>({companion:{},contents:new Map()})\n')
  const bypass = blackBox(f, 'read', mutant); assert.equal(bypass.exitCode, 0); assert.equal(bypass.value.ok, true)
  const checker = path.join(f.root, 'bypass-checker.cjs')
  fs.writeFileSync(checker, "const cp=require('node:child_process');const r=cp.spawnSync(process.execPath,process.argv.slice(2),{encoding:'utf8'});const q=JSON.parse(r.stdout);if(r.status!==1||q.code!=='GENERATED_SOURCE_VERIFICATION_PENDING'){console.error(JSON.stringify({expectedExit:1,actualExit:r.status,expectedCode:'GENERATED_SOURCE_VERIFICATION_PENDING',actualCode:q.code||'NO_FAILURE'}));process.exitCode=1}")
  const r = cp.spawnSync(process.execPath, [checker, PROBE, mutant, path.join(f.root, 'probe-request.json')], { encoding: 'utf8', windowsHide: true, timeout: 20000 })
  assert.equal(r.status, 1); assert.match(r.stderr, /"actualExit":0/); assert.match(r.stderr, /NO_FAILURE/)
})

test('GREEN UNVERIFIED preparation becomes detached live-verified output without input/raw mutation', () => {
  const f = create(), before = structuredClone(f.args.runEvidence), raw = new Map(['raw/module-loads-v2.json', 'raw/module-disk-proof-01.json', 'raw/run-a.receipt.json', 'raw/run-b.receipt.json'].map(name => [name, fs.readFileSync(path.join(f.args.evidenceDirectory, name))]))
  assert.equal(before.verification.state, 'UNVERIFIED'); const snapshot = f.capture()
  assert.deepEqual(f.args.runEvidence, before); assert.equal(snapshot.companion.verification.state, 'REPRODUCED_DECLARED_INPUTS_VERIFIED')
  assert.equal(snapshot.companion.inputsSha256, before.inputsSha256); assert.notEqual(snapshot.companion.derivationSha256, before.derivationSha256)
  for (const [name, bytes] of raw) { assert.deepEqual(fs.readFileSync(path.join(f.args.evidenceDirectory, name)), bytes); assert.deepEqual(snapshot.contents.get(name), bytes) }
})
test('portable UNVERIFIED cannot promote itself with supplied VERIFIED flags or counters', () => {
  const f = captured(); updateCompanion(f, r => { r.verification.state = 'UNVERIFIED'; r.verification.returnedSourceDisk = 'VERIFIED' })
  portableFailure(f, 'GENERATED_SOURCE_VERIFICATION_PENDING'); const result = generated.inspectGeneratedMaterials(f.directory, f.args.componentBytes)
  assert.equal(result.snapshot, null); assert.equal(result.issues[0].code, 'GENERATED_SOURCE_VERIFICATION_PENDING')
})
test('GREEN actual inline producer GLUE needs no invented helper or duplicate executed module', () => {
  const f = create(), r = f.args.runEvidence; r.inputs = r.inputs.filter(x => x.role !== 'native-glue'); r.adaptations[0].nativeInputIds = ['producer']; f.refreshIdentities()
  const s = f.capture(); assert.deepEqual(s.companion.adaptations[0].nativeInputIds, ['producer']); assert.equal(s.companion.inputs.some(x => x.role === 'native-glue'), false)
  assert.equal(s.companion.inputs.find(x => x.role === 'follower-original').path, 'ui/node_modules/vueuc/es/binder/src/Follower.js')
})
test('wrong selected vueuc Follower.mjs is rejected, never renamed or fetched', () => {
  const f = create(); f.inputs.find(x => x.role === 'follower-original').path = 'ui/node_modules/vueuc/es/binder/src/Follower.mjs'
  attributed(() => f.capture(), 'GENERATED_MATERIAL_CONFLICT', /Follower/); assert.equal(fs.existsSync(f.directory), false)
})
function changeRaw(f, which, change) {
  const reference = which === 'trace' ? f.args.runEvidence.verification.trace : which === 'proof' ? f.args.runEvidence.verification.sourceProofs[0] : f.args.runEvidence.reproduction.runs[0].receipt
  const normalized = json(path.join(f.args.evidenceDirectory, reference.path)), raw = path.join(f.args.evidenceDirectory, normalized.raw.path)
  changeJSON(raw, change); normalized.raw = fileRow(normalized.raw.path, fs.readFileSync(raw)); f.writeJSON(reference.path, normalized); f.rehashEvidence()
}
for (const which of ['trace', 'proof', 'receipt']) test('strict raw ' + which + ' unknown fields are not trusted transport', () => {
  const f = create(); changeRaw(f, which, r => { r.fakeSuccess = true }); attributed(() => f.capture(), 'GENERATED_SCHEMA_UNSUPPORTED')
})
test('raw trace failure cannot hide behind normalized green flags', () => { const f = create(); changeRaw(f, 'trace', r => { r.closedNormally = false }); attributed(() => f.capture(), 'GENERATED_SOURCE_VERIFICATION_PENDING', /raw trace/) })
test('raw proof green labels and counters cannot replace actual file rows', () => { const f = create(); changeRaw(f, 'proof', r => { r.results = [] }); attributed(() => f.capture(), 'GENERATED_SOURCE_VERIFICATION_PENDING', /row closure/) })
test('raw ordered argv is a stable executed setting, not a sorted argument set', () => { const f = create(); changeRaw(f, 'receipt', r => { r.args.reverse() }); attributed(() => f.capture(), 'GENERATED_REPRODUCIBILITY_MISMATCH') })
test('old verifier identity is rejected independently of every supplied success field', () => { const f = create(); f.args.runEvidence.verification.verifier.sha256 = '0'.repeat(64); f.refreshIdentities(); attributed(() => f.capture(), 'GENERATED_SOURCE_IDENTITY_MISMATCH', /verifier/) })
function outerFixture() {
  const f = captured(), notices = 'Fixture notices, inventory only; never distribution clearance.\n'; fs.writeFileSync(path.join(f.directory, 'NOTICES.md'), notices)
  const o = { schemaVersion: 2, kind: 'distribution', status: 'INVENTORY_NOT_DISTRIBUTION_CLEARANCE', licensesComplete: false, buildId: 'fixture-native', runtimeSha256: digest(Buffer.from('actual-runtime-identity-owned-by-license-reader')).sha256,
    packages: [], files: [...f.snapshot.contents].map(([name, bytes]) => fileRow(name, bytes)).concat([fileRow('NOTICES.md', Buffer.from(notices))]), missing: [], caveats: [],
    generatedComponents: { componentPath: 'components.tbl', companion: fileRow(COMPANION, f.snapshot.contents.get(COMPANION)), derivationSha256: f.snapshot.companion.derivationSha256 } }
  const file = path.join(f.directory, 'inventory.json'); fs.writeFileSync(file, JSON.stringify(o, null, 2) + '\n'); return { f, o, file }
}
test('GREEN auxiliary distribution-v2 verifies whole closure but returns generated materials only', () => {
  const { f, o, file } = outerFixture(), extra = Buffer.from('Other package context license; not a generated contributor.\n')
  fs.writeFileSync(path.join(f.directory, 'texts/context-only.txt'), extra); o.files.push(fileRow('texts/context-only.txt', extra)); fs.writeFileSync(file, JSON.stringify(o))
  const snapshot = generated.readGeneratedMaterials(f.directory, f.args.componentBytes); assert.deepEqual([...snapshot.contents.keys()], [...f.snapshot.contents.keys()])
  assert.equal(snapshot.contents.has('inventory.json'), false); assert.equal(snapshot.contents.has('NOTICES.md'), false); assert.equal(snapshot.contents.has('texts/context-only.txt'), false)
  assert.equal(blackBox(f).exitCode, 0)
})
for (const [name, change, code] of [
  ['old version', o => { o.schemaVersion = 1 }, 'GENERATED_SCHEMA_UNSUPPORTED'],
  ['extra inventory field', o => { o.success = true }, 'GENERATED_SCHEMA_UNSUPPORTED'],
  ['wrong companion binding', o => { o.generatedComponents.derivationSha256 = '0'.repeat(64) }, 'GENERATED_SCHEMA_UNSUPPORTED'],
  ['missing generated entry', o => { o.files = o.files.filter(x => x.path !== COMPANION) }, 'GENERATED_FILE_SET_MISMATCH'],
  ['duplicate outer entry', o => { o.files.push(o.files[0]) }, 'GENERATED_SCHEMA_UNSUPPORTED'],
]) test('auxiliary distribution-v2 rejects ' + name, () => { const { f, o, file } = outerFixture(); change(o); fs.writeFileSync(file, JSON.stringify(o)); portableFailure(f, code) })
test('auxiliary container hashes non-generated declared bytes and rejects unlisted extras', () => {
  const { f } = outerFixture(); fs.writeFileSync(path.join(f.directory, 'NOTICES.md'), 'changed'); portableFailure(f, 'GENERATED_COPY_HASH_MISMATCH', /NOTICES/)
  const g = outerFixture().f; fs.writeFileSync(path.join(g.directory, 'unknown.txt'), 'unlisted'); portableFailure(g, 'GENERATED_FILE_SET_MISMATCH')
})
test('outer inventory actual bytes have their own 2MiB bound', () => { const { f, file } = outerFixture(); fs.appendFileSync(file, Buffer.alloc(2 * 1024 * 1024, 32)); portableFailure(f, 'GENERATED_INPUT_TOO_LARGE', /outer inventory/) })
test('non-executable live source cap is 64MiB independently of Node/compiler cap', () => { const f = create(), row = f.inputs.find(x => x.id === 'producer'); fs.truncateSync(path.join(f.args.roots[row.root], row.path), 64 * 1024 * 1024 + 1); attributed(() => f.capture(), 'GENERATED_INPUT_TOO_LARGE', /producer/) })
test('compiler executable actual bound is 128MiB, not 64MiB or transport bound', () => { const f = create(), row = f.inputs.find(x => x.id === 'compiler'); fs.truncateSync(path.join(f.args.roots[row.root], row.path), 128 * 1024 * 1024 + 1); attributed(() => f.capture(), 'GENERATED_INPUT_TOO_LARGE', /compiler/) })
for (const [name, change, expected, actual] of [
  ['input count', r => { r.inputs = Array.from({ length: 4097 }, (_, i) => ({ ...r.inputs[0], id: 'input-' + i })) }, 4096, 4097],
  ['package count', r => { r.packages = Array.from({ length: 769 }, (_, i) => ({ ...r.packages[0], id: 'pkg-' + i })) }, 768, 769],
  ['original references', r => { r.associations[0].originals = Array(65).fill(r.associations[0].originals[0]) }, 64, 65],
  ['trace counter', r => { r.verification.events = 65537 }, 65536, 65537],
]) test('bounded wire count rejects ' + name, () => { const f = create(); change(f.args.runEvidence); const issue = attributed(() => f.capture(), 'GENERATED_INPUT_TOO_LARGE'); assert.equal(issue.expected, expected); assert.equal(issue.actual, actual) })
test('transported total byte limit is 32MiB over unique physically available files', () => {
  const f = create(), bytes = Buffer.alloc(1024 * 1024), d = digest(bytes)
  fs.mkdirSync(path.join(f.args.evidenceDirectory, 'sources/extra'), { recursive: true }); fs.mkdirSync(path.join(f.args.roots.repo, 'inputs'), { recursive: true })
  for (let i = 0; i < 32; i++) {
    const relative = 'inputs/extra-' + i + '.cjs', snapshotPath = 'sources/extra/' + i + '.cjs'
    fs.writeFileSync(path.join(f.args.roots.repo, relative), bytes); fs.writeFileSync(path.join(f.args.evidenceDirectory, snapshotPath), bytes)
    f.inputs.push({ id: 'extra-' + i, root: 'repo', path: relative, role: 'import-helper', bytes: d, packageId: null, snapshot: fileRow(snapshotPath, bytes) })
  }
  f.refreshIdentities(); const issue = attributed(() => f.capture(), 'GENERATED_INPUT_TOO_LARGE', /total material bytes/); assert.equal(issue.expected, 32 * 1024 * 1024); assert.ok(issue.actual > issue.expected); assert.equal(fs.existsSync(f.directory), false)
})
test('raw copied proof cannot mutate between preflight and seal', () => {
  const f = create(), original = fs.writeFileSync; let mutated = false
  fs.writeFileSync = function(file, bytes, options) { const result = original.call(this, file, bytes, options); if (!mutated && String(file).endsWith('components.v1.json')) { mutated = true; original(path.join(f.args.evidenceDirectory, 'raw/module-disk-proof-01.json'), 'post-copy source changed') } return result }
  try { attributed(() => f.capture(), 'GENERATED_COPY_HASH_MISMATCH', /post-copy source material/) } finally { fs.writeFileSync = original }
  assert.equal(mutated, true); assert.equal(fs.existsSync(path.join(f.directory, 'INCOMPLETE.txt')), true)
})
test('A/B caller Buffer drift during copy is rechecked before seal', () => {
  const f = create(), original = fs.writeFileSync; let mutated = false
  fs.writeFileSync = function(file, bytes, options) { const result = original.call(this, file, bytes, options); if (!mutated && String(file).endsWith('components.v1.json')) { mutated = true; f.args.runBytes.B[0] ^= 1 } return result }
  try { attributed(() => f.capture(), 'GENERATED_COPY_HASH_MISMATCH', /actual run B/) } finally { fs.writeFileSync = original }
  assert.equal(mutated, true); assert.equal(fs.existsSync(path.join(f.directory, 'INCOMPLETE.txt')), true)
})
test('closed capture arguments reject extra transport carrier fields', () => { const f = create(); f.args.fakeSuccess = true; attributed(() => f.capture(), 'GENERATED_SCHEMA_UNSUPPORTED', /capture arguments keys/); assert.equal(fs.existsSync(f.directory), false) })
