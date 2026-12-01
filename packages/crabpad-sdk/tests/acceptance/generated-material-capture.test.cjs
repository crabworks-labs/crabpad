'use strict'
const { testTempRoot } = require('../helpers/project-temp.cjs')
const { ownedScratch } = require('../helpers/cargo-target.cjs')
// Fixture-only behavior probes. No extraction/Cargo, production capture or cleanup.
// Structure (2026-11-30 speed batch): one pristine corpus per file (before hook);
// every case deep-copies it — structuredClone declaration, Buffer.from re-wrapped
// byte maps and refs — before mutating, so the normalizer never sees another case's
// bytes. The prepare cases share one fake repository tree written once; the case
// that appends bytes to the repository owns a private fixture instead.
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync } = require('node:child_process')
const shared = require('../scaffold/helpers/generated-material-fixture.cjs')
const ROOT = require('../helpers/repository-root.cjs')
const BASE = ownedScratch(test, 'generated-material-capture-fixtures-')
const MODULE = path.join(ROOT, 'packages/crabpad-sdk/licenses/generated-materials.cjs')
const DRIVER = path.join(ROOT, 'packages/crabpad-sdk/crabpad/tools/materials/capture-generated-components.cjs')
const ORIGINAL_TARGET = process.env.CARGO_TARGET_DIR
process.env.CARGO_TARGET_DIR = testTempRoot(ROOT)
let driver = null
try { driver = require(DRIVER) } catch (e) { if (e.code !== 'MODULE_NOT_FOUND' || !e.message.includes(DRIVER)) throw e }
finally { if (ORIGINAL_TARGET === undefined) delete process.env.CARGO_TARGET_DIR; else process.env.CARGO_TARGET_DIR = ORIGINAL_TARGET }
function api() {
  assert.ok(driver, 'RED: capture normalizer implementation is not yet present')
  assert.equal(typeof driver.normalizeGeneratedComponentEvidence, 'function', 'pure normalizer API')
  assert.equal(typeof driver.prepareGeneratedComponentCapture, 'function', 'target-only preparation API')
  return driver
}
const dig = b => ({ size: b.length, sha256: crypto.createHash('sha256').update(b).digest('hex') })
const bytes = o => Buffer.from(JSON.stringify(o, null, 2) + '\n')
const readJSON = b => JSON.parse(b.toString('utf8'))
const copy = o => structuredClone(o)
function buildCorpus(f) {
  const r = f.args.runEvidence
  const ref = row => ({ path: row.path, data: Buffer.from(f.files.get(row.path)) })
  const t = readJSON(f.files.get(r.verification.trace.path))
  return {
    declaration: copy({ inputs: r.inputs, packages: r.packages, associations: r.associations, adaptations: r.adaptations, execution: r.execution }),
    materialBytes: new Map([...f.files].map(([k, v]) => [k, Buffer.from(v)])),
    sourceBytes: new Map(r.inputs.map(x => [x.id, fs.readFileSync(path.join(f.args.roots[x.root], ...x.path.split('/')))])),
    rawTrace: ref(t.raw), rawProofs: r.verification.sourceProofs.map(x => ref(readJSON(f.files.get(x.path)).raw)),
    rawReceipts: Object.fromEntries(r.reproduction.runs.map(x => [x.label, ref(readJSON(f.files.get(x.receipt.path)).raw)])),
    componentBytes: Buffer.from(f.args.componentBytes), runBytes: { A: Buffer.from(f.args.runBytes.A), B: Buffer.from(f.args.runBytes.B) },
    verifierBytes: fs.readFileSync(MODULE)
  }
}
// structuredClone turns Buffer into Uint8Array: every byte container is rebuilt with
// Buffer.from so the normalizer's Buffer.isBuffer guards see real Buffers.
function cloneCorpus(p) {
  const ref = x => ({ path: x.path, data: Buffer.from(x.data) })
  return {
    declaration: copy(p.declaration),
    materialBytes: new Map([...p.materialBytes].map(([k, v]) => [k, Buffer.from(v)])),
    sourceBytes: new Map([...p.sourceBytes].map(([k, v]) => [k, Buffer.from(v)])),
    rawTrace: ref(p.rawTrace), rawProofs: p.rawProofs.map(ref),
    rawReceipts: Object.fromEntries(Object.entries(p.rawReceipts).map(([k, x]) => [k, ref(x)])),
    componentBytes: Buffer.from(p.componentBytes), runBytes: { A: Buffer.from(p.runBytes.A), B: Buffer.from(p.runBytes.B) },
    verifierBytes: Buffer.from(p.verifierBytes)
  }
}
let PRISTINE = null
function corpus() { return { f: PRISTINE.f, p: cloneCorpus(PRISTINE.p) } }
function privateCorpus() {
  const f = shared.createGeneratedMaterialFixture(BASE), c = { f, p: buildCorpus(f) }
  writeRepository(c); return c
}
function mutation(ref, change) { const o = readJSON(ref.data); change(o); ref.data = bytes(o); return o }
function traceLinks(p) {
  const t = readJSON(p.rawTrace.data), d = dig(p.rawTrace.data)
  for (const x of p.rawProofs) mutation(x, o => { o.traceIdentity.bytes = d.size; o.traceIdentity.sha256 = d.sha256; o.traceIdentity.eventCount = t.events.length })
  for (const x of Object.values(p.rawReceipts)) mutation(x, o => { o.trace.bytes = d.size; o.trace.sha256 = d.sha256; o.trace.eventCount = t.events.length })
}
function rejects(p, code) {
  assert.throws(() => api().normalizeGeneratedComponentEvidence(p), e => {
    assert.match(e.code || '', code)
    assert.equal(e.issues?.[0]?.kind, 'generated')
    assert.equal(e.issues?.[0]?.componentPath, 'components.tbl')
    assert.deepEqual(Object.keys(e.issues[0]).sort(), ['actual', 'code', 'componentPath', 'expected', 'kind', 'subject'])
    return true
  })
}
function rehashMaterial(p, file, body) {
  p.materialBytes.set(file, body)
  const d = dig(body)
  for (const x of p.declaration.inputs) if (x.snapshot?.path === file) { x.snapshot = { path: file, ...d }; x.bytes = d; p.sourceBytes.set(x.id, body) }
  for (const x of p.declaration.packages) for (const key of ['manifest', 'lockDocument', 'lockEntry']) if (x.source[key].path === file) x.source[key] = { path: file, ...d }
  for (const x of p.declaration.associations) x.originals = x.originals.map(o => o.path === file ? { path: file, ...d } : o)
}
function normalize(p) { return api().normalizeGeneratedComponentEvidence(p) }
function normalizedTrace(result) { return readJSON(result.contents.get(result.runEvidence.verification.trace.path)) }
const FIXED_REFERENCES = [
  'Cargo.toml', 'Cargo.lock', 'backend/Cargo.toml', 'backend/build.rs', '.cargo/config.toml',
  'backend/crates/crabpad-tools/Cargo.toml', 'backend/crates/crabpad-tools/src/styles.rs', 'backend/crates/crabpad-tools/src/lib.rs',
  'backend/src/bin/crabpad-tools.rs', 'backend/crates/crabpad-stylec/Cargo.toml', 'backend/crates/crabpad-stylec/src/lib.rs',
  'backend/crates/crabpad-stylec/src/css.rs', 'backend/crates/crabpad-stylec/src/table.rs', 'backend/crates/crabpad-stylec/src/media.rs',
  'backend/crates/crabpad-runtime/src/vline/style.rs', 'backend/crates/crabpad-runtime/src/vline/animation.rs',
  'backend/crates/crabpad-runtime/src/vline/native-naive.tbl', 'packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs',
  'packages/crabpad-sdk/crabpad/tools/vue-nativec/tbl.mjs', 'packages/crabpad-sdk/crabpad/tools/vue-nativec/radio-decoration.mjs',
  'packages/crabpad-sdk/licenses/generated-materials.cjs', 'packages/crabpad-sdk/crabpad/tools/materials/capture-generated-components.cjs',
  'packages/crabpad-sdk/crabpad/tools/materials/trace-generated-modules.cjs', 'packages/crabpad-sdk/crabpad/tools/materials/check-generated-modules.cjs',
  'packages/crabpad-sdk/crabpad/tools/materials/collect-generated-components.cjs', 'ui/package-lock.json',
  'ui/node_modules/naive-ui/package.json', 'ui/node_modules/vueuc/package.json', 'ui/node_modules/css-render/package.json',
  'ui/node_modules/@css-render/plugin-bem/package.json', 'ui/node_modules/vueuc/es/binder/src/Follower.js',
  'ui/node_modules/naive-ui/LICENSE', 'ui/node_modules/vueuc/LICENSE', 'assets/licenses/css-render-0.15.14-LICENSE.txt'
]
// Fake repository tree the preparation reads: written once per fixture (shared tree for
// the pristine, private for the case that mutates it); `wx` + existence guard keeps it idempotent.
function writeRepository({ f, p }) {
  const repo = f.args.roots.repo
  const originalFor = name => { const pkg = p.declaration.packages.find(x => x.name === name), a = p.declaration.associations.find(x => x.packageId === pkg.id); return p.materialBytes.get(a.originals[0].path) }
  const add = (relative, b) => { const file = path.join(repo, ...relative.split('/')); fs.mkdirSync(path.dirname(file), { recursive: true }); if (!fs.existsSync(file)) fs.writeFileSync(file, b, { flag: 'wx' }) }
  add('ui/node_modules/naive-ui/LICENSE', originalFor('naive-ui')); add('ui/node_modules/vueuc/LICENSE', originalFor('vueuc'))
  add('assets/licenses/naive-ui-2.45.3-LICENSE.txt', originalFor('naive-ui')); add('assets/licenses/vueuc-0.4.66-LICENSE.txt', originalFor('vueuc')); add('assets/licenses/css-render-0.15.14-LICENSE.txt', originalFor('css-render'))
  add('backend/crates/crabpad-runtime/src/vline/native-naive.tbl', p.componentBytes)
  for (const x of FIXED_REFERENCES) add(x, Buffer.from('// fixture explicit declared input ' + x + '\n'))
}
function prepareCase({ privateRepository = false } = {}) {
  const c = privateRepository ? privateCorpus() : corpus(), f = c.f, p = c.p, repo = f.args.roots.repo
  const caseDirectory = fs.mkdtempSync(path.join(BASE, 'prepare-'))
  const cp = path.join(caseDirectory, 'checkpoint'), out = path.join(caseDirectory, 'prepared')
  fs.mkdirSync(cp)
  const put = (relative, body) => { const file = path.join(cp, ...relative.split('/')); fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, body, { flag: 'wx' }) }
  put('run-a/receipt.json', p.rawReceipts.A.data); put('run-b/receipt.json', p.rawReceipts.B.data)
  put('run-a/module-loads-v2.json', p.rawTrace.data); put('run-b/module-loads-v2.json', p.rawTrace.data)
  const rows = p.rawProofs.flatMap(x => readJSON(x.data).results), proofs = [], template = readJSON(p.rawProofs[0].data)
  for (let i = 0; i < 7; i++) {
    const results = rows.filter((_, n) => n % 7 === i), raw = { ...template, checked: results.length, matched: results.length, results }
    const body = bytes(raw), relative = 'resumed-module-disk-proof-' + String(i + 1).padStart(2, '0') + '.json'
    put(relative, body); proofs.push({ path: relative, expectedSha256: dig(body).sha256, observedSha256: dig(body).sha256, bytes: body.length, checked: results.length, matched: results.length, unchanged: true })
  }
  const t = readJSON(p.rawTrace.data), fileCount = t.events.filter(x => x.path !== null).length
  put('resumed-module-disk-verification.json', bytes({ schemaVersion: 1, status: 'PASS_ALL_OBSERVED_MODULE_RETURNED_SOURCES_MATCH_CURRENT_DISK', traceIdentity: { sha256: dig(p.rawTrace.data).sha256, bytes: p.rawTrace.data.length, lineCount: p.rawTrace.data.toString().split('\n').length }, runs: ['a', 'b'], sameRawTraceBytes: true, eventCountPerRun: t.events.length, observedFileLoadsPerRun: fileCount, uniqueFileSources: fileCount, checked: fileCount, matched: fileCount, builtinLoadsPerRun: t.events.length - fileCount, independentProofs: proofs, allOSAndNonmoduleReadClosureVerified: false, historicGenerationAuthenticated: false, legalClearanceClaimed: false }))
  put('resumed-input-pins-final.json', bytes({ schemaVersion: 1, checks: FIXED_REFERENCES.map(relative => { const b = fs.readFileSync(path.join(repo, ...relative.split('/'))); return { path: relative, expected: { bytes: b.length, sha256: dig(b).sha256 } } }) }))
  put('run-a/crates/crabpad-runtime/src/vline/native-naive.tbl', p.runBytes.A); put('run-b/crates/crabpad-runtime/src/vline/native-naive.tbl', p.runBytes.B)
  const nodeFile = path.join(f.args.roots.node, p.declaration.inputs.find(x => x.role === 'node-executable').path)
  const compilerFile = path.join(f.args.roots.compiler, p.declaration.inputs.find(x => x.role === 'compiler-executable').path)
  return { ...c, cp, out, options: { repositoryRoot: repo, checkpointDirectory: cp, nodeFile, nodeIdentity: dig(fs.readFileSync(nodeFile)), compilerFile, outputDirectory: out } }
}
// Root hooks run at registration under node:test; register after every declaration above.
test.before(() => {
  const f = shared.createGeneratedMaterialFixture(BASE)
  PRISTINE = { f, p: buildCorpus(f) }
  writeRepository(PRISTINE)
})

test('complete API exists before behavioral probes', () => { api() })
test('valid parsed evidence yields only UNVERIFIED draft and a bounded exact reference map', () => {
  api(); const { p } = corpus(), originals = Object.values(p.rawReceipts).map(x => Buffer.from(x.data)), r = normalize(p)
  assert.deepEqual(Object.keys(r).sort(), ['contents', 'runEvidence'])
  assert.equal(r.runEvidence.verification.state, 'UNVERIFIED'); assert.equal(r.runEvidence.verification.returnedSourceDisk, 'VERIFIED')
  assert.equal(r.runEvidence.scope, 'DECLARED_COMPONENT_PIPELINE'); assert.equal(r.runEvidence.allInputsAudited, false); assert.equal(r.runEvidence.semanticOriginalAudited, false)
  assert.equal(r.runEvidence.licensesComplete, false); assert.equal(r.runEvidence.packages.length, 4)
  assert.equal(r.runEvidence.inputsSha256, shared.inputIdentity(r.runEvidence)); assert.equal(r.runEvidence.derivationSha256, shared.derivationIdentity(r.runEvidence, readJSON(r.contents.get(r.runEvidence.verification.trace.path)), r.runEvidence.verification.sourceProofs.map(ref => readJSON(r.contents.get(ref.path)))))
  assert.ok(r.contents instanceof Map); assert.equal(r.contents.has('generated/components.v1.json'), false)
  for (const [name, b] of r.contents) { assert.ok(!path.isAbsolute(name)); assert.ok(b.length <= 1024 * 1024) }
  assert.ok([...r.contents.values()].reduce((n, b) => n + b.length, 0) <= 32 * 1024 * 1024)
  Object.values(p.rawReceipts).forEach((x, i) => { assert.ok(x.data.equals(originals[i])); assert.match(readJSON(x.data).trace.returnedSourceVsDiskVerification, /pending/i) })
})
test('source Buffers are cryptographically checked, not declared hash flags', () => { api(); const { p } = corpus(), x = p.declaration.inputs.find(x => x.role === 'producer'); p.sourceBytes.set(x.id, Buffer.concat([p.sourceBytes.get(x.id), Buffer.from('X')])); rejects(p, /SOURCE_IDENTITY_MISMATCH/) })
test('missing source Buffer cannot be replaced by green proof counters', () => { api(); const { p } = corpus(); p.sourceBytes.delete(p.declaration.inputs[0].id); rejects(p, /SOURCE_VERIFICATION_PENDING|INPUT_NOT_FOUND/) })
test('raw trace close facts override PASS-like receipt flags', () => { api(); const { p } = corpus(); mutation(p.rawTrace, x => { x.closedNormally = false }); traceLinks(p); rejects(p, /SOURCE_VERIFICATION_PENDING/) })
test('raw trace drops cannot normalize into zero drops', () => { api(); const { p } = corpus(); mutation(p.rawTrace, x => { x.dropped = 1; x.attempted = x.events.length + 1 }); traceLinks(p); rejects(p, /SOURCE_VERIFICATION_PENDING/) })
test('raw unknown schema keys are rejected even with rehashed links', () => { api(); const { p } = corpus(); mutation(p.rawTrace, x => { x.extra = true }); traceLinks(p); rejects(p, /SCHEMA_UNSUPPORTED/) })
test('duplicate raw JSON keys are not last-key-wins', () => { api(); const { p } = corpus(); p.rawTrace.data = Buffer.from(p.rawTrace.data.toString().replace('{', '{"schemaVersion":0,')); rejects(p, /SCHEMA_UNSUPPORTED/) })
test('omitted historical file format is a real null normalized format', () => { api(); const { p } = corpus(); const t = mutation(p.rawTrace, x => { delete x.events.find(e => e.path !== null).format }); traceLinks(p); const r = normalize(p), first = normalizedTrace(r).events.find(x => x.inputId !== null); assert.equal(first.format, null); assert.equal(normalizedTrace(r).events.length, t.events.length) })
test('builtin rows cannot invent returned source bytes', () => { api(); const { p } = corpus(); mutation(p.rawTrace, x => { x.events.find(e => e.path === null).sourceBytes = 1 }); traceLinks(p); rejects(p, /SOURCE_VERIFICATION_PENDING|SCHEMA_UNSUPPORTED/) })
test('missing declared fixed entry fails despite repaired aggregate counts', () => {
  api(); const { p } = corpus(), victim = p.declaration.inputs.find(x => x.role === 'style-module')
  mutation(p.rawTrace, x => { x.events = x.events.filter(e => !e.path?.replaceAll('\\', '/').endsWith('/' + victim.path)); x.eventCount = x.events.length; x.attempted = x.events.length }); traceLinks(p)
  for (const proof of p.rawProofs) mutation(proof, x => { x.results = x.results.filter(e => e.path !== victim.path); x.checked = x.results.length; x.matched = x.results.length })
  rejects(p, /SOURCE_VERIFICATION_PENDING/)
})
test('same expected/observed counters cannot mask wrong observed source identity', () => { api(); const { p } = corpus(); mutation(p.rawProofs[0], x => { x.results[0].observed.sha256 = 'f'.repeat(64) }); rejects(p, /SOURCE_IDENTITY_MISMATCH|SOURCE_VERIFICATION_PENDING/) })
test('raw exists false cannot become independently verified', () => { api(); const { p } = corpus(); mutation(p.rawProofs[0], x => { x.results[0].observed.exists = false }); rejects(p, /SOURCE_VERIFICATION_PENDING/) })
test('proof union needs every distinct actually observed file', () => { api(); const { p } = corpus(); mutation(p.rawProofs[0], x => { x.results.shift(); x.checked = x.results.length; x.matched = x.results.length }); rejects(p, /SOURCE_VERIFICATION_PENDING/) })
test('duplicate proof rows cannot inflate verifiedFiles', () => { api(); const { p } = corpus(); mutation(p.rawProofs[0], x => { x.results.push(copy(x.results[0])); x.checked = x.results.length; x.matched = x.results.length }); rejects(p, /SOURCE_VERIFICATION_PENDING|SCHEMA_UNSUPPORTED/) })
test('proof source trace identity is bound to actual raw bytes', () => { api(); const { p } = corpus(); mutation(p.rawProofs[0], x => { x.traceIdentity.sha256 = '0'.repeat(64) }); rejects(p, /SOURCE_VERIFICATION_PENDING|SOURCE_IDENTITY_MISMATCH/) })
test('A/B actual Buffer inequality overrides artifactMatchesInherited flags', () => { api(); const { p } = corpus(); p.runBytes.B = Buffer.concat([p.runBytes.B, Buffer.from('X')]); rejects(p, /REPRODUCIBILITY_MISMATCH/) })
test('nonzero raw generator exit cannot be hidden by status', () => { api(); const { p } = corpus(); mutation(p.rawReceipts.A, x => { x.exitCode = 1 }); rejects(p, /REPRODUCIBILITY_MISMATCH/) })
test('raw A/B ordered labels cannot be swapped', () => { api(); const { p } = corpus(); [p.rawReceipts.A, p.rawReceipts.B] = [p.rawReceipts.B, p.rawReceipts.A]; rejects(p, /REPRODUCIBILITY_MISMATCH/) })
test('raw compiler before/after mismatch fails without tool execution', () => { api(); const { p } = corpus(); mutation(p.rawReceipts.A, x => { x.compilerAfter.sha256 = 'a'.repeat(64) }); rejects(p, /REPRODUCIBILITY_MISMATCH/) })
test('ordered argv changes cannot disappear in canonical sorting', () => { api(); const { p } = corpus(); [p.declaration.execution.argv[0], p.declaration.execution.argv[1]] = [p.declaration.execution.argv[1], p.declaration.execution.argv[0]]; rejects(p, /REPRODUCIBILITY_MISMATCH/) })
test('effective explicit UI/Naive and output settings are checked from raw receipts', () => { api(); const { p } = corpus(); mutation(p.rawReceipts.B, x => { x.explicitRoots.naiveRoot += '/wrong' }); rejects(p, /REPRODUCIBILITY_MISMATCH/) })
test('raw log metadata cannot become a traversal fetch target', () => { api(); const { p } = corpus(); mutation(p.rawReceipts.A, x => { x.stdout.path = '../../packages/crabpad-sdk/export/create-scaffold.cjs' }); rejects(p, /PATH_INVALID/) })
test('time-only raw changes leave inputs and derivation identity unchanged', () => { api(); const { p } = corpus(), first = normalize(p); for (const ref of Object.values(p.rawReceipts)) mutation(ref, x => { x.started = '2099-01-01T00:00:00.000Z'; x.finished = '2099-01-01T00:00:01.000Z' }); const last = normalize(p); assert.equal(first.runEvidence.inputsSha256, last.runEvidence.inputsSha256); assert.equal(first.runEvidence.derivationSha256, last.runEvidence.derivationSha256); assert.notDeepEqual(first.runEvidence.reproduction.runs.map(x => x.receipt), last.runEvidence.reproduction.runs.map(x => x.receipt)) })
test('current verifier bytes change only separate verification/derivation, never old inputs', () => { api(); const { p } = corpus(), a = normalize(p); p.verifierBytes = Buffer.concat([p.verifierBytes, Buffer.from('\n// fixture verifier change\n')]); const b = normalize(p); assert.equal(a.runEvidence.inputsSha256, b.runEvidence.inputsSha256); assert.notEqual(a.runEvidence.derivationSha256, b.runEvidence.derivationSha256); assert.deepEqual(b.runEvidence.verification.verifier, dig(p.verifierBytes)); assert.deepEqual(a.runEvidence.inputs, b.runEvidence.inputs) })
test('same package/version with changed selected archive bytes fails identity', () => { api(); const { p } = corpus(), pkg = p.declaration.packages[0], file = pkg.source.lockDocument.path, lock = readJSON(p.materialBytes.get(file)); lock.packages[pkg.source.lockKey].resolved += '?different'; rehashMaterial(p, file, bytes(lock)); const selected = Buffer.from(shared.canonicalJSON(lock.packages[pkg.source.lockKey])); rehashMaterial(p, pkg.source.lockEntry.path, selected); pkg.source.resolved = lock.packages[pkg.source.lockKey].resolved; rejects(p, /MATERIAL_CONFLICT|SOURCE_IDENTITY_MISMATCH/) })
test('unrelated full-lock bytes do not inflate npm archive source identity', () => { api(); const { p } = corpus(), a = normalize(p), file = p.declaration.packages[0].source.lockDocument.path, lock = readJSON(p.materialBytes.get(file)); lock.packages['node_modules/unrelated-fixture'] = { version: '1.0.0' }; rehashMaterial(p, file, bytes(lock)); const b = normalize(p); assert.deepEqual(a.runEvidence.packages.map(x => x.sourceIdentitySha256), b.runEvidence.packages.map(x => x.sourceIdentitySha256)); assert.notEqual(a.runEvidence.inputsSha256, b.runEvidence.inputsSha256) })
test('full manifest identity is parsed, not just named FileRow', () => { api(); const { p } = corpus(), pkg = p.declaration.packages[0], o = readJSON(p.materialBytes.get(pkg.source.manifest.path)); o.version = '0.0.0'; rehashMaterial(p, pkg.source.manifest.path, bytes(o)); rejects(p, /MATERIAL_CONFLICT/) })
test('context dependencies are not automatically shipped data owners', () => { api(); const { p } = corpus(); const x = p.declaration.inputs.find(x => x.role === 'import-helper'); x.packageId = 'lodash-es'; rejects(p, /MATERIAL_CONFLICT/) })
test('Follower association stays comparison-only and GLUE refers existing producer', () => { api(); const { p } = corpus(), r = normalize(p), follower = r.runEvidence.inputs.find(x => x.role === 'follower-original'), producer = r.runEvidence.inputs.find(x => x.role === 'producer'); assert.ok(follower.path.endsWith('/Follower.js')); assert.ok(r.runEvidence.adaptations[0].nativeInputIds.includes(producer.id)); assert.equal(normalizedTrace(r).events.some(x => x.inputId === follower.id), false) })
test('complete originals are byte-verified and deduplicated only by their stream', () => { api(); const { p } = corpus(), r = normalize(p); assert.equal(new Set(r.runEvidence.associations.flatMap(x => x.originals.map(o => o.sha256))).size, 2); const original = p.declaration.associations[0].originals[0]; p.materialBytes.set(original.path, Buffer.from('MIT')); rejects(p, /ORIGINAL_HASH_MISMATCH|SOURCE_IDENTITY_MISMATCH/) })
test('source/path case collisions and dot/control/device paths fail', () => { api(); const { p } = corpus(), x = p.declaration.inputs[0], twin = { ...copy(x), id: 'case-twin', path: x.path.toUpperCase() }; p.declaration.inputs.push(twin); p.sourceBytes.set(twin.id, p.sourceBytes.get(x.id)); rejects(p, /PATH_INVALID/); const { p: bad } = corpus(); bad.declaration.inputs[0].path = '../CON/file'; rejects(bad, /PATH_INVALID/) })
test('full-size observed Node may hash under128MiB but is never1MiB portable material', () => { api(); const { p } = corpus(), node = p.declaration.inputs.find(x => x.role === 'node-executable'), large = Buffer.alloc(86989128, 90); node.bytes = dig(large); node.snapshot = null; p.sourceBytes.set(node.id, large); const r = normalize(p); assert.equal(r.runEvidence.inputs.find(x => x.id === node.id).bytes.size, 86989128); assert.equal(r.runEvidence.inputs.find(x => x.id === node.id).snapshot, null); assert.ok([...r.contents.values()].every(b => b.length <= 1024 * 1024)); const other = p.declaration.inputs.find(x => x.role === 'import-helper'); other.bytes = dig(large); p.sourceBytes.set(other.id, large); rejects(p, /INPUT_TOO_LARGE/) })
test('oversized failed trace archive is never a transported normalization input', () => { api(); const { p } = corpus(); p.rawTrace.data = Buffer.alloc(1024 * 1024 + 1, 32); rejects(p, /INPUT_TOO_LARGE/) })
test('non-scalar execution settings cannot hide in canonical JSON', () => { api(); const { p } = corpus(); p.declaration.execution.settings.nested = { bad: true }; rejects(p, /SCHEMA_UNSUPPORTED/) })
test('target-only preparation returns exact six fields, never calls capture or publishes companion', () => {
  api(); const c = prepareCase(), helper = require('../../../crabpad-sdk/licenses/generated-materials.cjs'), original = helper.captureGeneratedMaterials; let calls = 0
  helper.captureGeneratedMaterials = () => { calls++; throw Error('fixture: capture is forbidden in preparation') }
  try {
    const before = fs.readFileSync(path.join(c.cp, 'run-a/receipt.json')), r = api().prepareGeneratedComponentCapture(c.options)
    assert.deepEqual(Object.keys(r).sort(), ['componentBytes', 'evidenceDirectory', 'outDir', 'roots', 'runBytes', 'runEvidence'])
    assert.equal(r.runEvidence.verification.state, 'UNVERIFIED'); assert.equal(calls, 0); assert.equal(fs.existsSync(path.join(r.outDir, 'generated/components.v1.json')), false)
    assert.ok(r.componentBytes.equals(c.p.componentBytes)); assert.ok(r.runBytes.A.equals(r.runBytes.B)); assert.ok(fs.readFileSync(path.join(c.cp, 'run-a/receipt.json')).equals(before))
    assert.deepEqual(r.runEvidence.verification.verifier, dig(fs.readFileSync(MODULE)))
  } finally { helper.captureGeneratedMaterials = original }
})
test('existing output is untouched and cannot be canonical fallback', () => { api(); const c = prepareCase(); fs.mkdirSync(c.out); const sentinel = path.join(c.out, 'sentinel'); fs.writeFileSync(sentinel, 'unchanged', { flag: 'wx' }); assert.throws(() => api().prepareGeneratedComponentCapture(c.options), e => /COPY_FAILED|PATH_INVALID/.test(e.code)); assert.equal(fs.readFileSync(sentinel, 'utf8'), 'unchanged'); assert.deepEqual(fs.readdirSync(c.out), ['sentinel']); const c2 = prepareCase(); c2.options.outputDirectory = path.join(ROOT, 'assets/licenses'); assert.throws(() => api().prepareGeneratedComponentCapture(c2.options), e => /PATH_INVALID/.test(e.code)); assert.equal(fs.existsSync(c2.out), false) })
test('actual input mismatch prevents any preparation directory', () => { api(); const c = prepareCase({ privateRepository: true }), file = path.join(c.options.repositoryRoot, 'backend/crates/crabpad-tools/src/styles.rs'); fs.appendFileSync(file, 'changed'); assert.throws(() => api().prepareGeneratedComponentCapture(c.options), e => /SOURCE_IDENTITY_MISMATCH/.test(e.code)); assert.equal(fs.existsSync(c.out), false) })
test('explicit same-byte compiler relocation retains immutable recorded path', () => { api(); const c = prepareCase(), dir = path.join(path.dirname(c.cp), 'preserved'); fs.mkdirSync(dir); const old = c.options.compilerFile, relocated = path.join(dir, path.basename(old)); fs.copyFileSync(old, relocated, fs.constants.COPYFILE_EXCL); c.options.compilerFile = relocated; const r = api().prepareGeneratedComponentCapture(c.options); assert.equal(r.roots.compiler, dir); assert.equal(readJSON(fs.readFileSync(path.join(c.cp, 'run-a/receipt.json'))).args.at(-1), old); assert.equal(r.runEvidence.execution.argv.at(-1), '\$' + '{compiler}/' + path.basename(old)); fs.appendFileSync(relocated, 'wrong future tools'); const c2 = prepareCase(); c2.options.compilerFile = relocated; assert.throws(() => api().prepareGeneratedComponentCapture(c2.options), e => /REPRODUCIBILITY_MISMATCH|SOURCE_IDENTITY_MISMATCH/.test(e.code)); assert.equal(fs.existsSync(c2.out), false) })
test('explicit Node current identity mismatch never substitutes another file/version', () => { api(); const c = prepareCase(); c.options.nodeIdentity.sha256 = 'a'.repeat(64); assert.throws(() => api().prepareGeneratedComponentCapture(c.options), e => /SOURCE_IDENTITY_MISMATCH/.test(e.code)); assert.equal(fs.existsSync(c.out), false) })
test('linked source ancestors fail before reads/output (junction fixture only)', () => { api(); const c = prepareCase(), linked = path.join(path.dirname(c.cp), 'linked-repo'); fs.symlinkSync(c.options.repositoryRoot, linked, 'junction'); c.options.repositoryRoot = linked; assert.throws(() => api().prepareGeneratedComponentCapture(c.options), e => /PATH_INVALID/.test(e.code)); assert.equal(fs.existsSync(c.out), false) })
test('guarded new CLI without explicit output is no-write and never starts capture', () => { api(); const c = prepareCase(), r = spawnSync(process.execPath, [DRIVER, '--checkpoint', c.cp], { cwd: ROOT, encoding: 'utf8', timeout: 15000 }); assert.notEqual(r.status, 0); assert.match(r.stderr, /OUTPUT_REQUIRED|output/i); assert.equal(fs.existsSync(c.out), false) })
