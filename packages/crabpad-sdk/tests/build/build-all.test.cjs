'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const path = require('node:path')
const fs = require('node:fs')
const { spawnSync } = require('node:child_process')
const { testTempRoot } = require('../../../../packages/crabpad-sdk/tests/helpers/project-temp.cjs')
const { parseArgs, validateOptions, resolveBuildPolicy, loadBuildPolicy, MAX_RUN_MS, DEFAULT_MIN_FREE_MEMORY_MB } = require('../../cli/build-crabpad.cjs')
const {
  prepareEnvironment, runWorkspaceTests, clearTarget, assertGeneratedTableMatches, verifyStyleTables,
} = require('../../../../packages/crabpad-sdk/crabpad-build.cjs')
const ROOT = path.resolve(__dirname, '../../../..')

test('build-all exposes one Node build/test entry with the documented flags', () => {
  const options = parseArgs(['--installer', '--out-dir', 'target/release-out'])
  assert.deepEqual(options, {
    sdk: false, installer: true, outDir: 'target/release-out',
  })
  assert.throws(() => parseArgs(['--prepare-checks']), /Unknown option/)
  assert.throws(() => parseArgs(['--finish-checks']), /Unknown option/)
  assert.throws(() => parseArgs(['--not-a-build-option']), /Unknown option/)
  assert.throws(() => parseArgs(['--out-dir']), /requires a value/)
})

test('build-all rejects contradictory package options and enforces the run budgets', () => {
  assert.throws(() => validateOptions(parseArgs(['--sdk', '--installer'])), /fixed SDK output/)
  assert.doesNotThrow(() => validateOptions(parseArgs(['--test'])))
  assert.ok(Number.isSafeInteger(MAX_RUN_MS) && MAX_RUN_MS === 10 * 60 * 1000)
  assert.ok(Number.isSafeInteger(DEFAULT_MIN_FREE_MEMORY_MB) && DEFAULT_MIN_FREE_MEMORY_MB === 4096)
})

test('root CrabPad config selects the application entry and bounded release policy', () => {
  const policy = loadBuildPolicy(ROOT)
  assert.equal(path.relative(ROOT, policy.entryFile).replace(/\\/g, '/'), 'crabpad.js')
  assert.equal(policy.maxRunMs, MAX_RUN_MS)
  assert.equal(policy.minFreeMemoryMb, DEFAULT_MIN_FREE_MEMORY_MB)
  assert.throws(() => resolveBuildPolicy({ build: { maxRunMinutes: 11 } }), /maxRunMinutes/)
  assert.throws(() => resolveBuildPolicy({ build: { minFreeMemoryMb: 4095 } }), /minFreeMemoryMb/)
})

test('release commands reject every stage-skipping flag', () => {
  const flags = ['--skip-ui', '--skip-styles', '--skip-clean', '--skip-package']
  for (const flag of flags) {
    assert.throws(() => parseArgs([flag]), /Unknown option/, flag)
  }
  assert.doesNotThrow(() => validateOptions(parseArgs(['--test', '--installer', '--out-dir', 'release-out'])))
})

test('SDK workspace tests keep two threads and require the current Cargo HMR executable', async t => {
  const policy = loadBuildPolicy(ROOT)
  const env = prepareEnvironment({ target: path.join(ROOT, 'target') }, policy)
  assert.equal(env.CARGO_BUILD_JOBS, '2')
  assert.equal(env.RUST_TEST_THREADS, '2')
  assert.match(env.RUSTFLAGS, /(?:^|\s)--deny\s+warnings(?:\s|$)/, 'formal Rust builds must reject compiler warnings')
  assert.deepEqual(env.CARGO_ENCODED_RUSTFLAGS.split('\x1f').slice(-2), ['--deny', 'warnings'])
  assert.equal(env.CRABPAD_MIN_FREE_MEMORY_MB, String(policy.minFreeMemoryMb))
  assert.equal(env.TEMP, path.join(ROOT, 'target', 'tmp'))
  assert.equal(env.TMP, env.TEMP)
  assert.equal(env.CRABPAD_TEST_TMP, env.TEMP)

  const target = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'workspace-hmr-'))
  const executable = path.join(target, 'release', 'deps', 'starter_hmr-current.exe')
  fs.mkdirSync(path.dirname(executable), { recursive: true })
  fs.writeFileSync(executable, 'fixture')
  const calls = []
  const art = { reason: 'compiler-artifact', manifest_path: path.join(ROOT, 'backend/crates/crabpad-runtime/Cargo.toml'),
    target: { name: 'starter-hmr', kind: ['test'] }, profile: { test: true }, executable }
  const runner = { async run(name, file, args, io) {
    calls.push([name, file, args, io])
    if (name === '3 Rust workspace tests') {
      io.onStdoutLine('running 1 test')
      io.onStdoutLine(JSON.stringify({ ...art, target: { name: 'other', kind: ['test'] } }))
      io.onStdoutLine(JSON.stringify(art))
    }
  } }
  assert.equal(await runWorkspaceTests(target, runner), executable)
  const rustTests = calls.find(([name]) => name === '3 Rust workspace tests')
  assert.ok(rustTests, 'the all-target workspace test step must run')
  assert.ok(rustTests[2].includes('--workspace'))
  assert.ok(rustTests[2].includes('--all-targets'))
  assert.ok(rustTests[2].includes('--test-threads=2'), 'Rust tests must not be forced to one thread')
  assert.ok(rustTests[2].includes('--message-format=json-render-diagnostics'))
  for (const bad of [[], [{ ...art, executable: path.join(target, '..', 'stale.exe') }], [art, art]]) {
    await assert.rejects(runWorkspaceTests(target, { async run(name, file, args, io) {
      assert.equal(name, '3 Rust workspace tests', 'invalid artifacts must stop before packaging or verification')
      for (const record of bad) io.onStdoutLine(JSON.stringify(record))
    } }), /starter-hmr/)
  }
})

test('formal Rust flags reject emitted warnings and respect scoped lint rules', () => {
  const tmp = testTempRoot(ROOT)
  const scratch = fs.mkdtempSync(path.join(tmp, 'strict-rust-lints-'))
  const env = prepareEnvironment({ target: path.dirname(tmp) }, { sourceEnvironment: {} })
  const flags = env.CARGO_ENCODED_RUSTFLAGS.split('\x1f')
  const check = source => spawnSync('rustc', [...flags, '--edition=2024', '--crate-name', 'lint_probe',
    '--emit=metadata', '--out-dir', scratch, '-'], { input: source, encoding: 'utf8', timeout: 30000,
    env: { ...process.env, TEMP: tmp, TMP: tmp }, windowsHide: true })
  const allowed = check('#[allow(dead_code)] fn probe() {}\nfn main() {}\n')
  assert.ifError(allowed.error)
  assert.equal(allowed.status, 0, allowed.stderr)
  assert.equal(allowed.stderr, '', 'a scoped lint rule must not itself cause a compiler warning')
  const rejected = check('fn probe() {}\nfn main() {}\n')
  assert.ifError(rejected.error)
  assert.notEqual(rejected.status, 0, rejected.stderr)
  assert.match(rejected.stderr, /error: function `probe` is never used/)
})

test('formal Rust flags reject inherited lint caps and forced warnings', () => {
  const paths = { target: path.join(ROOT, 'target') }
  for (const sourceEnvironment of [
    { RUSTFLAGS: '--cap-lints allow' },
    { CARGO_ENCODED_RUSTFLAGS: '--cap-lints\x1fallow' },
    { RUSTFLAGS: '--force-warn warnings' },
  ]) {
    assert.throws(() => prepareEnvironment(paths, { sourceEnvironment }), /Rust lint flags cannot include/)
  }
  const strict = prepareEnvironment(paths, {
    sourceEnvironment: { RUSTFLAGS: '--cfg crabpad_test', CARGO_ENCODED_RUSTFLAGS: '--cfg\x1fcrabpad_test' },
  })
  assert.equal(strict.CARGO_ENCODED_RUSTFLAGS, '--cfg\x1fcrabpad_test\x1f--deny\x1fwarnings')
})

test('build cleanup rejects a link in the target ancestry even when the target is new', async t => {
  const parent = testTempRoot(ROOT)
  fs.mkdirSync(parent, { recursive: true })
  const scratch = fs.mkdtempSync(path.join(parent, 'build-all-link-'))
  const real = path.join(scratch, 'real')
  const alias = path.join(scratch, 'alias')
  fs.mkdirSync(real)
  try {
    fs.symlinkSync(real, alias, process.platform === 'win32' ? 'junction' : 'dir')
    const calls = []
    const runner = { run: async (...args) => { calls.push(args) } }
    await assert.rejects(clearTarget({ target: path.join(alias, 'new-target') }, runner), /link|reparse/i)
    assert.deepEqual(calls, [], 'unsafe output ancestry must be rejected before child processes start')
  } finally {
    if (fs.existsSync(alias)) fs.rmdirSync(alias)
    fs.rmSync(scratch, { recursive: true, force: true })
  }
})

test('application cleanup uses the output preflight without calling Cargo', async t => {
  const scratch = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'build-empty-target-'))
  const target = path.join(scratch, 'target')
  fs.mkdirSync(target)
  fs.writeFileSync(path.join(target, '.rustc_info.json'), '{}')
  t.after(() => fs.rmSync(scratch, { recursive: true, force: true }))

  const calls = []
  const runner = { async run(name, file, args, options) {
    calls.push(name)
    const result = spawnSync(file, args, {
      cwd: ROOT, env: { ...process.env, ...options.env }, encoding: 'utf8', windowsHide: true,
    })
    assert.ifError(result.error)
    assert.equal(result.status, 0, result.stderr)
  } }
  await clearTarget({ target }, runner, 'app')
  assert.deepEqual(calls, ['0a Clean previous build outputs'])
  assert.equal(fs.existsSync(target), false)
})

test('build cleanup rejects captured browser evidence before Cargo clean or target removal', async t => {
  const scratch = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'build-capture-protection-'))
  const target = path.join(scratch, 'target')
  const capture = path.join(target, 'webref', 'capture-manifest.json')
  fs.mkdirSync(path.dirname(capture), { recursive: true })
  fs.writeFileSync(capture, '{"capture":"preserve"}\n')
  t.after(() => fs.rmSync(scratch, { recursive: true, force: true }))

  const calls = []
  const runner = { async run(name, file, args) {
    calls.push(name)
    const result = require('node:child_process').spawnSync(file, args, {
      cwd: ROOT, env: { ...process.env, CARGO_TARGET_DIR: target }, encoding: 'utf8', windowsHide: true,
    })
    assert.ifError(result.error)
    assert.notEqual(result.status, 0, `${result.stdout}\n${result.stderr}`)
    assert.match(`${result.stdout}\n${result.stderr}`, /capture|采集/i)
    throw new Error('protected capture stopped the build')
  } }
  await assert.rejects(clearTarget({ target }, runner), /protected capture/)
  assert.deepEqual(calls, ['0a Clean previous build outputs'])
  assert.equal(fs.readFileSync(capture, 'utf8'), '{"capture":"preserve"}\n')
})

test('generated CSS tables are compared byte-for-byte with checked-in Rust inputs', t => {
  const parent = testTempRoot(ROOT)
  fs.mkdirSync(parent, { recursive: true })
  const scratch = fs.mkdtempSync(path.join(parent, 'build-table-compare-'))
  t.after(() => fs.rmSync(scratch, { recursive: true, force: true }))
  const checkedIn = path.join(scratch, 'checked-in.tbl')
  const generated = path.join(scratch, 'generated.tbl')
  fs.writeFileSync(checkedIn, 'native rule\n')
  fs.writeFileSync(generated, 'native rule\n')
  assert.doesNotThrow(() => assertGeneratedTableMatches('native CSS', checkedIn, generated))
  fs.writeFileSync(generated, 'stale rule\n')
  assert.throws(() => assertGeneratedTableMatches('native CSS', checkedIn, generated), /stale|differ|match/i)
})


test('native stylesheet coverage report stays at the selected target root', async t => {
  const parent = testTempRoot(ROOT)
  const target = fs.mkdtempSync(path.join(parent, 'build-style-report-'))
  fs.mkdirSync(path.join(target, 'tmp'), { recursive: true })
  t.after(() => fs.rmSync(target, { recursive: true, force: true }))
  const nativeTable = path.join(ROOT, 'backend/crates/crabpad-runtime/src/vline/native-styles.tbl')
  const naiveTable = path.join(ROOT, 'backend/crates/crabpad-runtime/src/vline/native-naive.tbl')
  const calls = []
  const runner = {
    async run(name, file, args) {
      calls.push({ name, file, args })
      if (name === '2b Generate native CSS table') {
        assert.equal(args[2], path.join(target, 'native-styles.json'))
        fs.mkdirSync(path.dirname(args[2]), { recursive: true })
        fs.writeFileSync(args[2], '{}\n')
        const generated = path.join(args[1], 'backend/crates/crabpad-runtime/src/vline/native-styles.tbl')
        fs.mkdirSync(path.dirname(generated), { recursive: true })
        fs.copyFileSync(nativeTable, generated)
      } else {
        assert.equal(name, '2c Generate Naive CSS table')
        const outputRoot = args[args.indexOf('--out-root') + 1]
        const generated = path.join(outputRoot, 'crates/crabpad-runtime/src/vline/native-naive.tbl')
        fs.mkdirSync(path.dirname(generated), { recursive: true })
        fs.copyFileSync(naiveTable, generated)
      }
    },
  }
  await verifyStyleTables(target, runner)
  assert.equal(calls.length, 2)
  assert.equal(fs.readFileSync(path.join(target, 'native-styles.json'), 'utf8'), '{}\n')
})
