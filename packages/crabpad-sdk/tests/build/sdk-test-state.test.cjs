'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const state = require('../../crabpad/lib/sdk-test-state.cjs')
const { ownedScratch } = require('../helpers/cargo-target.cjs')

const commands = { 'rust-workspace-tests': ['cargo', 'test'], 'sdk-node-tests': ['node', 'test.cjs', 'sdk'] }
const versions = { node: 'v22.0.0', rustc: 'rustc 1.0 (a)', cargo: 'cargo 1.0 (a)' }
const current = (extra = {}) => state.describe({ identity: 'identity-a', toolchain: versions, commands, ...extra })

function passing(value) {
  state.record(value, 'rust-workspace-tests', { command: commands['rust-workspace-tests'], failed: 0, passed: 10, ignored: 1, binaries: 2 })
  state.record(value, 'sdk-node-tests', { command: commands['sdk-node-tests'], failed: 0, passed: 20, files: 3 })
  return value
}

test('a passing run persists one receipt that covers only its exact inputs', t => {
  const root = ownedScratch(t, 'sdk-test-state-')
  assert.equal(state.load(root), null)
  assert.equal(state.covers(null, current()).ok, false)
  const saved = state.save(root, passing(state.begin(current())))
  assert.equal(saved, path.join(root, 'packages', '.artifacts', 'sdk-test-state.json'))
  assert.equal(fs.readdirSync(path.dirname(saved)).some(name => name.includes('.tmp')), false, 'atomic write leaves no temporary file')
  const verdict = state.covers(state.load(root), current())
  assert.equal(verdict.ok, true)
  assert.equal(state.summary(verdict.families['rust-workspace-tests']), '10 passed / 2 binaries / 0 failed / 1 ignored')
  assert.equal(state.summary(verdict.families['sdk-node-tests']), '20 passed / 3 files / 0 failed')
  assert.match(verdict.families['rust-workspace-tests'].verifiedAt, /^\d{4}-\d{2}-\d{2}T/)
})

test('identity, platform, toolchain or command changes never skip, nor do partial or failed families', t => {
  const root = ownedScratch(t, 'sdk-test-state-')
  const base = current()
  const loaded = passing(state.begin(base))
  assert.equal(state.covers(loaded, current({ identity: 'identity-b' })).reason, 'source identity changed')
  assert.equal(state.covers({ ...loaded, platform: 'other-platform' }, base).reason, 'platform changed')
  assert.equal(state.covers(loaded, current({ toolchain: { ...versions, rustc: null } })).reason, 'toolchain changed or unknown')
  assert.equal(state.covers(loaded, current({ toolchain: { ...versions, cargo: 'cargo 1.1 (b)' } })).reason, 'toolchain changed or unknown')
  assert.equal(state.covers(loaded, current({ commands: { ...commands, 'sdk-node-tests': ['node', 'other'] } })).reason, 'sdk-node-tests command changed')
  const partial = state.begin(base)
  state.record(partial, 'rust-workspace-tests', { command: commands['rust-workspace-tests'], failed: 0 })
  assert.equal(state.covers(partial, base).reason, 'sdk-node-tests has no passing receipt')
  const failed = state.begin(base)
  state.record(failed, 'rust-workspace-tests', { command: commands['rust-workspace-tests'], failed: 0 })
  state.record(failed, 'sdk-node-tests', { command: commands['sdk-node-tests'], failed: 1 })
  assert.equal(state.covers(failed, base).reason, 'sdk-node-tests has no passing receipt')
  assert.throws(() => state.describe({ toolchain: versions }), /identity, toolchain and commands/)
})

test('corrupt or foreign receipts read as absent and records reject bad input', t => {
  const root = ownedScratch(t, 'sdk-test-state-')
  const file = state.save(root, passing(state.begin(current())))
  for (const content of ['{', '', 'null', '{"version":2}', JSON.stringify({ version: 1, identity: 'x', platform: 'p', toolchain: {}, families: [] })]) {
    fs.writeFileSync(file, content)
    assert.equal(state.load(root), null, JSON.stringify(content))
  }
  const value = state.begin(current())
  assert.throws(() => state.record(value, 'other-family', { command: [], failed: 0 }), /Unknown SDK test family/)
  assert.throws(() => state.record(value, 'sdk-node-tests', { failed: 0 }), /Invalid SDK test receipt/)
  assert.throws(() => state.record(value, 'sdk-node-tests', { command: ['x'], failed: -1 }), /Invalid SDK test receipt/)
  assert.deepEqual(Object.keys(value.families), [], 'rejected records change nothing')
})

test('the Node journal summary carries counts, finished files and a digest', t => {
  const root = ownedScratch(t, 'sdk-test-state-')
  const journal = path.join(root, 'sdk-node-test-files.jsonl')
  fs.writeFileSync(journal, [
    { kind: 'file-begin', file: 'a.test.cjs' }, { kind: 'file-end', file: 'a.test.cjs', status: 'PASS', durationMs: 1234.4 },
    { kind: 'file-end', file: 'b.test.cjs', status: 'FAIL', durationMs: 300 },
    { kind: 'runner-summary', success: false, run: 'run-1', counts: { tests: 5, passed: 4, failed: 1 } },
  ].map(record => JSON.stringify(record) + '\n').join(''))
  const summary = state.nodeJournalSummary(journal)
  assert.deepEqual({ run: summary.run, success: summary.success, files: summary.files, counts: summary.counts },
    { run: 'run-1', success: false, files: 1, counts: { tests: 5, passed: 4, failed: 1 } })
  assert.equal(summary.sha256, state.fileDigest(journal))
  assert.deepEqual(summary.durations, { 'a.test.cjs': 1234, 'b.test.cjs': 300 }, 'per-file durations feed longest-first scheduling')
  assert.equal(state.nodeJournalSummary(path.join(root, 'missing.jsonl')), null)
  fs.writeFileSync(journal, '{"kind":"runner-summary","success":true}\n')
  assert.equal(state.nodeJournalSummary(journal), null, 'a summary without counts is not evidence')
})

test('toolchain versions come from the live compilers and unknown versions never match', () => {
  assert.deepEqual(state.toolchain({ node: 'v1.2.3', versions: name => name === 'rustc' ? 'rustc 9.9 (c)' : null }),
    { node: 'v1.2.3', rustc: 'rustc 9.9 (c)', cargo: null })
  const live = state.toolchain()
  assert.equal(live.node, process.version)
  assert.match(live.rustc, /^rustc \d+\./, 'the SDK suite needs a Rust toolchain on PATH')
  assert.match(live.cargo, /^cargo \d+\./)
})
