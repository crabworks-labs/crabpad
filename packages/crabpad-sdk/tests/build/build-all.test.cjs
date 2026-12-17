'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const path = require('node:path')
const fs = require('node:fs')
const { spawnSync } = require('node:child_process')
const { testTempRoot } = require('../../../../packages/crabpad-sdk/tests/helpers/project-temp.cjs')
const { parseArgs, validateOptions, resolveBuildPolicy, loadBuildPolicy, MAX_RUN_MS, DEFAULT_MIN_FREE_MEMORY_MB } = require('../../cli/build-crabpad.cjs')
const {
  prepareEnvironment, runWorkspaceTests, clearTarget, assertGeneratedTableMatches, verifyStyleTables, runSdkBuild, testCommands, TEST_STAGES,
} = require('../../../../packages/crabpad-sdk/crabpad-build.cjs')
const { resolveSdkBuildPaths } = require('../../../../packages/crabpad-sdk/crabpad/lib/build-paths.cjs')
const { INPUTS: SDK_INPUTS } = require('../../../../packages/crabpad-sdk/sdk-artifact.cjs')
const testState = require('../../../../packages/crabpad-sdk/crabpad/lib/sdk-test-state.cjs')
const ROOT = path.resolve(__dirname, '../../../..')

test('build-all exposes one Node build/test entry with the documented flags', () => {
  const options = parseArgs(['--installer', '--out-dir', 'target/release-out'])
  assert.deepEqual(options, {
    sdk: false, installer: true, installerExplicit: true, probe: false, outDir: 'target/release-out', force: false,
  })
  assert.deepEqual(parseArgs(['--sdk', '--force']), { sdk: true, installer: true, installerExplicit: false, probe: false, outDir: '', force: true })
  // The installer is a default deliverable; --no-installer opts out and --installer-probe is opt-in.
  assert.deepEqual(parseArgs([]), { sdk: false, installer: true, installerExplicit: false, probe: false, outDir: '', force: false })
  assert.deepEqual(parseArgs(['--no-installer', '--installer-probe']), { sdk: false, installer: false, installerExplicit: true, probe: true, outDir: '', force: false })
  assert.throws(() => parseArgs(['--prepare-checks']), /Unknown option/)
  assert.throws(() => parseArgs(['--finish-checks']), /Unknown option/)
  assert.throws(() => parseArgs(['--not-a-build-option']), /Unknown option/)
  assert.throws(() => parseArgs(['--out-dir']), /requires a value/)
})

test('build-all rejects contradictory package options and enforces the run budgets', () => {
  assert.throws(() => validateOptions(parseArgs(['--sdk', '--installer'])), /fixed SDK output/)
  assert.throws(() => validateOptions(parseArgs(['--sdk', '--no-installer'])), /fixed SDK output/)
  assert.throws(() => validateOptions(parseArgs(['--sdk', '--installer-probe'])), /fixed SDK output/)
  assert.throws(() => validateOptions(parseArgs(['--no-installer', '--installer-probe'])), /needs the installer/)
  assert.doesNotThrow(() => validateOptions(parseArgs(['--installer-probe'])))
  assert.throws(() => validateOptions(parseArgs(['--force'])), /applies to --sdk only/)
  assert.doesNotThrow(() => validateOptions(parseArgs(['--sdk', '--force'])))
  assert.doesNotThrow(() => validateOptions(parseArgs(['--test'])))
  assert.ok(Number.isSafeInteger(MAX_RUN_MS) && MAX_RUN_MS === 10 * 60 * 1000)
  assert.ok(Number.isSafeInteger(DEFAULT_MIN_FREE_MEMORY_MB) && DEFAULT_MIN_FREE_MEMORY_MB === 4096)
})

test('root CrabPad config selects the application entry and bounded release policy', () => {
  const policy = loadBuildPolicy(ROOT)
  assert.equal(path.relative(ROOT, policy.entryFile).replace(/\\/g, '/'), 'crabpad.js')
  assert.equal(policy.maxRunMs, MAX_RUN_MS)
  assert.equal(policy.minFreeMemoryMb, DEFAULT_MIN_FREE_MEMORY_MB)
  // Concurrency is derived from the machine unless the config pins it; this repo pins nothing.
  assert.deepEqual(Object.values(policy.concurrencySources).filter(source => source === 'config'), [])
  for (const [key, value] of Object.entries({ cargoJobs: policy.cargoJobs, rustTestThreads: policy.rustTestThreads, nodeTestWorkers: policy.nodeTestWorkers })) {
    assert.ok(Number.isSafeInteger(value) && value >= 1, key)
  }
  const pick = policy => [policy.cargoJobs, policy.rustTestThreads, policy.nodeTestWorkers]
  const machine = { logical: 22, totalBytes: 32 * 2 ** 30 }
  const derived = resolveBuildPolicy({ build: {} }, machine)
  assert.deepEqual(pick(derived), [4, 6, 4], '22 cores / 32 GiB derives 4 / 6 / 4')
  assert.deepEqual(derived.concurrencySources, { cargoJobs: 'machine', rustTestThreads: 'machine', nodeTestWorkers: 'machine' })
  assert.deepEqual(pick(resolveBuildPolicy({ build: {} }, { logical: 8, totalBytes: 16 * 2 ** 30 })), [2, 3, 2], 'RAM-bound')
  assert.deepEqual(pick(resolveBuildPolicy({ build: {} }, { logical: 4, totalBytes: 8 * 2 ** 30 })), [1, 2, 1], 'units round to the nearest, never below one')
  assert.deepEqual(pick(resolveBuildPolicy({ build: {} }, { logical: 2, totalBytes: 64 * 2 ** 30 })), [1, 1, 1], 'the desktop keeps two cores')
  const fallback = resolveBuildPolicy({ build: {} }, null)
  assert.deepEqual(pick(fallback), [2, 2, 2], 'an unknown machine keeps the historical two')
  assert.deepEqual(fallback.concurrencySources, { cargoJobs: 'default', rustTestThreads: 'default', nodeTestWorkers: 'default' })
  const pinned = resolveBuildPolicy({ build: { cargoJobs: 7 } }, machine)
  assert.deepEqual(pick(pinned), [7, 6, 4], 'a pinned key wins, the rest still derive')
  assert.equal(pinned.concurrencySources.cargoJobs, 'config')
  assert.equal(resolveBuildPolicy({ build: { nodeTestWorkers: undefined } }, machine).nodeTestWorkers, 4, 'an unset key is derived, not validated as a value')
  for (const [key, value] of [['cargoJobs', 0], ['rustTestThreads', 33], ['nodeTestWorkers', 1.5]]) {
    assert.throws(() => resolveBuildPolicy({ build: { [key]: value } }, machine), new RegExp(`build\\.${key}`))
  }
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

test('SDK workspace tests run with the policy thread count and require the current Cargo HMR executable', async t => {
  const policy = loadBuildPolicy(ROOT)
  const env = prepareEnvironment({ target: path.join(ROOT, 'target') }, policy)
  assert.equal(env.CARGO_BUILD_JOBS, String(policy.cargoJobs))
  assert.equal(env.RUST_TEST_THREADS, String(policy.rustTestThreads))
  assert.equal(env.CRABPAD_TEST_WORKERS, String(policy.nodeTestWorkers))
  assert.notEqual(policy.rustTestThreads, 1, 'Rust tests must not be forced to one thread')
  const legacy = prepareEnvironment({ target: path.join(ROOT, 'target') }, { minFreeMemoryMb: policy.minFreeMemoryMb })
  assert.equal(legacy.CARGO_BUILD_JOBS, '2', 'callers without a policy keep the historical two jobs')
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
    if (name === TEST_STAGES['rust-workspace-tests']) {
      io.onStdoutLine('running 1 test')
      io.onStdoutLine('test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s')
      io.onStdoutLine(JSON.stringify({ ...art, target: { name: 'other', kind: ['test'] } }))
      io.onStdoutLine(JSON.stringify(art))
    }
  } }
  const result = await runWorkspaceTests(target, runner, policy.rustTestThreads)
  assert.equal(result.executable, executable)
  assert.deepEqual({ binaries: result.binaries, passed: result.passed, failed: result.failed, ignored: result.ignored },
    { binaries: 1, passed: 5, failed: 0, ignored: 1 }, 'the libtest summary lines become the receipt counts')
  const rustTests = calls.find(([name]) => name === TEST_STAGES['rust-workspace-tests'])
  assert.ok(rustTests, 'the all-target workspace test step must run')
  assert.ok(rustTests[2].includes('--workspace'))
  assert.ok(rustTests[2].includes('--all-targets'))
  assert.ok(rustTests[2].includes(`--test-threads=${policy.rustTestThreads}`), 'the receipt command carries the policy thread count')
  assert.ok(rustTests[2].includes('--message-format=json-render-diagnostics'))
  // A run whose summary lines were not observed is not evidence.
  await assert.rejects(runWorkspaceTests(target, { async run(name, file, args, io) {
    io.onStdoutLine(JSON.stringify(art))
  } }), /no libtest summary/)
  for (const bad of [[], [{ ...art, executable: path.join(target, '..', 'stale.exe') }], [art, art]]) {
    await assert.rejects(runWorkspaceTests(target, { async run(name, file, args, io) {
      assert.equal(name, TEST_STAGES['rust-workspace-tests'], 'invalid artifacts must stop before packaging or verification')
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

test('build cleanup follows a linked target ancestor when the target is new (nothing to clean)', async t => {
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
    // Ancestors are the user's filesystem (mainstream path policy); only the deletion root and
    // linked entries inside it are refused (see clean-target tests).
    await clearTarget({ target: path.join(alias, 'new-target') }, runner)
    assert.deepEqual(calls, [], 'a missing target under a linked ancestor has nothing to clean')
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

// Behavior probe for the SDK test receipt: a passing run records it, a matching
// receipt skips the test stages, and any mismatch or --force runs them again.
test('SDK build records test state once and skips test stages only behind a matching receipt', async t => {
  const scratch = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'sdk-build-state-'))
  t.after(() => fs.rmSync(scratch, { recursive: true, force: true }))
  const root = path.join(scratch, 'repo')
  const directories = new Set(['.cargo', 'backend', 'assets/icons', 'assets/fonts', 'assets/licenses', 'ui/public/plugins', 'packages/crabpad-sdk'])
  for (const input of SDK_INPUTS) {
    const file = path.join(root, input)
    fs.mkdirSync(directories.has(input) ? file : path.dirname(file), { recursive: true })
    if (!directories.has(input)) fs.writeFileSync(file, `fixture ${input}\n`)
  }
  const paths = resolveSdkBuildPaths(root, {})
  const nativeTable = path.join(ROOT, 'backend/crates/crabpad-runtime/src/vline/native-styles.tbl')
  const naiveTable = path.join(ROOT, 'backend/crates/crabpad-runtime/src/vline/native-naive.tbl')
  const fakeRunner = (calls, threads = 2) => ({
    check() { calls.push('check') },
    async run(name, file, args, io = {}) {
      calls.push(name)
      if (name === '2 Rust release workspace') {
        fs.mkdirSync(path.join(paths.target, 'release'), { recursive: true })
        for (const exe of ['crabpad.exe', 'crabpad-tools.exe']) fs.writeFileSync(path.join(paths.target, 'release', exe), exe)
      } else if (name === '2b Generate native CSS table') {
        fs.mkdirSync(path.dirname(args[2]), { recursive: true })
        fs.writeFileSync(args[2], '{}\n')
        const generated = path.join(args[1], 'backend/crates/crabpad-runtime/src/vline/native-styles.tbl')
        fs.mkdirSync(path.dirname(generated), { recursive: true })
        fs.copyFileSync(nativeTable, generated)
      } else if (name === '2c Generate Naive CSS table') {
        const generated = path.join(args[args.indexOf('--out-root') + 1], 'crates/crabpad-runtime/src/vline/native-naive.tbl')
        fs.mkdirSync(path.dirname(generated), { recursive: true })
        fs.copyFileSync(naiveTable, generated)
      } else if (name === TEST_STAGES['rust-workspace-tests']) {
        assert.deepEqual([file, ...args], testCommands(threads)['rust-workspace-tests'], '收据必须钉住实际运行的完整 Rust 测试命令')
        io.onStdoutLine('test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s')
        const executable = path.join(paths.target, 'release', 'deps', 'starter_hmr-fixture.exe')
        fs.mkdirSync(path.dirname(executable), { recursive: true })
        fs.writeFileSync(executable, 'fixture')
        io.onStdoutLine(JSON.stringify({ reason: 'compiler-artifact', manifest_path: path.join(ROOT, 'backend/crates/crabpad-runtime/Cargo.toml'),
          target: { name: 'starter-hmr', kind: ['test'] }, profile: { test: true }, executable }))
      } else if (name === TEST_STAGES['sdk-node-tests']) {
        const journal = io.env.CRABPAD_NODE_TEST_JOURNAL
        fs.mkdirSync(path.dirname(journal), { recursive: true })
        fs.writeFileSync(journal, [
          { kind: 'file-end', file: 'a.test.cjs', status: 'PASS' },
          { kind: 'runner-summary', run: 'fixture-run', success: true, counts: { tests: 2, passed: 2, failed: 0 } },
        ].map(record => JSON.stringify(record)).join('\n') + '\n')
      } else if (name === '6 Export verified starter') {
        fs.mkdirSync(path.join(args[1], 'starter'), { recursive: true })
        fs.writeFileSync(path.join(args[1], 'README.md'), 'candidate\n')
      }
    },
  })
  const stateFile = testState.stateFile(root)
  const artifact = path.join(root, 'packages', '.artifacts', 'crabpad-sdk')
  const testStages = calls => calls.filter(name => name === TEST_STAGES['rust-workspace-tests'] || name === TEST_STAGES['sdk-node-tests'])
  const both = [TEST_STAGES['rust-workspace-tests'], TEST_STAGES['sdk-node-tests']]
  const covers = () => testState.covers(testState.load(root),
    testState.describe({ identity: testState.load(root)?.identity, toolchain: testState.toolchain(), commands: testCommands(2) })).ok

  // 1. No receipt: every stage runs and the passing run writes one.
  const first = []
  assert.equal(await runSdkBuild(paths, fakeRunner(first), { root }), true)
  assert.deepEqual(testStages(first), both)
  assert.equal(covers(), true, 'a passing run must leave a receipt that covers its inputs')
  const receipt = testState.load(root)
  assert.equal(receipt.families['rust-workspace-tests'].passed, 3)
  assert.equal(receipt.families['sdk-node-tests'].files, 1)
  assert.ok(fs.existsSync(path.join(artifact, 'sdk.manifest.json')))

  // 2. Receipt + valid artifact: nothing runs.
  const second = []
  assert.equal(await runSdkBuild(paths, fakeRunner(second), { root }), true)
  assert.deepEqual(second, [])

  // 3. Artifact missing: compile/export/publish run while the test stages stay skipped.
  fs.rmSync(artifact, { recursive: true, force: true })
  const third = []
  assert.equal(await runSdkBuild(paths, fakeRunner(third), { root }), true)
  assert.ok(third.includes('2 Rust release workspace') && third.includes('6 Export verified starter'))
  assert.deepEqual(testStages(third), [])
  assert.ok(fs.existsSync(path.join(artifact, 'sdk.manifest.json')))

  // 4. --force reruns the tests and rewrites the receipt.
  const forced = []
  assert.equal(await runSdkBuild(paths, fakeRunner(forced), { root, force: true }), true)
  assert.deepEqual(testStages(forced), both)

  // 5. A corrupt receipt runs the tests again.
  fs.writeFileSync(stateFile, '{ corrupt')
  const corrupt = []
  assert.equal(await runSdkBuild(paths, fakeRunner(corrupt), { root }), true)
  assert.deepEqual(testStages(corrupt), both)

  // 6. Any source identity change runs the tests again and re-keys the receipt.
  const before = testState.load(root).identity
  fs.appendFileSync(path.join(root, 'Cargo.toml'), '# changed\n')
  const changed = []
  assert.equal(await runSdkBuild(paths, fakeRunner(changed), { root }), true)
  assert.deepEqual(testStages(changed), both)
  assert.notEqual(testState.load(root).identity, before)

  // A non-default policy must change both the actual command and its recorded receipt.
  const policyChanged = []
  assert.equal(await runSdkBuild(paths, fakeRunner(policyChanged, 6), { root, rustTestThreads: 6 }), true)
  assert.deepEqual(testStages(policyChanged), both)
  assert.deepEqual(testState.load(root).families['rust-workspace-tests'].command, testCommands(6)['rust-workspace-tests'])
})
