'use strict'
const assert = require('node:assert/strict')
const { spawn, spawnSync } = require('node:child_process')
const { once } = require('node:events')
const fs = require('node:fs')
const path = require('node:path')
const readline = require('node:readline')
const test = require('node:test')
const { pathToFileURL } = require('node:url')

const ROOT = path.resolve(__dirname, '../../../..')
const reporter = pathToFileURL(path.join(ROOT, 'packages/crabpad-sdk/testing/node-file-receipts.cjs')).href
const { testTempRoot } = require('../helpers/project-temp.cjs')
const timeout = 15_000
const one = "require('node:test')('one', () => {})"

function fixture(t, files) {
  const parent = fs.realpathSync(testTempRoot(ROOT))
  const dir = fs.mkdtempSync(path.join(parent, 'crabpad-receipts-'))
  t.after(async () => {
    assert.equal(fs.realpathSync(dir), dir)
    assert.equal(path.dirname(dir), parent)
    assert.match(path.basename(dir), /^crabpad-receipts-.+$/)
    // Windows may still hold the worker's cwd just after a reporter startup error.
    await fs.promises.rm(dir, { recursive: true, maxRetries: 10, retryDelay: 50 })
  })
  for (const [name, text] of Object.entries(files)) {
    const file = path.join(dir, name)
    fs.mkdirSync(path.dirname(file), { recursive: true })
    fs.writeFileSync(file, text, { flag: 'wx' })
  }
  return dir
}

function options(cwd, journal) {
  // A nested CLI must not become the outer runner's worker, inherit its reporter
  // via NODE_OPTIONS, or write to the real gate's journal (including on Windows).
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) =>
    !/^(?:NODE_.*|CRABPAD_NODE_TEST_JOURNAL|TEMP|TMP|TMPDIR)$/i.test(k)))
  Object.assign(env, { TEMP: cwd, TMP: cwd, TMPDIR: cwd })
  if (journal !== undefined) env.CRABPAD_NODE_TEST_JOURNAL = journal
  return { cwd, env, timeout, killSignal: 'SIGKILL', windowsHide: true, encoding: 'utf8' }
}

function args(files, output = reporter, extra = [], concurrency = 1) {
  return ['--test', `--test-concurrency=${concurrency}`, `--test-reporter=${output}`, ...extra, ...files]
}

function run(dir, files, journal, output, extra, concurrency = 1) {
  const result = spawnSync(process.execPath, args(files, output, extra, concurrency), options(dir, journal))
  assert.ifError(result.error)
  assert.equal(result.signal, null, result.stderr)
  return result
}

function rows(file) {
  const text = fs.readFileSync(file, 'utf8')
  assert.ok(text.endsWith('\n'), 'last JSONL checkpoint must be a complete line')
  return text.slice(0, -1).split('\n').map(line => JSON.parse(line))
}

function canonicalTap(text) {
  // Two independent Node executions can only agree byte-for-byte outside timings.
  return text.replace(/^(\s*duration_ms: |# duration_ms )[\d.]+$/gm, '$1<elapsed>')
}

test('formal gate rejects real Node skip and TODO results even when the process exits successfully', t => {
  const { gateNodeTests } = require('../../../../packages/crabpad-sdk/crabpad/check/verify.cjs')
  for (const [directive, count] of [['skip', 'skipped'], ['todo', 'todo']]) {
    const file = 'incomplete.test.cjs'
    const dir = fixture(t, { [file]: `${one}; require('node:test').${directive}('incomplete', () => {})` })
    const journal = path.join(dir, 'node-receipts.jsonl')
    const child = run(dir, [file], journal, reporter, [], 2)
    assert.equal(child.status, 0, child.stdout)
    assert.equal(rows(journal).at(-1).counts[count], 1)
    const outcome = gateNodeTests(child.stdout, { ...child, expected: [file], testPid: child.pid }, journal)
    assert.equal(outcome.ok, false, `${directive} must not be counted as a finished full verification`)
    assert.match(outcome.badLines.join('\n'), new RegExp(`${file}.*${count}`))
  }
})

test('two serial globs keep native TAP, native counts and distinct per-run identities', t => {
  const a = 'tests/scaffold/same.test.cjs', b = 'tests/build/same.test.cjs'
  const dir = fixture(t, {
    [a]: one,
    [b]: `const test = require('node:test')
test('parent', async t => { console.log('fixture output'); await t.test('inner', () => {}) })
test.skip('not today', () => {})`,
  })
  const globs = ['tests/build/*.test.cjs', 'tests/scaffold/*.test.cjs']
  const native = run(dir, globs, undefined, 'tap')
  assert.equal(native.status, 0, native.stderr)
  const ids = new Set()
  for (const name of ['first.jsonl', 'fresh.jsonl']) {
    const journal = path.join(dir, name)
    const actual = run(dir, globs, journal)
    assert.equal(actual.status, native.status, actual.stderr)
    assert.equal(canonicalTap(actual.stdout), canonicalTap(native.stdout))
    const records = rows(journal)
    assert.deepEqual(records.map(r => r.kind),
      ['run-begin', 'file-begin', 'file-end', 'file-begin', 'file-end', 'runner-summary'])
    const [begin, f1, end1, f2, end2, summary] = records
    assert.match(begin.run, /^[\da-f]{8}-[\da-f]{4}-4[\da-f]{3}-[89ab][\da-f]{3}-[\da-f]{12}$/i)
    ids.add(begin.run)
    assert.equal(begin.pid, actual.pid)
    assert.equal(begin.node, process.version)
    for (const r of records) {
      assert.equal(r.version, 1)
      assert.equal(r.run, begin.run)
      assert.equal(new Date(r.at).toISOString(), r.at)
    }
    assert.deepEqual([f1.file, f2.file].sort(), [a, b].sort())
    assert.deepEqual([end1.file, end2.file], [f1.file, f2.file])
    for (const end of [end1, end2]) {
      assert.equal(end.status, 'PASS')
      assert.ok(Number.isFinite(end.durationMs) && end.durationMs >= 0)
      assert.equal(end.counts.tests, end.file === b ? 3 : 1)
      assert.equal(end.counts.skipped, end.file === b ? 1 : 0)
    }
    assert.equal(summary.success, true)
    assert.equal(summary.counts.tests, 4)
    assert.equal(summary.counts.passed, 3)
    assert.deepEqual(summary.openFiles, [])
  }
  assert.equal(ids.size, 2, 'a fresh destination must start a new run')
})

test('missing and relative journal destinations fail without falling back', t => {
  const dir = fixture(t, { 'one.test.cjs': one })
  for (const journal of [undefined, 'relative.jsonl']) {
    const child = run(dir, ['one.test.cjs'], journal)
    assert.notEqual(child.status, 0)
    assert.match(child.stderr, /absolute/i)
    assert.deepEqual(fs.readdirSync(dir), ['one.test.cjs'])
  }
})

test('neither a completed journal nor a corrupt one can be reused or overwritten', t => {
  const dir = fixture(t, { 'one.test.cjs': one, 'broken.jsonl': '{"version":' })
  const good = path.join(dir, 'old.jsonl')
  const first = run(dir, ['one.test.cjs'], good)
  assert.equal(first.status, 0, first.stderr)
  assert.equal(rows(good).at(-1).kind, 'runner-summary')
  for (const journal of [good, path.join(dir, 'broken.jsonl')]) {
    const before = fs.readFileSync(journal)
    const child = run(dir, ['one.test.cjs'], journal)
    assert.notEqual(child.status, 0)
    assert.match(child.stderr, /EEXIST/)
    assert.deepEqual(fs.readFileSync(journal), before)
  }
})

test('assertion and module-load failures keep distinct receipts and the native red TAP/exit', t => {
  const files = {
    'a-assert.test.cjs': "require('node:test')('intended assertion', () => require('node:assert/strict').equal(1, 2))",
    'b-load.test.cjs': "throw Error('intended module-load failure')",
    'c-continues.test.cjs': one,
  }
  const dir = fixture(t, files), journal = path.join(dir, 'red.jsonl')
  const native = run(dir, Object.keys(files), undefined, 'tap')
  const child = run(dir, Object.keys(files), journal)
  assert.equal(native.status, 1)
  assert.equal(child.status, native.status, child.stderr)
  assert.equal(canonicalTap(child.stdout), canonicalTap(native.stdout))
  assert.match(child.stdout, /intended module-load failure/)
  const records = rows(journal)
  assert.deepEqual(records.filter(r => r.kind === 'file-end').map(r => [r.file, r.status, r.counts?.failed ?? null]).sort(),
    [['a-assert.test.cjs', 'FAIL', 1], ['b-load.test.cjs', 'FAIL', null], ['c-continues.test.cjs', 'PASS', 0]])
  assert.equal(records.find(r => r.kind === 'file-end' && r.file === 'b-load.test.cjs').counts, null)
  const summary = records.at(-1)
  assert.equal(summary.kind, 'runner-summary')
  assert.equal(summary.success, false)
  assert.equal(summary.counts.failed, 2)
  assert.deepEqual(summary.openFiles, [])
})

test('late nonzero process exit wins over an already green case summary', t => {
  const dir = fixture(t, { 'late.test.cjs': `${one}; process.once('exit', () => { process.exitCode = 17 })` })
  const journal = path.join(dir, 'late.jsonl')
  const child = run(dir, ['late.test.cjs'], journal)
  assert.equal(child.status, 1, child.stderr)
  assert.match(child.stdout, /exitCode: 17/)
  const records = rows(journal)
  assert.deepEqual(records.filter(r => r.kind === 'file-end').map(r => [r.status, r.counts.passed, r.counts.failed]),
    [['FAIL', 1, 0]])
  assert.equal(records.at(-1).success, false)
})

test('a zero-case file is not a file PASS even when Node itself exits green', t => {
  const dir = fixture(t, { 'empty.test.cjs': '// No cases.', 'hook.test.cjs': "require('node:test').after(() => {})" })
  const journal = path.join(dir, 'empty.jsonl')
  const child = run(dir, ['*.test.cjs'], journal)
  assert.equal(child.status, 0, child.stderr)
  const records = rows(journal)
  const ends = records.filter(r => r.kind === 'file-end')
  assert.deepEqual(ends.map(r => [r.file, r.status]).sort(),
    [['empty.test.cjs', 'NO_CASE_SUMMARY'], ['hook.test.cjs', 'NO_CASE_SUMMARY']])
  for (const r of ends) assert.ok(r.counts === null || r.counts.tests === 0)
  assert.equal(records.at(-1).success, true)
})

test('a case named exactly like the file wrapper, also at 1:1, cannot close the file', t => {
  // The hoisted ESM import lets the actual test() call occupy line 1, column 1.
  const file = 'same.test.mjs'
  const dir = fixture(t, { [file]: `test('${file}', () => {})\nimport test from 'node:test'\ntest('another', () => {})` })
  const journal = path.join(dir, 'same.jsonl')
  const child = run(dir, [file], journal)
  assert.equal(child.status, 0, child.stderr)
  const records = rows(journal)
  assert.deepEqual(records.filter(r => r.kind === 'file-end').map(r => [r.file, r.status, r.counts?.tests]),
    [[file, 'PASS', 2]])
})

test('an interrupted same-name case with exit 0 has no case summary and does not hide the next file', t => {
  const file = 'a-early.test.mjs', next = 'b-next.test.cjs'
  const dir = fixture(t, {
    [file]: `test('${file}', async () => { await new Promise(r => setImmediate(r)); process.exit(0) })\nimport test from 'node:test'`,
    [next]: one,
  })
  const journal = path.join(dir, 'early.jsonl')
  const child = run(dir, [file, next], journal)
  assert.equal(child.status, 0, child.stderr)
  const records = rows(journal)
  assert.deepEqual(records.filter(r => r.kind === 'file-end').map(r => [r.file, r.status, r.counts?.tests ?? null]).sort(),
    [[file, 'NO_CASE_SUMMARY', null], [next, 'PASS', 1]])
  assert.deepEqual(records.at(-1).openFiles, [])
})

test('interrupting the runner preserves the previous on-disk file, with no end for the held file or run', async t => {
  const done = 'a-done.test.cjs', held = 'b-held.test.cjs', mark = 'fixture waiting for release'
  const dir = fixture(t, {
    [done]: one, hold: '',
    [held]: `require('node:test')('held', async () => {
      const fs = require('node:fs'), path = require('node:path')
      const lock = path.join(__dirname, 'hold'), until = Date.now() + ${timeout}
      console.log('${mark}')
      while (fs.existsSync(lock)) {
        if (Date.now() >= until) throw Error('fixture was not released')
        await require('node:timers/promises').setTimeout(25)
      }
    })`,
  })
  const journal = path.join(dir, 'interrupted.jsonl')
  const child = spawn(process.execPath, args([done, held]), options(dir, journal))
  const closed = once(child, 'close')
  let stderr = '', waiting = false
  child.stderr.on('data', chunk => { stderr += chunk })
  try {
    for await (const line of readline.createInterface({ input: child.stdout })) {
      if (line === `# ${mark}`) { waiting = true; break }
    }
    assert.ok(waiting, `held worker never signalled readiness: ${stderr}`)
    const before = fs.readFileSync(journal)
    const records = rows(journal)
    assert.deepEqual(records.map(r => [r.kind, r.file, r.status]), [
      ['run-begin', undefined, undefined], ['file-begin', done, undefined],
      ['file-end', done, 'PASS'], ['file-begin', held, undefined],
    ])
    assert.equal(records[2].counts.passed, 1)
    assert.equal(child.kill('SIGKILL'), true) // Only this spawn handle, never an enumerated PID/tree.
    const [code, signal] = await closed
    assert.ok(signal || (Number.isInteger(code) && code !== 0), `unexpected termination ${code}/${signal}`)
    assert.deepEqual(fs.readFileSync(journal), before)
  } finally {
    fs.unlinkSync(path.join(dir, 'hold')) // Let the owned worker finish even on Windows.
    if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL')
    await closed
  }
})

test('checkpoints call real fsync individually; a sync fault escapes and the journal FD closes', t => {
  const dir = fixture(t, {
    'one.test.cjs': one,
    'observe-sync.cjs': `if (!process.env.NODE_TEST_CONTEXT) {
      const fs = require('node:fs'), journal = process.env.CRABPAD_NODE_TEST_JOURNAL
      const trace = x => fs.appendFileSync(journal + '.trace', x + '\\n')
      const sync = fs.fsyncSync
      let fd
      fs.fsyncSync = n => {
        sync(n); fd = n
        const kind = JSON.parse(fs.readFileSync(journal, 'utf8').trimEnd().split('\\n').at(-1)).kind
        trace(kind)
        if (kind === 'file-end' && fs.existsSync('fault')) throw Error('injected journal sync fault')
      }
      process.once('exit', () => {
        try { fs.fstatSync(fd); trace('FD_STILL_OPEN') } catch (e) { trace(e.code) }
      })
    }`,
  })
  const extra = ['--require', path.join(dir, 'observe-sync.cjs')]
  for (const fail of [false, true]) {
    if (fail) fs.writeFileSync(path.join(dir, 'fault'), '')
    const journal = path.join(dir, `sync-${fail}.jsonl`)
    const child = run(dir, ['one.test.cjs'], journal, reporter, extra)
    const kinds = ['run-begin', 'file-begin', 'file-end']
    if (fail) {
      assert.notEqual(child.status, 0)
      assert.match(child.stderr, /injected journal sync fault/)
    } else {
      assert.equal(child.status, 0, child.stderr)
      kinds.push('runner-summary')
    }
    assert.deepEqual(rows(journal).map(r => r.kind), kinds)
    assert.deepEqual(fs.readFileSync(`${journal}.trace`, 'utf8').trimEnd().split('\n'), [...kinds, 'EBADF'])
  }
})


test('parallel file workers interleave receipts without losing per-file completion', t => {
  const dir = fixture(t, {
    'a.test.cjs': `require('node:test')('a', async () => {
      const fs = require('node:fs'), sleep = require('node:timers/promises').setTimeout
      fs.appendFileSync('timeline', 'start:a:' + Date.now() + '\\n')
      await sleep(250)
      fs.appendFileSync('timeline', 'end:a:' + Date.now() + '\\n')
    })`,
    'b.test.cjs': `require('node:test')('b', async () => {
      const fs = require('node:fs'), sleep = require('node:timers/promises').setTimeout
      fs.appendFileSync('timeline', 'start:b:' + Date.now() + '\\n')
      await sleep(250)
      fs.appendFileSync('timeline', 'end:b:' + Date.now() + '\\n')
    })`,
  })
  const journal = path.join(dir, 'parallel.jsonl')
  const child = run(dir, ['a.test.cjs', 'b.test.cjs'], journal, reporter, [], 2)
  assert.equal(child.status, 0, child.stderr + child.stdout)
  const events = fs.readFileSync(path.join(dir, 'timeline'), 'utf8').trimEnd().split('\n')
    .map(row => { const [kind, file, at] = row.split(':'); return { kind, file, at: Number(at) } })
  assert.equal(events.length, 4)
  assert.ok(events.find(e => e.kind === 'start' && e.file === 'b').at < events.find(e => e.kind === 'end' && e.file === 'a').at,
    'the second worker must start before the first finishes')
  const records = rows(journal)
  assert.equal(records[0].concurrency, 2)
  assert.equal(records.filter(r => r.kind === 'file-begin').length, 2)
  assert.equal(records.filter(r => r.kind === 'file-end').length, 2)
  assert.deepEqual(records.filter(r => r.kind === 'file-end').map(r => r.status).sort(), ['PASS', 'PASS'])
  assert.deepEqual(records.at(-1).openFiles, [])
})

test('a new worker does not close another file before its buffered summary arrives', t => {
  const files = {
    'a-slow.test.cjs': `require('node:test')('slow', async () => {
      const fs = require('node:fs'), sleep = require('node:timers/promises').setTimeout
      for (let i = 0; i < 200 && !fs.existsSync('third-started'); i++) await sleep(10)
      require('node:assert/strict').ok(fs.existsSync('third-started'))
    })`,
    'b-fast.test.cjs': one,
    'c-next.test.cjs': `require('node:fs').writeFileSync('third-started', 'yes'); ${one}`,
  }
  const dir = fixture(t, files), journal = path.join(dir, 'buffered.jsonl')
  const child = run(dir, Object.keys(files), journal, reporter, [], 2)
  assert.equal(child.status, 0, child.stderr + child.stdout)
  const ends = rows(journal).filter(r => r.kind === 'file-end').map(r => [r.file, r.status, r.counts?.tests]).sort()
  assert.deepEqual(ends, Object.keys(files).map(file => [file, 'PASS', 1]))
})
