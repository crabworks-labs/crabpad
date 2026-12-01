'use strict'
const { testTempRoot } = require('../helpers/project-temp.cjs')
// Independent RED tests: actual owned fixture bytes and public boundaries only.
// Never run the generator or alter production, installed data, or prior evidence.
// Structure (2026-11-30 speed batch): the file builds ONE pristine fixture in a
// `before` hook through the existing createGeneratedMaterialFixture + capture API.
// Every case clones it privately — cpSync of the owned bytes, structuredClone of the
// record, Buffer.from re-wrapped bytes, and the fixture writers rebound to the clone
// root — before applying its own mutation. No case sees another case's bytes or record.
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const cp = require('node:child_process')
const shared = require('../scaffold/helpers/generated-material-fixture.cjs')
const ROOT = require('../helpers/repository-root.cjs')
const generated = require(path.join(ROOT, 'packages/crabpad-sdk/licenses/generated-materials.cjs'))
const normalizer = require(path.join(ROOT, 'packages/crabpad-sdk/crabpad/tools/materials/capture-generated-components.cjs'))
const OWN = path.join(testTempRoot(ROOT), 'generated-material-followup-fixtures')
const BASE = path.join(OWN, 'fixtures')
const MODULE = path.join(ROOT, 'packages/crabpad-sdk/licenses/generated-materials.cjs')
const PROBE = path.join(__dirname, 'helpers/generated-material-probe.cjs')
const { COMPANION, digest, fileRow } = shared
const token = name => '$' + '{' + name + '}'
const parse = b => JSON.parse(b.toString('utf8'))
const clone = x => structuredClone(x)
const relative = p => path.relative(ROOT, p).split(path.sep).join('/')

function ownedWrite(file, bytes) {
  const resolved = path.resolve(file)
  assert.ok(resolved.startsWith(BASE + path.sep), 'fixture write must stay in the owned fixture directory')
  fs.mkdirSync(path.dirname(resolved), { recursive: true })
  let parent = path.dirname(resolved)
  while (parent !== BASE) {
    const stat = fs.lstatSync(parent)
    assert.ok(stat.isDirectory() && !stat.isSymbolicLink(), 'ordinary fixture parent ' + parent)
    parent = path.dirname(parent)
  }
  if (fs.existsSync(resolved)) {
    const stat = fs.lstatSync(resolved)
    assert.ok(stat.isFile() && !stat.isSymbolicLink() && stat.nlink === 1, 'ordinary owned fixture file ' + resolved)
    fs.readFileSync(resolved)
  }
  fs.writeFileSync(resolved, bytes)
}
function buildPristine() {
  const f = shared.createGeneratedMaterialFixture(BASE)
  Object.assign(f.args.runEvidence.execution.settings, {
    TEMP: token('output') + '/.tmp/te', TMP: token('output') + '/.tmp/te', CRABPAD_OUT_ROOT: token('output')
  })
  f.refreshIdentities()
  return f
}
// One pristine fixture per file (before hook); every case clones it privately through the
// shared helper (fresh mkdtemp root, cpSync of the live roots + evidence, structuredClone of
// the record, Buffer.from re-packs, and the helper's own writers rebound to the clone root).
let PRISTINE = null
function create() {
  const f = shared.cloneGeneratedMaterialFixture(PRISTINE, BASE)
  // The copied raw/evidence JSON still embeds the pristine root path; one refresh through
  // the helper's own closure re-embeds this clone's root exactly as a fresh fixture would.
  f.refreshIdentities()
  return f
}
test.before(() => { PRISTINE = { fixture: buildPristine() } })
test.after(() => {
  assert.ok(BASE.startsWith(testTempRoot(ROOT) + path.sep), 'owned fixture root before cleanup')
  fs.rmSync(BASE, { recursive: true, force: true })
})
const rowJSON = (f, row) => parse(fs.readFileSync(path.join(f.args.evidenceDirectory, row.path)))
function changeReceipt(f, label, mutate) {
  const ref = f.args.runEvidence.reproduction.runs.find(x => x.label === label).receipt
  const receipt = rowJSON(f, ref), raw = rowJSON(f, receipt.raw)
  mutate(raw, receipt)
  receipt.raw = f.writeJSON(receipt.raw.path, raw)
  f.writeJSON(ref.path, receipt)
  f.rehashEvidence()
}
function corpus(f) {
  const r = f.args.runEvidence, trace = rowJSON(f, r.verification.trace)
  const ref = row => ({ path: row.path, data: Buffer.from(f.files.get(row.path)) })
  return {
    declaration: clone({ inputs: r.inputs, packages: r.packages, associations: r.associations, adaptations: r.adaptations, execution: r.execution }),
    materialBytes: new Map([...f.files].map(([name, value]) => [name, Buffer.from(value)])),
    sourceBytes: new Map(r.inputs.map(x => [x.id, fs.readFileSync(path.join(f.args.roots[x.root], x.path))])),
    rawTrace: ref(trace.raw), rawProofs: r.verification.sourceProofs.map(x => ref(rowJSON(f, x).raw)),
    rawReceipts: Object.fromEntries(r.reproduction.runs.map(x => [x.label, ref(rowJSON(f, x.receipt).raw)])),
    componentBytes: Buffer.from(f.args.componentBytes),
    runBytes: { A: Buffer.from(f.args.runBytes.A), B: Buffer.from(f.args.runBytes.B) }, verifierBytes: fs.readFileSync(MODULE)
  }
}
function summary(result) {
  const r = result.companion || result.runEvidence
  return { files: result.contents.size, state: r.verification.state, licensesComplete: r.licensesComplete,
    allInputsAudited: r.allInputsAudited, semanticOriginalAudited: r.semanticOriginalAudited }
}
function logObservation(f, boundary, expectedCode, actual) {
  console.log('FOLLOWUP_OBSERVATION ' + JSON.stringify({ fixture: relative(f.root), boundary,
    expectedCode, trigger: f.followup || null, ...actual }))
}
function assertAttribution(error, code, subject) {
  assert.ok(error, 'behavior expected=GENERATED_' + code + ' actual=NO_FAILURE')
  assert.equal(error.code, 'GENERATED_' + code, 'behavior expected=GENERATED_' + code + ' actual=' + error.code + ': ' + error.message)
  const issue = error.issues?.find(x => x.code === error.code)
  assert.ok(issue, 'structured attributed failure required: ' + error.message)
  assert.equal(issue.kind, 'generated'); assert.equal(issue.componentPath, 'components.tbl')
  if (subject) assert.match(issue.subject, subject)
  for (const key of ['expected', 'actual']) assert.ok(Object.hasOwn(issue, key) && (issue[key] === null || ['string', 'number', 'boolean'].includes(typeof issue[key])))
  assert.notEqual(issue.expected, issue.actual, 'failure predicate must expose unequal actual/expected truth')
}
function attributed(f, boundary, code, thunk, subject) {
  let error, result
  try { result = thunk() } catch (e) { error = e }
  logObservation(f, boundary, 'GENERATED_' + code, error
    ? { actualCode: error.code, issues: error.issues, message: error.message }
    : { actualCode: 'NO_FAILURE', result: summary(result) })
  assertAttribution(error, code, subject)
}
function accepted(f, boundary, thunk, state) {
  const result = thunk(), actual = summary(result)
  logObservation(f, boundary, 'NO_FAILURE', { actualCode: 'NO_FAILURE', result: actual })
  assert.equal(actual.state, state)
  assert.equal(actual.licensesComplete, false); assert.equal(actual.allInputsAudited, false); assert.equal(actual.semanticOriginalAudited, false)
  return result
}
function probe(f, mode) {
  const request = path.join(f.root, mode + '-probe.request.json')
  const args = { ...f.args, outDir: path.join(f.root, 'child-snapshot'), componentBytes: f.args.componentBytes.toString('base64'),
    runBytes: Object.fromEntries(['A', 'B'].map(k => [k, f.args.runBytes[k].toString('base64')])) }
  ownedWrite(request, JSON.stringify({ mode, directory: f.directory, args }))
  const result = cp.spawnSync(process.execPath, [PROBE, MODULE, request], { encoding: 'utf8', windowsHide: true, timeout: 30000, maxBuffer: 4 * 1024 * 1024 })
  ownedWrite(path.join(f.root, mode + '-probe.stdout.log'), result.stdout || '')
  ownedWrite(path.join(f.root, mode + '-probe.stderr.log'), result.stderr || '')
  let body
  try { body = JSON.parse((result.stdout || '').trim()) } catch (e) { body = { invalidOutput: e.message } }
  return { result, body }
}
function assertProbe(f, mode, code, subject) {
  const { result, body } = probe(f, mode)
  logObservation(f, 'child-' + mode, code ? 'GENERATED_' + code : 'NO_FAILURE', {
    actualCode: body.code || (body.ok ? 'NO_FAILURE' : 'INVALID_CHILD_OUTPUT'), exitCode: result.status,
    signal: result.signal, spawnError: result.error?.message || null, issues: body.issues, result: body.ok ? body : undefined,
    stdoutLog: relative(path.join(f.root, mode + '-probe.stdout.log')), stderrLog: relative(path.join(f.root, mode + '-probe.stderr.log'))
  })
  assert.equal(result.error, undefined, 'child must really execute: ' + result.error)
  assert.equal(result.signal, null)
  assert.equal(result.status, code ? 1 : 0, 'public child expected exit' + (code ? 1 : 0) + ' actual=' + result.status + ': ' + result.stdout + result.stderr)
  if (code) assertAttribution(body, code, subject)
  else {
    assert.equal(body.ok, true); assert.equal(body.state, 'REPRODUCED_DECLARED_INPUTS_VERIFIED')
    assert.equal(body.licensesComplete, false); assert.equal(body.allInputsAudited, false); assert.equal(body.semanticOriginalAudited, false)
  }
}
function relocateCompiler(f) {
  const input = f.inputs.find(x => x.role === 'compiler-executable')
  const original = path.join(f.args.roots[input.root], input.path), relocated = path.join(f.root, 'relocated-compiler')
  const bytes = fs.readFileSync(original)
  ownedWrite(path.join(relocated, input.path), bytes)
  f.args.roots.compiler = relocated
  f.refreshIdentities()
  f.followup = { family: 'positive-relocation', input: input.id, bytes: digest(bytes), root: relative(relocated), basename: path.basename(input.path) }
}
function duplicateTools(f) {
  const r = f.args.runEvidence, input = f.inputs.find(x => x.role === 'compiler-executable')
  const bytes = fs.readFileSync(path.join(f.args.roots[input.root], input.path))
  const shadowRelative = 'unlisted-compiler/crabpad-tools.exe', shadow = path.join(f.args.roots.repo, shadowRelative)
  ownedWrite(shadow, bytes)
  assert.deepEqual(digest(fs.readFileSync(shadow)), input.bytes)
  assert.equal(r.inputs.some(x => x.root === 'repo' && x.path === shadowRelative), false, 'shadow remains undeclared')
  r.execution.argv.push('--tools', token('repo') + '/' + shadowRelative)
  f.refreshIdentities()
  for (const label of ['A', 'B']) changeReceipt(f, label, raw => {
    raw.args.push('--tools', shadow)
    assert.deepEqual({ size: raw.compilerBefore.bytes, sha256: raw.compilerBefore.sha256 }, digest(bytes))
    assert.deepEqual(raw.compilerBefore, raw.compilerAfter)
  })
  f.followup = { family: 'duplicate-tools', shadow: relative(shadow), shadowDeclared: false, shadowBytes: digest(fs.readFileSync(shadow)),
    declaredCompilerBytes: input.bytes, argv: clone(r.execution.argv), rawArgs: Object.fromEntries(r.reproduction.runs.map(run => [run.label, rowJSON(f, rowJSON(f, run.receipt).raw).args])) }
}
function aliasSnapshot(f, alias) {
  const input = f.inputs.find(x => x.id === 'native-glue'), old = input.snapshot.path
  const bytes = Buffer.from(f.files.get(old)), canonical = [COMPANION, 'components.tbl', 'INCOMPLETE.txt'].find(x => x.toLowerCase() === alias.toLowerCase())
  assert.ok(canonical && canonical !== alias, 'case alias of one reserved control name')
  input.snapshot = fileRow(alias, bytes)
  f.files.delete(old); f.files.set(alias, bytes)
  ownedWrite(path.join(f.args.evidenceDirectory, alias), bytes)
  fs.readFileSync(path.join(f.args.evidenceDirectory, old)); fs.unlinkSync(path.join(f.args.evidenceDirectory, old))
  f.refreshIdentities(); f.rehashEvidence()
  const aliasStat = fs.statSync(path.join(f.args.evidenceDirectory, alias))
  let canonicalStat = null
  try { canonicalStat = fs.statSync(path.join(f.args.evidenceDirectory, canonical)) } catch (e) { if (e.code !== 'ENOENT') throw e }
  const samePhysical = canonicalStat !== null && aliasStat.dev === canonicalStat.dev && aliasStat.ino === canonicalStat.ino
  if (process.platform === 'win32') assert.equal(samePhysical, true, 'Windows reserved spelling and case alias must resolve to the same real file')
  f.followup = { family: 'reserved-case-alias', alias, canonical, sourceSnapshotBytes: digest(bytes), actualAliasBytes: digest(fs.readFileSync(path.join(f.args.evidenceDirectory, alias))),
    platform: process.platform, samePhysicalReservedFile: samePhysical, aliasFile: relative(path.join(f.args.evidenceDirectory, alias)) }
}
function publishForRead(f) {
  // A synthetic but fully rehashed public record. No clearance/source audit claim is added.
  const r = f.args.runEvidence
  r.verification.state = 'REPRODUCED_DECLARED_INPUTS_VERIFIED'; r.verification.returnedSourceDisk = 'VERIFIED'
  f.refreshIdentities(); f.rehashEvidence()
  fs.mkdirSync(f.directory)
  for (const [name, bytes] of f.files) ownedWrite(path.join(f.directory, name), bytes)
  ownedWrite(path.join(f.directory, COMPANION), Buffer.from(JSON.stringify(r, null, 2) + '\n'))
  const alias = f.followup.alias
  f.followup.publication = { directory: relative(f.directory), aliasBytesAfterCompanion: digest(fs.readFileSync(path.join(f.directory, alias))),
    companionBytes: digest(fs.readFileSync(path.join(f.directory, COMPANION))),
    note: alias.toLowerCase() === COMPANION ? 'Windows companion collision is unavoidable; record the existing path gate, not an accepted bypass' : 'ordinary source bytes and companion coexist' }
}
function missingUI(f) {
  delete f.args.runEvidence.execution.settings.CRABPAD_UI_ROOT
  f.refreshIdentities()
  f.followup = { family: 'single-missing-setting', missing: 'CRABPAD_UI_ROOT' }
}
function badTMP(f) {
  for (const label of ['A', 'B']) changeReceipt(f, label, raw => { raw.TMP = null })
  f.followup = { family: 'single-bad-raw', rawTMP: { A: null, B: null } }
}
function mixedScalar(f) {
  missingUI(f); badTMP(f)
  f.followup = { family: 'known-raw-scalar-precedence', missing: 'CRABPAD_UI_ROOT', rawTMP: { A: null, B: null },
    hasUISetting: Object.hasOwn(f.args.runEvidence.execution.settings, 'CRABPAD_UI_ROOT') }
}

for (const boundary of ['capture', 'normalizer', 'child-capture']) {
  test('followup positive: single --tools remains accepted at ' + boundary, () => {
    const f = create(); f.followup = { family: 'positive-single-tools', toolsCount: f.args.runEvidence.execution.argv.filter(x => x === '--tools').length }
    assert.equal(f.followup.toolsCount, 1)
    if (boundary === 'capture') {
      const result = accepted(f, boundary, () => f.capture(), 'REPRODUCED_DECLARED_INPUTS_VERIFIED')
      assert.equal(generated.readGeneratedMaterials(f.directory, f.args.componentBytes).contents.size, result.contents.size)
    } else if (boundary === 'normalizer') accepted(f, boundary, () => normalizer.normalizeGeneratedComponentEvidence(corpus(f)), 'UNVERIFIED')
    else assertProbe(f, 'capture', null)
  })
  test('followup positive: explicit same-basename compiler relocation remains accepted at ' + boundary, () => {
    const f = create(); relocateCompiler(f)
    if (boundary === 'capture') accepted(f, boundary, () => f.capture(), 'REPRODUCED_DECLARED_INPUTS_VERIFIED')
    else if (boundary === 'normalizer') accepted(f, boundary, () => normalizer.normalizeGeneratedComponentEvidence(corpus(f)), 'UNVERIFIED')
    else assertProbe(f, 'capture', null)
  })
  test('F1 duplicate --tools with a same-byte undeclared last compiler must fail SOURCE_VERIFICATION_PENDING at ' + boundary, () => {
    const f = create(); duplicateTools(f)
    if (boundary === 'capture') attributed(f, boundary, 'SOURCE_VERIFICATION_PENDING', () => f.capture(), /compiler|tools|executed/)
    else if (boundary === 'normalizer') attributed(f, boundary, 'SOURCE_VERIFICATION_PENDING', () => normalizer.normalizeGeneratedComponentEvidence(corpus(f)), /compiler|tools|executed/)
    else assertProbe(f, 'capture', 'SOURCE_VERIFICATION_PENDING', /compiler|tools|executed/)
  })
}
for (const alias of ['Components.tbl', 'Generated/components.v1.json', 'Incomplete.txt']) {
  test('F2 reserved case alias ' + alias + ' must fail folded PATH_INVALID at capture', () => {
    const f = create(); aliasSnapshot(f, alias)
    attributed(f, 'capture', 'PATH_INVALID', () => f.capture(), /reserved|snapshot|material|case/)
  })
  test('F2 reserved case alias ' + alias + ' must fail folded PATH_INVALID at pure normalizer', () => {
    const f = create(); aliasSnapshot(f, alias)
    attributed(f, 'normalizer', 'PATH_INVALID', () => normalizer.normalizeGeneratedComponentEvidence(corpus(f)), /reserved|snapshot|material|case/)
  })
  test('F2 reserved case alias ' + alias + ' must fail PATH_INVALID in a real public reader child (preserve earlier gate attribution)', () => {
    const f = create(); aliasSnapshot(f, alias); publishForRead(f)
    assertProbe(f, 'read', 'PATH_INVALID', /reserved|snapshot|material|case/)
  })
}
for (const boundary of ['capture', 'normalizer']) {
  const validate = f => boundary === 'capture' ? f.capture() : normalizer.normalizeGeneratedComponentEvidence(corpus(f))
  test('followup scalar control: missing UI setting alone keeps REPRODUCIBILITY_MISMATCH at ' + boundary, () => {
    const f = create(); missingUI(f)
    attributed(f, boundary, 'REPRODUCIBILITY_MISMATCH', () => validate(f), /CRABPAD_UI_ROOT/)
  })
  test('followup scalar control: bad raw TMP alone keeps SCHEMA_UNSUPPORTED at ' + boundary, () => {
    const f = create(); badTMP(f)
    attributed(f, boundary, 'SCHEMA_UNSUPPORTED', () => validate(f), /TMP/)
  })
  test('F3 all known raw scalars must validate before missing UI setting: TMP=null must win SCHEMA_UNSUPPORTED at ' + boundary, () => {
    const f = create(); mixedScalar(f)
    attributed(f, boundary, 'SCHEMA_UNSUPPORTED', () => validate(f), /TMP/)
  })
}

test('F3 mixed missing UI + raw TMP=null must fail SCHEMA_UNSUPPORTED in a real capture child', () => {
  const f = create(); mixedScalar(f)
  assertProbe(f, 'capture', 'SCHEMA_UNSUPPORTED', /TMP/)
})
