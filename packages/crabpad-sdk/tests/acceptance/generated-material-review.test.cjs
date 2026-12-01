'use strict'
const { testTempRoot } = require('../helpers/project-temp.cjs')
// Actual temporary files + public APIs, never generator/Cargo/installed data writes.
const { test, before, after } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const cp = require('node:child_process')
const shared = require('../scaffold/helpers/generated-material-fixture.cjs')
const ROOT = require('../helpers/repository-root.cjs')
const generated = require(path.join(ROOT, 'packages/crabpad-sdk/licenses/generated-materials.cjs'))
const normalizer = require(path.join(ROOT, 'packages/crabpad-sdk/crabpad/tools/materials/capture-generated-components.cjs'))
const BASE = path.join(testTempRoot(ROOT), 'generated-material-review-fixtures')
const MODULE = path.join(ROOT, 'packages/crabpad-sdk/licenses/generated-materials.cjs')
const { COMPANION, digest, fileRow } = shared
const token = name => '$' + '{' + name + '}'
const parse = b => JSON.parse(b.toString('utf8'))
const clone = x => structuredClone(x)
// One template per file: the review fixture (settings bound to the ${output} token) is built
// and captured once in `before`; every case clones it (private bytes, private record, same
// write/refresh/rehash/capture closures). `fresh` keeps the independent factory for the M3
// cases, whose subject is the factory/write guard itself.
let TEMPLATE, PROBE
const fresh = () => shared.createGeneratedMaterialFixture(BASE)
const create = () => shared.cloneGeneratedMaterialFixture(TEMPLATE, BASE)
const captured = () => shared.cloneGeneratedMaterialFixture(TEMPLATE, BASE, { captured: true })
const PROBE_SOURCE = "'use strict';const fs=require('node:fs'),m=require(process.argv[2]),q=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));const a=q.args;a.componentBytes=Buffer.from(a.componentBytes,'base64');a.runBytes={A:Buffer.from(a.runBytes.A,'base64'),B:Buffer.from(a.runBytes.B,'base64')};try{const r=q.mode==='capture'?m.captureGeneratedMaterials(a):m.readGeneratedMaterials(q.directory,a.componentBytes);console.log(JSON.stringify({ok:true,files:r.contents.size}));process.exitCode=0}catch(e){console.log(JSON.stringify({code:e.code,issues:e.issues,message:e.message}));process.exitCode=1}"
before(() => {
  TEMPLATE = shared.buildGeneratedMaterialTemplate({ executionSettings: { TEMP: token('output') + '/.tmp/te', TMP: token('output') + '/.tmp/te', CRABPAD_OUT_ROOT: token('output') } })
  PROBE = path.join(TEMPLATE.base, 'review-probe.cjs'); fs.writeFileSync(PROBE, PROBE_SOURCE)
})
after(() => { for (const directory of [TEMPLATE?.base, BASE]) fs.rmSync(directory, { recursive: true, force: true }) })
function attributed(thunk, code, subject) {
  let error
  try { thunk() } catch (e) { error = e }
  assert.ok(error, 'behavior expected=' + code + ' actual=NO_FAILURE')
  assert.equal(error.code, 'GENERATED_' + code, 'behavior expected=' + code + ' actual=' + error.code + ': ' + error.message)
  const issue = error.issues?.find(x => x.code === error.code)
  assert.ok(issue, 'expected structured attribution actual=' + error.message)
  assert.equal(issue.kind, 'generated'); assert.equal(issue.componentPath, 'components.tbl')
  if (subject) assert.match(issue.subject, subject)
  for (const key of ['expected', 'actual']) assert.ok(Object.hasOwn(issue, key) && (issue[key] === null || ['string', 'number', 'boolean'].includes(typeof issue[key])))
  assert.notEqual(issue.expected, issue.actual, 'the failing predicate must expose different actual/expected truth')
  return error
}
const rowJSON = (f, row) => parse(fs.readFileSync(path.join(f.args.evidenceDirectory, row.path)))
function changeProof(f, mutate) {
  const ref = f.args.runEvidence.verification.sourceProofs[0], proof = rowJSON(f, ref), raw = rowJSON(f, proof.raw)
  mutate(raw, proof)
  proof.raw = f.writeJSON(proof.raw.path, raw)
  f.writeJSON(ref.path, proof); f.rehashEvidence()
}
function changeReceipt(f, label, mutate) {
  const ref = f.args.runEvidence.reproduction.runs.find(x => x.label === label).receipt, receipt = rowJSON(f, ref), raw = rowJSON(f, receipt.raw)
  mutate(raw, receipt)
  receipt.raw = f.writeJSON(receipt.raw.path, raw)
  f.writeJSON(ref.path, receipt); f.rehashEvidence()
}
function changeTrace(f, mutate) {
  const r = f.args.runEvidence, t = rowJSON(f, r.verification.trace), raw = rowJSON(f, t.raw)
  mutate(t, raw)
  t.raw = f.writeJSON(t.raw.path, raw); Object.assign(r.verification.trace, f.writeJSON(r.verification.trace.path, t))
  r.verification.events = t.events.length; r.verification.fileLoads = t.events.filter(x => x.inputId !== null).length
  r.verification.verifiedFiles = new Set(t.events.filter(x => x.inputId !== null).map(x => x.inputId)).size
  for (const ref of r.verification.sourceProofs) {
    const p = rowJSON(f, ref), b = rowJSON(f, p.raw)
    b.traceIdentity = { bytes: t.raw.size, sha256: t.raw.sha256, eventCount: raw.events.length }
    p.raw = f.writeJSON(p.raw.path, b); f.writeJSON(ref.path, p)
  }
  for (const run of r.reproduction.runs) changeReceipt(f, run.label, b => { b.trace.bytes = t.raw.size; b.trace.sha256 = t.raw.sha256; b.trace.eventCount = t.events.length })
  f.rehashEvidence()
}
function corpus(f) {
  const r = f.args.runEvidence, t = rowJSON(f, r.verification.trace)
  const ref = row => ({ path: row.path, data: Buffer.from(f.files.get(row.path)) })
  return { declaration: clone({ inputs: r.inputs, packages: r.packages, associations: r.associations, adaptations: r.adaptations, execution: r.execution }),
    materialBytes: new Map([...f.files].map(([name, value]) => [name, Buffer.from(value)])),
    sourceBytes: new Map(r.inputs.map(x => [x.id, fs.readFileSync(path.join(f.args.roots[x.root], x.path))])),
    rawTrace: ref(t.raw), rawProofs: r.verification.sourceProofs.map(x => ref(rowJSON(f, x).raw)),
    rawReceipts: Object.fromEntries(r.reproduction.runs.map(x => [x.label, ref(rowJSON(f, x.receipt).raw)])),
    componentBytes: Buffer.from(f.args.componentBytes), runBytes: { A: Buffer.from(f.args.runBytes.A), B: Buffer.from(f.args.runBytes.B) }, verifierBytes: fs.readFileSync(MODULE) }
}
function probe(f, mode) {
  const request = path.join(f.root, 'review-request.json')
  fs.writeFileSync(request, JSON.stringify({ mode, directory: f.directory, args: { ...f.args, componentBytes: f.args.componentBytes.toString('base64'), runBytes: Object.fromEntries(['A', 'B'].map(k => [k, f.args.runBytes[k].toString('base64')])) } }))
  const result = cp.spawnSync(process.execPath, [PROBE, MODULE, request], { encoding: 'utf8', windowsHide: true, timeout: 30000 })
  assert.equal(result.error, undefined, 'child process must really execute: ' + result.error); assert.equal(result.signal, null)
  assert.equal(result.status, 1, 'public child expected exit1 actual=' + result.status + ': ' + result.stdout + result.stderr)
  const body = parse(Buffer.from(result.stdout.trim()))
  assert.ok(body.issues?.some(x => x.code === body.code && x.expected !== x.actual), 'child must expose attributed failure: ' + result.stdout)
  return body
}
// `f` is a captured clone: the snapshot directory is already in place; capture is setup here.
function publishTampered(f, mutate) {
  const r = f.args.runEvidence
  r.verification.state = 'REPRODUCED_DECLARED_INPUTS_VERIFIED'; r.verification.returnedSourceDisk = 'VERIFIED'
  mutate(r)
  f.refreshIdentities(); f.writeJSON(COMPANION, r)
  for (const [name, value] of f.files) {
    const file = path.join(f.directory, name)
    fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, value)
  }
}
function lockMutation(f, pkgName, change) {
  const r = f.args.runEvidence, selected = r.packages.find(x => x.name === pkgName), lock = rowJSON(f, selected.source.lockDocument)
  change(lock.packages[selected.source.lockKey])
  const ref = f.writeJSON(selected.source.lockDocument.path, lock)
  for (const input of f.inputs.filter(x => x.role === 'lock')) {
    input.snapshot = clone(ref); input.bytes = digest(f.files.get(ref.path)); fs.writeFileSync(path.join(f.args.roots[input.root], input.path), f.files.get(ref.path))
  }
  for (const pkg of r.packages) {
    const entry = lock.packages[pkg.source.lockKey]
    pkg.source.lockDocument = clone(ref); pkg.source.lockEntry = f.writeJSON(pkg.source.lockEntry.path, entry, true)
    pkg.source.resolved = entry.resolved; pkg.source.integrity = entry.integrity
  }
  f.refreshIdentities()
}

test('review baseline: complete actual fixture capture remains false-clearance and detached', () => {
  const f = create(), original = JSON.stringify(f.args.runEvidence), result = f.capture()
  assert.equal(JSON.stringify(f.args.runEvidence), original)
  assert.equal(result.companion.licensesComplete, false); assert.equal(result.companion.allInputsAudited, false)
  assert.equal(result.companion.semanticOriginalAudited, false); assert.equal(result.companion.verification.state, 'REPRODUCED_DECLARED_INPUTS_VERIFIED')
  assert.equal(fs.existsSync(path.join(f.directory, 'INCOMPLETE.txt')), false)
  assert.equal(generated.readGeneratedMaterials(f.directory, f.args.componentBytes).contents.size, result.contents.size)
})
test('I1 real raw optional fullOSAndNonmoduleReadClosureVerified:false is accepted without rewriting original bytes', () => {
  const f = create(); changeProof(f, raw => { raw.fullOSAndNonmoduleReadClosureVerified = false })
  const before = new Map([...f.files].map(([name, value]) => [name, Buffer.from(value)])), result = f.capture()
  for (const [name, value] of before) assert.ok(result.contents.get(name).equals(value), 'raw bytes preserved ' + name)
})
for (const value of [true, null, 'false']) test('I1 optional fullOS footer rejects non-false value ' + JSON.stringify(value), () => {
  const f = create(); changeProof(f, raw => { raw.fullOSAndNonmoduleReadClosureVerified = value })
  attributed(() => f.capture(), 'SCHEMA_UNSUPPORTED')
})
test('I1 unknown raw footer remains closed-schema rejected', () => {
  const f = create(); changeProof(f, raw => { raw.unknownClosureClaim = false })
  attributed(() => f.capture(), 'SCHEMA_UNSUPPORTED')
})
for (const reserved of [COMPANION, 'components.tbl', 'INCOMPLETE.txt']) test('I2/I4/M2 public source snapshot cannot declare reserved ' + reserved, () => {
  const f = captured(), input = f.inputs.find(x => x.id === 'native-glue'), old = input.snapshot.path, b = Buffer.from(f.files.get(old))
  publishTampered(f, () => { input.snapshot = fileRow(reserved, b); f.files.delete(old); if (reserved !== COMPANION) f.files.set(reserved, b) })
  fs.unlinkSync(path.join(f.directory, old))
  attributed(() => generated.readGeneratedMaterials(f.directory, f.args.componentBytes), reserved === 'INCOMPLETE.txt' ? 'SOURCE_VERIFICATION_PENDING' : 'PATH_INVALID')
  probe(f, 'read')
})
test('I4 undeclared pending marker rejects public reads with pending attribution', () => {
  const f = captured(); fs.writeFileSync(path.join(f.directory, 'INCOMPLETE.txt'), 'PENDING\n')
  attributed(() => generated.readGeneratedMaterials(f.directory, f.args.componentBytes), 'SOURCE_VERIFICATION_PENDING')
  probe(f, 'read')
})
for (const role of ['node-executable', 'compiler-executable', 'source-verifier', 'rust-driver', 'css-parser', 'table-encoder']) test('I3 same-byte shadow is not the actually declared/executed ' + role, () => {
  const f = create(), input = f.inputs.find(x => x.role === role), b = fs.readFileSync(path.join(f.args.roots[input.root], input.path))
  input.path = 'unexecuted/' + path.posix.basename(input.path)
  const file = path.join(f.args.roots[input.root], input.path); fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, b)
  f.refreshIdentities()
  attributed(() => f.capture(), 'SOURCE_VERIFICATION_PENDING')
  probe(f, 'capture')
})
test('I3 an explicit ordinary compiler directory relocation with the executed basename remains valid', () => {
  const f = create(), original = f.args.roots.compiler, relocated = path.join(f.root, 'relocated-compiler')
  fs.mkdirSync(relocated); fs.copyFileSync(path.join(original, 'crabpad-tools.exe'), path.join(relocated, 'crabpad-tools.exe'))
  f.args.roots.compiler = relocated; f.refreshIdentities()
  assert.equal(f.capture().companion.verification.state, 'REPRODUCED_DECLARED_INPUTS_VERIFIED')
})
test('I5 copy-boundary mutation of caller roots cannot hide producer disk drift', () => {
  const f = create(), original = f.args.roots.repo, replica = path.join(f.root, 'pristine-replica'), producer = f.inputs.find(x => x.id === 'producer')
  fs.cpSync(original, replica, { recursive: true })
  const write = fs.writeFileSync; let injected = false
  fs.writeFileSync = function(file, ...args) {
    const result = write.call(this, file, ...args)
    if (!injected && typeof file === 'string' && file.startsWith(f.directory + path.sep) && path.basename(file) !== 'INCOMPLETE.txt') {
      injected = true; write(path.join(original, producer.path), '// changed producer after independent first pass\n'); f.args.roots.repo = replica
    }
    return result
  }
  try { attributed(() => f.capture(), 'COPY_HASH_MISMATCH', /actual input|actual disk input/); assert.equal(injected, true) }
  finally { fs.writeFileSync = write }
  assert.equal(fs.existsSync(path.join(f.directory, 'INCOMPLETE.txt')), true)
})
test('I5 source root accessors are not plain immutable entry data', () => {
  const f = create(), original = f.args.roots.repo
  Object.defineProperty(f.args.roots, 'repo', { enumerable: true, configurable: true, get() { return original } })
  attributed(() => f.capture(), 'SCHEMA_UNSUPPORTED')
})
test('I6 observed source aliases cannot inflate distinct IDs or consume one raw row twice while leaving another unused', () => {
  const f = create(), original = f.inputs.find(x => x.id === 'css-render-helper'), alias = { ...clone(original), id: 'alias-import-helper' }
  f.inputs.push(alias); f.refreshIdentities()
  changeProof(f, raw => { raw.results[raw.results.length - 1].path = 'unobserved/extra-source.js' })
  attributed(() => f.capture(), 'SOURCE_VERIFICATION_PENDING', /observed|source|proof/)
  probe(f, 'capture')
})
test('I6 repeated actual loads with the same canonical input ID remain valid and distinct count stays bounded', () => {
  const f = create(), count = f.args.runEvidence.verification.verifiedFiles
  changeTrace(f, (t, raw) => {
    const index = t.events.findIndex(x => x.inputId === 'css-render-helper')
    t.events.push({ ...clone(t.events[index]), id: 'event-repeat-helper' }); raw.events.push(clone(raw.events[index]))
    raw.eventCount = raw.events.length; raw.attempted = raw.events.length
  })
  const result = f.capture()
  assert.equal(result.companion.verification.verifiedFiles, count); assert.equal(result.companion.verification.fileLoads, count + 1)
})
for (const key of ['TEMP', 'TMP', 'CRABPAD_UI_ROOT', 'CRABPAD_NAIVE_ROOT', 'CRABPAD_OUT_ROOT']) test('M4 known effective setting is mandatory: ' + key, () => {
  const f = create(); delete f.args.runEvidence.execution.settings[key]; f.refreshIdentities()
  attributed(() => f.capture(), 'REPRODUCIBILITY_MISMATCH')
})
for (const field of ['TEMP', 'TMP', 'uiRoot', 'naiveRoot']) test('M4 raw scalar is checked even when its corresponding declaration is absent: ' + field, () => {
  const f = create(), key = { TEMP: 'TEMP', TMP: 'TMP', uiRoot: 'CRABPAD_UI_ROOT', naiveRoot: 'CRABPAD_NAIVE_ROOT' }[field]
  delete f.args.runEvidence.execution.settings[key]; f.refreshIdentities()
  changeReceipt(f, 'A', raw => { if (field.endsWith('Root')) raw.explicitRoots[field] = null; else raw[field] = null })
  attributed(() => f.capture(), 'SCHEMA_UNSUPPORTED')
})
for (const absolute of ['C:/scratch/private/run-folder', '/scratch/private/run-folder']) test('M4 assigned raw absolute argv is not a stable declaration: ' + absolute, () => {
  const f = create(), argument = '--cache=' + absolute
  f.args.runEvidence.execution.argv.push(argument); f.refreshIdentities()
  for (const label of ['A', 'B']) changeReceipt(f, label, raw => { raw.args.push(argument) })
  attributed(() => f.capture(), 'PATH_INVALID')
})
const lockCases = [
  ['conflicting manifest and lock gitHead', 'css-render', entry => { entry.gitHead = 'a'.repeat(40) }],
  ['wrong optional lock entry name', 'naive-ui', entry => { entry.name = 'a-different-package' }],
  ['invalid selected integrity grammar', 'naive-ui', entry => { entry.integrity = 'not-an-sri-digest' }]
]
for (const [name, pkg, mutate] of lockCases) {
  test('capture and normalizer reject ' + name + ' after all declared hashes are recomputed', () => {
    const f = create()
    lockMutation(f, pkg, mutate)
    const input = corpus(f)
    attributed(() => f.capture(), 'MATERIAL_CONFLICT')
    attributed(() => normalizer.normalizeGeneratedComponentEvidence(input), 'MATERIAL_CONFLICT')
  })
}
for (const [algorithm, size] of [['sha256', 32], ['sha384', 48], ['sha512', 64]]) test('selected SRI retains existing accepted ' + algorithm + ' grammar, not an expanded authentication claim', () => {
  const f = create(); lockMutation(f, 'naive-ui', entry => { entry.integrity = algorithm + '-' + Buffer.alloc(size, 7).toString('base64') })
  assert.equal(normalizer.normalizeGeneratedComponentEvidence(corpus(f)).runEvidence.licensesComplete, false)
  assert.equal(f.capture().companion.licensesComplete, false)
})
test('M1 transport counts the companion: 4096 accepted, 4097 rejected before output', () => {
  const f = create()
  const proofs = f.args.runEvidence.verification.sourceProofs
  const original = rowJSON(f, proofs[0])
  const raw = f.writeJSON('raw/empty-proof.json', { ...rowJSON(f, original.raw), results: [], checked: 0, matched: 0 })
  const emptyProof = { ...original, raw, files: [] }
  const count = 4096 - f.files.size - 1
  assert.ok(count > 0 && proofs.length + count + 1 <= 4096)
  // Empty proofs change the transport count, not the derivation's observed source rows.
  // One guarded directory pass for the whole batch (the writeJSON guard, paid per directory).
  for (const row of f.writeManyJSON(Array.from({ length: count }, (_, i) => [`evidence/empty-${i}.json`, emptyProof]))) proofs.push(row)
  assert.equal(f.files.size + 1, 4096, 'accepted transport includes the companion')
  assert.equal(f.capture().contents.size, 4096, 'capture must accept the complete set at the limit')

  proofs.push(f.writeJSON(`evidence/empty-${count}.json`, emptyProof))
  assert.equal(f.files.size, 4096, 'overflow only occurs once the companion is counted')
  const outDir = path.join(f.root, 'overflow-snapshot')
  attributed(() => generated.captureGeneratedMaterials({ ...f.args, outDir }), 'INPUT_TOO_LARGE', /material|files/)
  assert.equal(fs.existsSync(outDir), false, 'overflow must be rejected before writing output')
})
function removeLink(link) {
  if (process.platform === 'win32') {
    const result = cp.spawnSync('cmd.exe', ['/d', '/c', 'rmdir', link], { encoding: 'utf8', windowsHide: true })
    assert.equal(result.error, undefined); assert.equal(result.signal, null); assert.equal(result.status, 0, result.stdout + result.stderr)
  } else fs.unlinkSync(link)
}
test('M3 fixture rejects junction ancestors before mkdir/mkdtemp can write through them', () => {
  const f = fresh(), destination = path.join(f.root, 'junction-target'), link = path.join(f.root, 'junction-base')
  fs.mkdirSync(destination); fs.symlinkSync(destination, link, process.platform === 'win32' ? 'junction' : 'dir')
  try { assert.throws(() => shared.createGeneratedMaterialFixture(path.join(link, 'would-be-created')), /ordinary|unlinked|junction|symbolic|link/i); assert.deepEqual(fs.readdirSync(destination), []) }
  finally { removeLink(link) }
})
test('M3 fixture writeJSON rejects a linked ancestor before its write occurs', () => {
  const f = fresh(), destination = path.join(f.root, 'write-target'), link = path.join(f.args.evidenceDirectory, 'linked-texts')
  fs.mkdirSync(destination); fs.symlinkSync(destination, link, process.platform === 'win32' ? 'junction' : 'dir')
  try { assert.throws(() => f.writeJSON('linked-texts/probe.json', { kind: 'negative' }), /ordinary|unlinked|junction|symbolic|link/i); assert.deepEqual(fs.readdirSync(destination), []) }
  finally { removeLink(link) }
})
// Same-family probes run against the pure boundary independently of the reader.
for (const role of ['node-executable', 'compiler-executable', 'source-verifier', 'rust-driver', 'css-parser', 'table-encoder']) test('family normalizer binds the actual executed/source location ' + role, () => {
  const f = create(), input = f.inputs.find(x => x.role === role), bytes = fs.readFileSync(path.join(f.args.roots[input.root], input.path))
  input.path = 'unexecuted/' + path.posix.basename(input.path)
  const file = path.join(f.args.roots[input.root], input.path); fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, bytes)
  f.refreshIdentities()
  attributed(() => normalizer.normalizeGeneratedComponentEvidence(corpus(f)), 'SOURCE_VERIFICATION_PENDING')
})
for (const key of ['CRABPAD_UI_ROOT', 'CRABPAD_NAIVE_ROOT', 'CRABPAD_OUT_ROOT', 'TEMP', 'TMP']) test('family normalizer requires raw effective declaration ' + key, () => {
  const f = create(); delete f.args.runEvidence.execution.settings[key]
  attributed(() => normalizer.normalizeGeneratedComponentEvidence(corpus(f)), 'REPRODUCIBILITY_MISMATCH')
})
for (const [key, field] of [['CRABPAD_UI_ROOT', 'uiRoot'], ['CRABPAD_NAIVE_ROOT', 'naiveRoot'], ['TEMP', 'TEMP'], ['TMP', 'TMP']]) test('family normalizer validates undeclared raw scalar ' + key, () => {
  const f = create(); delete f.args.runEvidence.execution.settings[key]; const p = corpus(f)
  for (const label of ['A', 'B']) {
    const ref = p.rawReceipts[label], raw = JSON.parse(ref.data.toString('utf8'))
    if (field === 'uiRoot' || field === 'naiveRoot') raw.explicitRoots[field] = 17
    else raw[field] = 17
    ref.data = Buffer.from(JSON.stringify(raw, null, 2) + String.fromCharCode(10))
  }
  attributed(() => normalizer.normalizeGeneratedComponentEvidence(p), 'SCHEMA_UNSUPPORTED')
})
for (const value of ['--cache=C:/scratch/run-20261116', '--cache=/scratch/run-20261116']) test('family normalizer rejects assigned absolute argv ' + value, () => {
  const f = create(); f.args.runEvidence.execution.argv.push(value); const p = corpus(f)
  for (const label of ['A', 'B']) { const ref = p.rawReceipts[label], raw = JSON.parse(ref.data.toString('utf8')); raw.args.push(value); ref.data = Buffer.from(JSON.stringify(raw, null, 2) + String.fromCharCode(10)) }
  attributed(() => normalizer.normalizeGeneratedComponentEvidence(p), 'PATH_INVALID')
})
for (const name of ['generated/components.v1.json', 'components.tbl', 'INCOMPLETE.txt']) test('family reserved normalizer rejects source material control name ' + name, () => {
  const f = create(), input = f.inputs.find(x => x.role === 'native-glue' && x.snapshot), old = input.snapshot.path
  const data = f.files.get(old); assert.ok(Buffer.isBuffer(data)); input.snapshot = { ...input.snapshot, path: name }
  f.files.delete(old); f.files.set(name, data)
  attributed(() => normalizer.normalizeGeneratedComponentEvidence(corpus(f)), 'PATH_INVALID', /material|snapshot|reserved/)
})
