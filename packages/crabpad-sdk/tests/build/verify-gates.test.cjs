'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { testTempRoot } = require('../../../../packages/crabpad-sdk/tests/helpers/project-temp.cjs')
const { exitOnly, gateNodeTests, steps, RUN_LIMIT_MS } = require('../../../../packages/crabpad-sdk/crabpad/check/verify.cjs')
const { gateShotUi } = require('../../../../packages/crabpad-sdk/crabpad/lib/shot-gates.cjs')

const ROOT = path.resolve(__dirname, '../../../..')

function makeJournal(t, rows) {
  const parent = fs.realpathSync(testTempRoot(ROOT))
  const directory = fs.mkdtempSync(path.join(parent, 'verify-node-gate-'))
  t.after(async () => {
    assert.equal(fs.realpathSync(directory), directory)
    assert.equal(path.dirname(directory), parent)
    await fs.promises.rm(directory, { recursive: true, maxRetries: 10, retryDelay: 50 })
  })
  const file = path.join(directory, 'receipts.jsonl')
  fs.writeFileSync(file, rows.map(row => JSON.stringify({ version: 1, run: '3e4706c4-7a73-4da3-b89d-8e1d2a05554e', ...row })).join('\n') + '\n', { flag: 'wx' })
  return file
}

const FILE = 'packages/crabpad-sdk/tests/build/example.test.cjs'
const COUNTS = { topLevel: 1, tests: 1, suites: 0, passed: 1, failed: 0, cancelled: 0, skipped: 0, todo: 0 }
const TAP = 'TAP version 13\nok 1 - sample\n1..1\n# tests 1\n# suites 0\n# pass 1\n# fail 0\n# cancelled 0\n# skipped 0\n# todo 0\n# duration_ms 1.0\n'
const GOOD_ROWS = [
  { kind: 'run-begin', pid: 4321, concurrency: 2 },
  { kind: 'file-begin', file: FILE },
  { kind: 'file-end', file: FILE, status: 'PASS', counts: COUNTS },
  { kind: 'runner-summary', success: true, counts: COUNTS, openFiles: [] },
]

function gateResult(file, overrides = {}) {
  return gateNodeTests(TAP, {
    expected: [FILE], testPid: 4321, status: 0, error: null, stdout: TAP,
    ...overrides,
  }, file)
}

test('routine verification contains only functional/structural gates; visuals are manual', () => {
  const names = steps.map(step => step.name)
  assert.equal(steps.length, 14)
  assert.equal(new Set(names).size, names.length)
  for (const face of ['bridge', 'app', 'chrome', 'kernel', 'stores']) assert.ok(names.some(name => name.startsWith(`check-${face} `)))
  for (const face of ['coverage-bridge', 'coverage-reach', 'check-ledger-complete', 'coverage-sheet']) assert.ok(names.some(name => name.startsWith(face)))
  assert.ok(names.some(name => name.startsWith('Node tests (2 workers)')))
  assert.ok(names.some(name => name.startsWith('UI TypeScript check')))
  assert.ok(!names.some(name => /shot|webref|layout|screenshot|browser/i.test(name)))
  assert.ok(RUN_LIMIT_MS > 0 && RUN_LIMIT_MS <= 10 * 60 * 1000)
  const source = fs.readFileSync(path.join(ROOT, 'packages/crabpad-sdk/crabpad/check/verify.cjs'), 'utf8')
  assert.doesNotMatch(source, /--shot-(?:app-full|vline|ui)|gateShot(?:AppFull|Vline|Ui)|check-webref|check-layout|build-handoff/)
  assert.match(source, /人工验收：.*人工|人工验收：.*不执行截图/)
})

test('Node suite is called through the single runner with the configured worker count and receipts stay auditable', () => {
  const step = steps.find(candidate => candidate.name.startsWith('Node tests'))
  assert.ok(step)
  assert.equal(step.file, process.execPath)
  assert.deepEqual(step.args, [path.join(ROOT, 'packages/crabpad-sdk/crabpad/check/test.cjs'), 'app'])
  const sharedRunner = path.join(ROOT, 'packages/crabpad-sdk/testing/test-runner.cjs')
  assert.match(fs.readFileSync(step.args[0], 'utf8'), /\.\.\/\.\.\/testing\/test-runner\.cjs/)
  const runner = fs.readFileSync(sharedRunner, 'utf8')
  const runnerModule = require(sharedRunner)
  assert.equal(runnerModule.resolveWorkers({}), 2, 'no policy: the historical two workers')
  assert.equal(runnerModule.resolveWorkers({ CRABPAD_TEST_WORKERS: '4' }), 4)
  assert.throws(() => runnerModule.resolveWorkers({ CRABPAD_TEST_WORKERS: '0' }), /1 to 16/)
  assert.deepEqual(runnerModule.orderTests(['a', 'b', 'c', 'd'], { a: 10, b: 300, c: 100 }), ['b', 'c', 'd', 'a'], 'longest known first, unknown files at the median')
  assert.match(runner, /--test-concurrency=\$\{workers\}/)
  assert.match(runner, /CRABPAD_NODE_TEST_ORDER/, 'the build feeds the previous durations for scheduling')
  assert.match(runner, /node-file-receipts/)
  assert.match(runner, /CRABPAD_TEST_TMP/)
  assert.match(runner, /4096|MIN_FREE_MEMORY_MB/)
  assert.match(runner, /RUST_TEST_THREADS:\s*sourceEnv\.RUST_TEST_THREADS \|\| '2'/, 'Node verification must not force any nested Rust tests to one thread')
})

test('Node receipt gate accepts a complete same-process, same-run green result', t => {
  const journal = makeJournal(t, GOOD_ROWS)
  assert.deepEqual(gateResult(journal), { ok: true, detail: 'exit=0 文件=1/1 用例=1', badLines: [] })
})

test('Node receipt gate rejects incomplete, mixed, and non-zero runs even if TAP looks green', t => {
  const incomplete = makeJournal(t, GOOD_ROWS.slice(0, 3))
  assert.equal(gateResult(incomplete).ok, false)
  const wrongPid = makeJournal(t, GOOD_ROWS.map((row, i) => i === 0 ? { ...row, pid: 12 } : row))
  assert.equal(gateResult(wrongPid).ok, false)
  const failed = makeJournal(t, GOOD_ROWS.map(row => row.kind === 'file-end' ? { ...row, status: 'FAIL' } : row))
  assert.equal(gateResult(failed).ok, false)
  const green = makeJournal(t, GOOD_ROWS)
  assert.equal(gateResult(green, { status: 1 }).ok, false)
})

test('exit-only gates require a successful child exit with no spawn error', () => {
  assert.equal(exitOnly('', { status: 0 }).ok, true)
  assert.equal(exitOnly('', { status: 1 }).ok, false)
  assert.equal(exitOnly('', { status: 0, error: Error('spawn failed') }).ok, false)
})

test('webref native-shot gate accepts only a unique complete green scene verdict', () => {
  const good = 'shot-ui: scenes=[mbox,banner,fileicon,about,naiveselect,scaffold] failed=[] ALL PASS\n'
  assert.equal(gateShotUi(good, { status: 0 }).ok, true)
  assert.equal(gateShotUi(good, { status: 1 }).ok, false, 'process failure cannot pass a green-looking terminal')
  assert.equal(gateShotUi(good + good, { status: 0 }).ok, false, 'duplicate green terminals must fail closed')
  assert.equal(gateShotUi(good.replace('about,', ''), { status: 0 }).ok, false, 'a missing scene must fail')
  assert.equal(gateShotUi(good + 'shot-about: FAIL content differs\n', { status: 0 }).ok, false, 'a red detail line must fail')
})
