'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { assertPlainTree, resolveApplicationBuildPaths } = require('./crabpad/lib/build-paths.cjs')
const { pruneStaleCargoArtifacts } = require('./crabpad/build/clean-target.cjs')
const { createRunner, runBuildPipeline } = require('./build/build-pipeline.cjs')
const { MIN_FREE_MEMORY_MB } = require('./build/process-budget.cjs')
const { artifactDirectory, sourceIdentity, loadArtifact, stageProduct, publishArtifact } = require('./sdk-artifact.cjs')
const testState = require('./crabpad/lib/sdk-test-state.cjs')

const ROOT = path.resolve(__dirname, '../..')
const HMR_EXE_ENV = 'CRABPAD_WORKSPACE_HMR_EXE'
// Concurrency comes from the build policy (crabpad.config.cjs). The receipt records the exact
// command, so a thread-count change reruns that stage instead of being covered by an old receipt.
const rustTestArgs = threads => Object.freeze(['test', '--offline', '--locked', '--release', '--workspace', '--all-targets',
  '--message-format=json-render-diagnostics', '--', `--test-threads=${threads}`])
// A test receipt only skips the stage whose exact command it recorded.
const testCommands = threads => Object.freeze({
  'rust-workspace-tests': Object.freeze(['cargo', ...rustTestArgs(threads)]),
  'sdk-node-tests': Object.freeze(['node', 'crabpad/check/test.cjs', 'sdk']),
})
const TEST_STAGES = Object.freeze({ 'rust-workspace-tests': '3 Rust workspace tests', 'sdk-node-tests': '5 SDK Node tests' })

function prepareEnvironment(paths, { minFreeMemoryMb = MIN_FREE_MEMORY_MB, cargoJobs = 2, rustTestThreads = 2, nodeTestWorkers = 2,
  sourceEnvironment = process.env } = {}) {
  const tmp = path.join(paths.target, 'tmp')
  const inherited = Object.fromEntries(Object.entries(sourceEnvironment).filter(([key]) => key.toUpperCase() !== HMR_EXE_ENV))
  const rustflags = inherited.RUSTFLAGS || ''
  const plainFlags = rustflags.trim().split(/\s+/).filter(Boolean)
  const encodedFlags = inherited.CARGO_ENCODED_RUSTFLAGS
    ? inherited.CARGO_ENCODED_RUSTFLAGS.split('\x1f').filter(Boolean)
    : plainFlags
  const allFlags = [...plainFlags, ...encodedFlags]
  if (allFlags.some(flag => flag === '--cap-lints' || flag.startsWith('--cap-lints=')
      || flag === '--force-warn' || flag.startsWith('--force-warn='))) {
    throw new Error('Rust lint flags cannot include --cap-lints or --force-warn when strict warnings are required')
  }
  // Deny emitted lints while preserving scoped allowances in generated Rust code.
  const strictRustflags = [...plainFlags, '--deny', 'warnings'].join(' ')
  const strictEncodedRustflags = [...encodedFlags, '--deny', 'warnings'].join('\x1f')
  return {
    ...inherited,
    RUSTFLAGS: strictRustflags,
    CARGO_ENCODED_RUSTFLAGS: strictEncodedRustflags,
    CARGO_TARGET_DIR: paths.target,
    CARGO_BUILD_JOBS: String(cargoJobs),
    RUST_TEST_THREADS: String(rustTestThreads),
    CRABPAD_TEST_WORKERS: String(nodeTestWorkers),
    CRABPAD_MIN_FREE_MEMORY_MB: String(minFreeMemoryMb),
    CRABPAD_TEST_TMP: tmp,
    TEMP: tmp,
    TMP: tmp,
  }
}

async function runWorkspaceTests(target, runner, threads = 2) {
  const artifacts = []
  const totals = { binaries: 0, passed: 0, failed: 0, ignored: 0 }
  const manifest = path.join(ROOT, 'backend', 'crates', 'crabpad-runtime', 'Cargo.toml')
  const deps = path.join(target, 'release', 'deps')
  await runner.run(TEST_STAGES['rust-workspace-tests'], 'cargo', [...rustTestArgs(threads)], {
    // libtest prints one summary line per test binary on stdout; those lines
    // become the receipt counts, so a run that produced none is not evidence.
    onStdoutLine(line) {
      const summary = /^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;/.exec(line)
      if (summary) {
        totals.binaries += 1
        totals.passed += Number(summary[1])
        totals.failed += Number(summary[2])
        totals.ignored += Number(summary[3])
        return
      }
      if (!line.startsWith('{')) return
      let record
      try { record = JSON.parse(line) } catch { return }
      if (record.reason !== 'compiler-artifact' || typeof record.manifest_path !== 'string' ||
          path.relative(manifest, record.manifest_path) !== '' || record.target?.name !== 'starter-hmr' ||
          !record.target.kind?.includes('test') || record.profile?.test !== true) return
      artifacts.push(record.executable)
    },
  })
  if (artifacts.length !== 1) throw new Error(`Expected one Cargo starter-hmr executable, found ${artifacts.length}`)
  const [file] = artifacts
  if (typeof file !== 'string' || !path.isAbsolute(file) || path.relative(deps, path.dirname(file)) !== '' ||
      !fs.lstatSync(file, { throwIfNoEntry: false })?.isFile() || path.relative(file, fs.realpathSync(file)) !== '') {
    throw new Error(`Invalid Cargo starter-hmr executable in selected target: ${file}`)
  }
  if (totals.binaries === 0) throw new Error('Rust workspace tests printed no libtest summary; no test state recorded')
  return { executable: file, ...totals }
}

async function clearTarget(paths, runner, scope) {
  if (!fs.existsSync(paths.target)) {
    assertPlainTree(paths.target) // Validate every existing ancestor even when the selected leaf is new.
    return
  }
  const mode = scope === 'sdk' ? '--fresh-sdk' : '--fresh-app'
  await runner.run('0a Clean previous build outputs', process.execPath,
    [path.join(__dirname, 'crabpad/build/clean-target.cjs'), mode], { env: { CARGO_TARGET_DIR: paths.target } })
}

function assertGeneratedTableMatches(label, checkedIn, generated) {
  const expected = fs.readFileSync(checkedIn)
  const actual = fs.readFileSync(generated)
  if (!actual.equals(expected)) {
    throw new Error(`${label} table differs: ${checkedIn}; regenerated copy: ${generated}. Regenerate the checked-in table before release.`)
  }
  console.log(`${label}: generated table matches the checked-in bytes`)
}

async function verifyStyleTables(target, runner) {
  const scratch = fs.mkdtempSync(path.join(target, 'tmp', 'style-tables-'))
  const vline = path.join('crates', 'crabpad-runtime', 'src', 'vline')
  const checkedIn = path.join(ROOT, 'backend', vline)
  const nativeOutput = path.join(scratch, 'backend', vline)
  const tools = path.join(target, 'release', 'crabpad-tools.exe')
  fs.cpSync(path.join(ROOT, 'ui', 'src'), path.join(scratch, 'ui', 'src'), { recursive: true })
  fs.mkdirSync(nativeOutput, { recursive: true })

  await runner.run('2b Generate native CSS table', tools, ['styles', scratch, path.join(target, 'native-styles.json'), '--root', ROOT])
  assertGeneratedTableMatches('Native CSS', path.join(checkedIn, 'native-styles.tbl'), path.join(nativeOutput, 'native-styles.tbl'))
  await runner.run('2c Generate Naive CSS table', process.execPath, [
    path.join(ROOT, 'packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs'), ROOT, '--out-root', scratch, '--tools', tools,
  ])
  assertGeneratedTableMatches('Naive CSS', path.join(checkedIn, 'native-naive.tbl'), path.join(scratch, vline, 'native-naive.tbl'))
}

const sdkScript = name => path.join(__dirname, name)
const node = (name, script, ...args) => ({ name, command: process.execPath, args: [sdkScript(script), ...args] })

// After a verified SDK artifact is published, drop disposable tmp/ fixtures and prune stale
// content-hashed artifacts in deps/. When a shared compiler cache (RUSTC_WRAPPER, e.g. sccache)
// is active, also reclaim the multi-GB tools-tests/ sub-targets since dependencies reload from
// the bounded global cache on the next rebuild.
function cleanupSdkOutputs(target, env = process.env) {
  const removed = []
  const tmpDir = path.join(target, 'tmp')
  if (fs.existsSync(tmpDir)) {
    assertPlainTree(tmpDir)
    fs.rmSync(tmpDir, { recursive: true, force: true })
    removed.push('tmp')
  }
  const hasSharedCache = Boolean((env.RUSTC_WRAPPER || '').trim())
  const toolsTests = path.join(target, 'tools-tests')
  if (hasSharedCache && fs.existsSync(toolsTests)) {
    assertPlainTree(toolsTests)
    fs.rmSync(toolsTests, { recursive: true, force: true })
    removed.push('tools-tests')
  }
  const pruned = pruneStaleCargoArtifacts(target)
  return { removed, pruned, hasSharedCache }
}

// Test stages run unless the on-disk receipt covers this exact source identity,
// toolchain and command set; only a passing stage writes one. When the receipt
// covers everything and the published artifact is still valid, nothing runs.
async function runSdkBuild(paths, runner, { force = false, root = ROOT, rustTestThreads = 2, nodeTestWorkers = 2 } = {}) {
  const { target } = paths
  const identity = sourceIdentity(root)
  const commands = testCommands(rustTestThreads)
  const current = testState.describe({ identity, toolchain: testState.toolchain(), commands })
  const stateFile = testState.stateFile(root)
  let state = force ? null : testState.load(root)
  // The previous passing run's per-file durations drive longest-first scheduling of the Node stage.
  const previousDurations = state?.families?.['sdk-node-tests']?.durations
  const verdict = testState.covers(state, current)
  if (verdict.ok && !force) {
    let artifact = null
    try { artifact = loadArtifact(artifactDirectory(root), identity) } catch (error) { console.log(`SDK artifact needs a rebuild: ${error.message}`) }
    if (artifact) {
      console.log(`\nSDK verified: up to date at ${artifact.directory}`)
      for (const family of testState.FAMILIES) {
        console.log(`  ${TEST_STAGES[family]}: skipped; verified ${verdict.families[family].verifiedAt} by ${stateFile} (${testState.summary(verdict.families[family])})`)
      }
      console.log(`  identity ${identity.slice(0, 12)}; node ${current.toolchain.node}; ${current.toolchain.rustc}; ${current.toolchain.cargo}`)
      console.log('Clean, compile, tests, export and publish skipped. Use npm run sdk:build -- --force to rebuild and rerun the tests.')
      return true
    }
  } else {
    console.log(`SDK test state not usable (${verdict.reason}); running every test stage.`)
    state = testState.begin(current)
  }
  const skipTests = verdict.ok
  let seed, hmrExe
  const testStage = async (family, run) => {
    const name = TEST_STAGES[family]
    if (skipTests) {
      const entry = verdict.families[family]
      console.log(`\n=== [${name}] ===\n--- [${name}] SKIPPED: verified ${entry.verifiedAt} by ${stateFile} (${testState.summary(entry)})`)
      return null
    }
    const result = await run()
    testState.save(root, testState.record(state, family, { command: commands[family], ...result }))
    console.log(`SDK test state recorded: ${family} -> ${stateFile}`)
    return result
  }
  return runBuildPipeline([
    () => clearTarget(paths, runner, 'sdk'),
    () => { fs.mkdirSync(path.join(target, 'tmp'), { recursive: true }) },
    node('1 Frontend fixtures for SDK tests', 'crabpad/build/build-ui.cjs'),
    { name: '2 Rust release workspace', command: 'cargo', args: ['build', '--offline', '--locked', '--release', '--workspace'] },
    () => verifyStyleTables(target, runner),
    () => testStage('rust-workspace-tests', async () => {
      const { executable, ...totals } = await runWorkspaceTests(target, runner, rustTestThreads)
      hmrExe = executable
      return totals
    }),
    node('4 Seal bundle manifest', 'crabpad/build/seal-bundles.cjs'),
    () => testStage('sdk-node-tests', async () => {
      const journal = path.join(target, 'verify', 'sdk-node-test-files.jsonl')
      const order = path.join(target, 'verify', 'node-test-order.json')
      if (previousDurations && typeof previousDurations === 'object' && !Array.isArray(previousDurations)) {
        fs.mkdirSync(path.dirname(order), { recursive: true })
        fs.writeFileSync(order, JSON.stringify(previousDurations))
      }
      await runner.run(TEST_STAGES['sdk-node-tests'], process.execPath, [sdkScript('crabpad/check/test.cjs'), 'sdk'], { env: {
        [HMR_EXE_ENV]: hmrExe, CRABPAD_NODE_TEST_JOURNAL: journal,
        ...(previousDurations && typeof previousDurations === 'object' && !Array.isArray(previousDurations) ? { CRABPAD_NODE_TEST_ORDER: order } : {}),
      } })
      const summary = testState.nodeJournalSummary(journal)
      if (!summary || summary.counts.failed !== 0) throw new Error('SDK Node tests exited 0 without a passing runner summary; no test state recorded')
      return { failed: 0, passed: summary.counts.passed, files: summary.files, run: summary.run, journal: summary.sha256, durations: summary.durations }
    }),
    async () => {
      seed = path.join(target, 'tmp', 'sdk-export')
      await runner.run('6 Export verified starter', process.execPath, [sdkScript('cli/package-sdk.cjs'), seed])
      if (sourceIdentity(root) !== identity) throw new Error('SDK sources changed during verification; rerun npm run sdk:build')
    },
    () => {
      const destination = publishArtifact(root, seed, path.join(target, 'release'), identity,
        () => runner.check('publish verified SDK'))
      console.log(`SDK verified: ${destination}`)
    },
    () => {
      const cleaned = cleanupSdkOutputs(target)
      const parts = []
      if (cleaned.removed.length) parts.push(`removed ${cleaned.removed.join('/')}`)
      if (cleaned.pruned.removed) parts.push(`pruned ${cleaned.pruned.removed} stale deps (${(cleaned.pruned.freedBytes / 1048576).toFixed(1)} MB)`)
      if (parts.length) console.log(`SDK cache hygiene: ${parts.join('; ')}`)
      if (skipTests) console.log(`SDK tests skipped by ${stateFile} for unchanged inputs; use npm run sdk:build -- --force to rerun them.`)
      else console.log(`SDK test state written: ${stateFile} (identity ${identity.slice(0, 12)})`)
    },
  ], runner)
}

async function prepareApplication() {
  const paths = resolveApplicationBuildPaths(ROOT)
  const artifact = loadArtifact(artifactDirectory(ROOT), sourceIdentity(ROOT))
  const reserve = Number(process.env.CRABPAD_MIN_FREE_MEMORY_MB || MIN_FREE_MEMORY_MB)
  await clearTarget(paths, createRunner(ROOT, process.env, null, reserve), 'app')
  fs.mkdirSync(path.join(paths.target, 'tmp'), { recursive: true })
  stageProduct(artifact, paths.target)
}

function runBuild(options, paths, runner) {
  const { target } = paths
  const outputArgs = options.outDir ? ['--out-dir', options.outDir] : []
  const steps = [
    node('0 Validate SDK and prepare application target', 'crabpad-build.cjs', '--prepare-app'),
    node('1 Frontend bundles', 'crabpad/build/build-ui.cjs'),
    () => verifyStyleTables(target, runner),
    node('3 Seal bundle manifest', 'crabpad/build/seal-bundles.cjs'),
    () => runner.run('4 Application verification', process.execPath, [sdkScript('crabpad/check/verify.cjs')], { env: {
      // Let verification write its verdict before the process-tree deadline.
      CRABPAD_VERIFY_TIMEOUT_MS: String(Math.max(1, runner.remainingMs() - 2500)),
    } }),
    node('5 Package application folder and zip', 'crabpad/package/package-app.cjs', ...outputArgs),
  ]
  if (options.installer !== false) steps.push(node('6 Build Inno Setup installer', 'crabpad/package/build-installer-vline.cjs', ...outputArgs))
  steps.push(node('7 Publish release deliverables', 'crabpad/package/publish-release.cjs', ...outputArgs,
    ...(options.installer === false ? ['--no-installer'] : [])))
  if (options.probe) steps.push(node('8 Verify installer by silent install', 'crabpad/package/verify-installer-vline.cjs', ...outputArgs))
  return runBuildPipeline(steps, runner)
}

if (require.main === module) {
  if (process.argv.length !== 3 || process.argv[2] !== '--prepare-app') {
    console.error('Use npm run release or npm run sdk:build')
    process.exitCode = 1
  } else {
    prepareApplication().catch(error => {
      console.error(error.message)
      process.exitCode = error.code === 'MEMORY_BUDGET' ? 125 : 1
    })
  }
}

module.exports = { prepareEnvironment, clearTarget, cleanupSdkOutputs, assertGeneratedTableMatches, verifyStyleTables, runWorkspaceTests, runSdkBuild, runBuild, testCommands, TEST_STAGES, rustTestArgs }
