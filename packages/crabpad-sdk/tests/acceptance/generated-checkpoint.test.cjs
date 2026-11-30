'use strict'
const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { pathToFileURL } = require('node:url')
const fixture = require('./helpers/generated-checkpoint-fixture.cjs')

// VM cases use declared fixture bytes, never promotion or acceptance evidence.
function run(f, settings = {}, name = 'generated-components-fixture') {
  return f.collector(settings).collectCheckpoint({ name })
}
function traceCase(t) {
  const directory = testTempRoot(fixture.REPO)
  fs.mkdirSync(directory, { recursive: true })
  const root = fs.mkdtempSync(path.join(directory, 'generated-trace-'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  const sink = path.join(root, 'observed.json')
  let hooks, close
  const source = fs.readFileSync(path.join(fixture.REPO, 'packages/crabpad-sdk/crabpad/tools/materials/trace-generated-modules.cjs'), 'utf8')
  function load(selected = sink, support = true) {
    vm.runInNewContext(source, {
      require: name => name === 'node:module' ? { registerHooks: support ? value => { hooks = value } : undefined } : require(name),
      __dirname: path.join(fixture.REPO, 'packages/crabpad-sdk/crabpad/tools/materials'), Buffer,
      process: { env: { CARGO_TARGET_DIR: root, CRABPAD_LOAD_V2_SINK: selected }, version: 'fixture-version', execPath: 'fixture-not-executable',
        cwd: () => fixture.REPO, on: (event, callback) => { assert.equal(event, 'exit'); close = callback } },
    }, { filename: 'trace-generated-modules.cjs' })
  }
  return { root, sink, load, hook: () => hooks, close: code => close(code) }
}

test('actual returned-source observer hashes nextLoad bytes rather than rereading disk', t => {
  const f = traceCase(t)
  const file = path.join(f.root, 'module.cjs')
  fixture.put(file, 'different disk bytes\n')
  f.load()
  const returned = { format: 'module', source: 'returned source bytes\n' }
  assert.equal(f.hook().load(pathToFileURL(file).href, {}, () => returned), returned)
  const builtin = { format: 'builtin', source: 'not covered bootstrap data' }
  assert.equal(f.hook().load('node:fs', {}, () => builtin), builtin)
  f.close(0)
  const trace = JSON.parse(fs.readFileSync(f.sink, 'utf8'))
  assert.equal(trace.events[0].sourceSha256, fixture.identity(Buffer.from(returned.source)).sha256)
  assert.notEqual(trace.events[0].sourceSha256, fixture.identity(fs.readFileSync(file)).sha256)
  assert.equal(trace.events[1].sourceSha256, null)
  assert.equal(trace.coverage.OSAndNonmoduleReads, 'unverified')
  assert.equal(trace.coverage.fsObservers, false)
  assert.throws(() => f.close(0), /EEXIST/)
})
test('source observer records drops and nonzero exits instead of a closed-green claim', t => {
  const f = traceCase(t)
  f.load()
  for (let index = 0; index < 65537; index++) f.hook().load('node:fs', {}, () => ({ format: 'builtin', source: null }))
  f.close(7)
  const trace = JSON.parse(fs.readFileSync(f.sink, 'utf8'))
  assert.equal(trace.eventCount, 65536)
  assert.equal(trace.attempted, 65537)
  assert.equal(trace.dropped, 1)
  assert.equal(trace.exitCode, 7)
  assert.throws(() => require('../../../crabpad-sdk/crabpad/tools/materials/check-generated-modules.cjs').inspectTrace(Buffer.from(JSON.stringify(trace)), fixture.REPO, []),
    /raw trace bytes/)
})
test('source observer records a nonzero exit in a bounded trace that cannot pass close validation', t => {
  const f = traceCase(t)
  f.load()
  f.hook().load('node:fs', {}, () => ({ format: 'builtin', source: null }))
  f.close(7)
  assert.throws(() => require('../../../crabpad-sdk/crabpad/tools/materials/check-generated-modules.cjs').inspectTrace(fs.readFileSync(f.sink), fixture.REPO, []),
    /normal trace close/)
})
test('source observer refuses unavailable hooks and unsafe or already existing sinks', t => {
  const f = traceCase(t)
  assert.throws(() => f.load(undefined, false), /registerHooks unavailable/)
  assert.throws(() => f.load('relative.json'), /Missing absolute/)
  assert.throws(() => f.load(path.join(fixture.REPO, 'unsafe.json')), /new below target/)
  fixture.put(f.sink, 'existing sentinel')
  assert.throws(() => f.load(), /new below target/)
  assert.equal(fs.readFileSync(f.sink, 'utf8'), 'existing sentinel')
})

test('module proof accepts actual complete fixture sources and keeps broader claims false', t => {
  const f = fixture.create(t)
  const bytes = fixture.encoded(f.trace())
  const result = f.proof.inspectTrace(bytes, f.root, f.modules)
  assert.equal(result.sources.size, f.modules.length)
  assert.equal(result.builtinLoads, 1)
  for (const [file, expected] of result.sources) assert.equal(f.proof.compareSource(f.root, file, expected).match, true)
})
for (const [name, mutate, pattern] of [
  ['uncovered source', value => { value.events[0].fileSourceCovered = false }, /actual returned source/],
  ['builtin with data', value => { value.events.at(-1).sourceBytes = 1 }, /builtin source boundary/],
  ['missing required module', value => { value.events.shift(); value.eventCount--; value.attempted-- }, /required actual module loads/],
  ['dropped events', value => { value.dropped = 1 }, /normal trace close/],
  ['incomplete close', value => { value.closedNormally = false }, /normal trace close/],
  ['count drift', value => { value.eventCount++ }, /trace event count/],
  ['malformed URL', value => { value.events[0].url = 'node:fs' }, /observed module URL/],
  ['file outside repository', value => { value.events[0].path = path.parse(value.repo).root }, /observed module root/],
  ['repeated inconsistent bytes', value => { const row = { ...value.events[0], sourceBytes: 1 }; value.events.push(row); value.eventCount++; value.attempted++ }, /repeated returned source/],
]) test(`module proof rejects ${name} with its own attribution`, t => {
  const f = fixture.create(t), value = f.trace()
  mutate(value)
  assert.throws(() => f.proof.inspectTrace(fixture.encoded(value), f.root, f.modules), pattern)
})
test('module proof refuses duplicate JSON keys and malformed UTF-8 before accepting a trace', t => {
  const f = fixture.create(t), raw = fixture.encoded(f.trace()).toString('utf8')
  const duplicate = raw.replace('"dropped": 0', '"dropped": 1, "dropped": 0')
  assert.throws(() => f.proof.inspectTrace(Buffer.from(duplicate), f.root, f.modules), /duplicate key/)
  const invalid = Buffer.concat([Buffer.from(raw.slice(0, -1)), Buffer.from([255]), Buffer.from('\n')])
  assert.throws(() => f.proof.inspectTrace(invalid, f.root, f.modules), /UTF-8|JSON/)
})
test('relative module paths cannot escape and linked sources are not ordinary source proof', t => {
  const f = fixture.create(t), expected = fixture.identity(Buffer.from('unrelated'))
  assert.throws(() => f.proof.compareSource(f.root, '../outside.cjs', expected), /relative module path/)
  const source = path.join(f.root, f.modules[0]), alias = path.join(f.root, 'inputs/linked.cjs')
  fs.linkSync(source, alias)
  assert.throws(() => f.proof.compareSource(f.root, f.modules[0], expected), /ordinary leaf/)
})
test('external selected target keeps proof input metadata traversal-free', t => {
  const f = fixture.create(t, { externalTarget: true })
  const result = f.collector().collectCheckpoint({ name: 'generated-components-external-target' })
  const proof = JSON.parse(fs.readFileSync(path.join(result.checkpoint, 'resumed-module-disk-proof-01.json'), 'utf8'))
  assert.equal(proof.input.path, 'resumed-observed-module-inputs-01.json')
  assert.equal(path.isAbsolute(proof.input.path), false)
  assert.equal(proof.input.path.split(/[\\/]/).includes('..'), false)
  const receipt = JSON.parse(fs.readFileSync(path.join(result.checkpoint, 'run-a/receipt.json'), 'utf8'))
  assert.equal(receipt.trace.path, 'run-a/module-loads-v2.json')
  for (const row of [receipt.stdout, receipt.stderr, receipt.artifact, receipt.diagnostic]) {
    if (!row) continue
    assert.equal(path.isAbsolute(row.path), false)
    assert.equal(row.path.split(/[\\/]/).includes('..'), false)
  }
  const aggregate = JSON.parse(fs.readFileSync(path.join(result.checkpoint, 'resumed-module-disk-verification.json'), 'utf8'))
  for (const row of aggregate.independentProofs) {
    assert.equal(path.isAbsolute(row.path), false)
    assert.equal(row.path.split(/[\\/]/).includes('..'), false)
  }
})

test('seven real proof bodies cover the returned-source set once and write immutable output', t => {
  const f = fixture.create(t), checkpoint = f.checkpoint('generated-components-proof')
  const files = []
  for (let group = 1; group <= 7; group++) {
    const result = f.proof.proveModuleGroup(checkpoint, group)
    assert.equal(result.checked, result.matched)
    const proof = JSON.parse(fs.readFileSync(result.output, 'utf8'))
    assert.equal(proof.fullOSAndNonmoduleReadClosureVerified, false)
    files.push(...proof.results.map(row => row.path))
  }
  assert.deepEqual(files.sort(), [...f.modules].sort())
  assert.throws(() => f.proof.proveModuleGroup(checkpoint, 1), /EEXIST/)
})
test('A/B trace mismatch refuses proof and changed disk bytes produce an attributed red proof', t => {
  const f = fixture.create(t), checkpoint = f.checkpoint('generated-components-drift')
  fs.appendFileSync(path.join(checkpoint, 'run-b/module-loads-v2.json'), ' ')
  assert.throws(() => f.proof.proveModuleGroup(checkpoint, 1), /independent A\/B trace comparison/)
  const second = f.checkpoint('generated-components-source-drift')
  fs.appendFileSync(path.join(f.root, f.modules[0]), 'changed source\n')
  assert.throws(() => f.proof.proveModuleGroup(second, 1), /independent source\/disk proof/)
  const proof = JSON.parse(fs.readFileSync(path.join(second, 'resumed-module-disk-proof-01.json'), 'utf8'))
  assert.equal(proof.status, 'FAIL_OBSERVED_SOURCE_DISK_MISMATCH')
  assert.ok(proof.results.some(row => row.match === false))
})

test('real collector body closes only after two observations, seven proofs and final input pins', t => {
  const f = fixture.create(t), result = run(f)
  assert.equal(result.status, 'CURRENT_CHECKPOINT_COMPLETE_NOT_CAPTURED')
  assert.equal(result.component.sha256, fixture.identity(f.tableBytes).sha256)
  assert.equal(result.fullOSAndNonmoduleReadClosureVerified, false)
  assert.equal(result.historicGenerationAuthenticated, false)
  assert.equal(result.legalClearanceClaimed, false)
  assert.equal(fs.existsSync(path.join(result.checkpoint, 'CHECKPOINT_INCOMPLETE.txt')), false)
  assert.equal(f.calls.filter(row => row.kind === 'generator').length, 2)
  assert.equal(f.calls.filter(row => row.kind === 'proof').length, 7)
  const aggregate = JSON.parse(fs.readFileSync(path.join(result.checkpoint, 'resumed-module-disk-verification.json'), 'utf8'))
  assert.equal(aggregate.checked, f.modules.length)
  assert.equal(aggregate.matched, f.modules.length)
  assert.deepEqual(fs.readFileSync(f.table), f.tableBytes)
  assert.equal(fs.existsSync(path.join(f.root, 'assets/licenses/generated-components')), false)
  assert.throws(() => run(f), /exclusive checkpoint output/)
})
for (const [name, settings, pattern] of [
  ['generator failed', { generatorFailure: true }, /actual generator a/],
  ['generator launch failed', { launchError: true }, /actual generator a/],
  ['generator interrupted', { signal: 'SIGTERM' }, /actual generator a/],
  ['trace missing', { missingTrace: true }, /actual generator a/],
  ['table missing', { missingArtifact: true }, /actual generator a/],
  ['diagnostic missing', { missingDiagnostic: true }, /actual generator a/],
  ['table drift', { tableMismatch: true }, /actual generator a/],
  ['source pin drift', { sourceDrift: true }, /actual generator a/],
  ['compiler drift', { compilerDrift: true }, /actual generator a/],
  ['unobserved required module', { traceMutation: value => { value.events.shift(); value.eventCount--; value.attempted-- } }, /actual generator a/],
  ['A/B mismatch', { traceMutation: (value, label) => { if (label === 'b') value.node = 'changed-node-metadata' } }, /actual A\/B trace bytes/],
  ['module disk drift', { moduleDrift: true }, /actual generator a|independent proof process/],
  ['failed proof child', { proofFailure: 3 }, /independent proof process 3/],
  ['interrupted proof child', { proofSignal: 3 }, /independent proof process 3/],
  ['dishonest proof row', { proofMutation: value => { value.results[0].observed.sha256 = '0'.repeat(64) } }, /complete proof rows/],
  ['missing proof row', { proofMutation: value => { value.results.pop(); value.checked--; value.matched-- } }, /complete proof coverage|complete proof rows/],
  ['proof falsely claims full OS closure', { proofMutation: value => { value.fullOSAndNonmoduleReadClosureVerified = true } }, /proof.*scope|complete proof rows/],
  ['final input changed', { finalSourceDrift: 7 }, /post-generation source pins/],
]) test(`collector refuses ${name} without a final completion receipt`, t => {
  const f = fixture.create(t)
  assert.throws(() => run(f, settings), pattern)
  const checkpoint = path.join(f.target, 'generated-components-fixture')
  assert.equal(fs.existsSync(path.join(checkpoint, 'CHECKPOINT_INCOMPLETE.txt')), true)
  assert.equal(fs.existsSync(path.join(checkpoint, 'checkpoint.json')), false)
})
test('collector rejects traversal and existing paths before mutating sentinels', t => {
  const f = fixture.create(t)
  assert.throws(() => run(f, {}, '../outside'), /checkpoint name/)
  const checkpoint = path.join(f.target, 'generated-components-existing')
  fs.mkdirSync(checkpoint)
  fixture.put(path.join(checkpoint, 'sentinel.txt'), 'unchanged')
  assert.throws(() => run(f, {}, 'generated-components-existing'), /exclusive checkpoint output/)
  assert.equal(fs.readFileSync(path.join(checkpoint, 'sentinel.txt'), 'utf8'), 'unchanged')
  assert.equal(f.calls.length, 0)
})
