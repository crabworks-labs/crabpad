'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { nestedCargoBudget } = require('../../testing/test-runner.cjs')
const { pruneStaleCargoArtifacts } = require('../../crabpad/build/clean-target.cjs')
const { cleanupSdkOutputs } = require('../../crabpad-build.cjs')
const { testTempRoot } = require('../helpers/project-temp.cjs')

const ROOT = path.resolve(__dirname, '../../../..')

// Guard against proliferating top-level Cargo integration test binaries (historically 104 release
// executables). Only targets explicitly invoked via `--test <name>` or single-suite crates may
// live at the top level of `tests/`; all other integration tests belong under a consolidated suite
// directory such as `tests/contracts/main.rs`.
const ALLOWED_TOP_LEVEL_TESTS = Object.freeze({
  'backend/crates/crabpad-runtime/tests': ['component-tree.rs', 'render-pipeline.rs', 'starter-hmr.rs'],
  'backend/crates/crabpad-stylec/tests': [],
  'backend/tests': [],
})

test('Rust integration tests stay consolidated to prevent release link-time and RAM explosion', () => {
  for (const [relativeDir, allowed] of Object.entries(ALLOWED_TOP_LEVEL_TESTS)) {
    const dir = path.join(ROOT, relativeDir)
    assert.ok(fs.existsSync(dir), `expected test directory: ${relativeDir}`)
    const topLevel = fs.readdirSync(dir, { withFileTypes: true })
      .filter(entry => entry.isFile() && entry.name.endsWith('.rs'))
      .map(entry => entry.name)
      .sort()
    assert.deepEqual(
      topLevel,
      [...allowed].sort(),
      `${relativeDir} has unexpected top-level integration test .rs files; move them into the consolidated suite module (e.g. contracts/main.rs) instead of adding another linked test binary`,
    )
  }
})

test('Node test runner caps nested Cargo concurrency when multiple workers run in parallel', () => {
  assert.deepEqual(nestedCargoBudget(1, { CARGO_BUILD_JOBS: '4', RUST_TEST_THREADS: '6' }), {
    cargoJobs: '4',
    rustTestThreads: '6',
  })
  assert.deepEqual(nestedCargoBudget(4, { CARGO_BUILD_JOBS: '4', RUST_TEST_THREADS: '6' }), {
    cargoJobs: '1',
    rustTestThreads: '6',
  })
  assert.deepEqual(nestedCargoBudget(2, { CARGO_BUILD_JOBS: '4', RUST_TEST_THREADS: '6' }), {
    cargoJobs: '2',
    rustTestThreads: '6',
  })
  assert.deepEqual(nestedCargoBudget(8, { CARGO_BUILD_JOBS: '4', RUST_TEST_THREADS: '6' }), {
    cargoJobs: '1',
    rustTestThreads: '6',
  })
})

test('Inno Setup script avoids lzma2/max solid compression over high-entropy ASR weights', () => {
  const iss = fs.readFileSync(path.join(ROOT, 'packages/crabpad-sdk/crabpad/package/crabpad-vline.iss'), 'utf8')
  assert.match(iss, /^Compression=lzma2\/fast$/m, 'installer must use lzma2/fast instead of lzma2/max')
  assert.match(iss, /^SolidCompression=no$/m, 'installer must disable solid compression')
  assert.match(iss, /asr\\\*.*nocompression/s, 'high-entropy ASR weights must use nocompression')
})

test('Workspace Cargo.toml defines strict lints and stripped release profile inherited by every crate', () => {
  const rootToml = fs.readFileSync(path.join(ROOT, 'Cargo.toml'), 'utf8')
  assert.match(rootToml, /\[workspace\.lints\.rust\][\s\S]*warnings\s*=\s*"deny"/, 'root Cargo.toml must deny warnings')
  assert.match(rootToml, /\[profile\.release\][\s\S]*debug\s*=\s*0/, 'release profile must disable debug info')
  assert.match(rootToml, /\[profile\.release\][\s\S]*strip\s*=\s*"debuginfo"/, 'release profile must strip debuginfo')

  const manifests = [
    path.join(ROOT, 'backend/Cargo.toml'),
    ...fs.readdirSync(path.join(ROOT, 'backend/crates'), { withFileTypes: true })
      .filter(entry => entry.isDirectory())
      .map(entry => path.join(ROOT, 'backend/crates', entry.name, 'Cargo.toml')),
  ]
  for (const manifest of manifests) {
    const text = fs.readFileSync(manifest, 'utf8')
    assert.match(text, /\[lints\][\s\S]*workspace\s*=\s*true/, `${path.relative(ROOT, manifest)} must inherit workspace lints`)
  }
})

test('Detached source package test reuses tools-tests cache with debug=0 instead of cold release rebuilds', () => {
  const source = fs.readFileSync(path.join(ROOT, 'packages/crabpad-sdk/tests/runtime/runtime-source-package.test.cjs'), 'utf8')
  assert.match(source, /tools-tests['"],\s*['"]source-package/, 'detached compilation must reuse tools-tests/source-package cache')
  assert.doesNotMatch(source, /'test',\s*'--offline',\s*'--release'/, 'detached compilation must not cold-compile 200+ crates in release mode')
  assert.match(source, /\[profile\.dev\]\\ndebug = 0/, 'detached dev profile must disable debug info to cap disk and RAM usage')
})

test('SDK cache hygiene prunes stale hashed Cargo generations and reclaims disposable outputs', t => {
  const scratch = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'sdk-hygiene-'))
  t.after(() => fs.rmSync(scratch, { recursive: true, force: true }))
  const deps = path.join(scratch, 'release', 'deps')
  const toolsTests = path.join(scratch, 'tools-tests', 'runtime', 'release', 'deps')
  const tmpDir = path.join(scratch, 'tmp')
  fs.mkdirSync(deps, { recursive: true })
  fs.mkdirSync(toolsTests, { recursive: true })
  fs.mkdirSync(tmpDir, { recursive: true })

  const oldExe = path.join(deps, 'contracts-0000000000000001.exe')
  const newExe = path.join(deps, 'contracts-0000000000000002.exe')
  const plainFile = path.join(deps, 'README.txt')
  const oldRlib = path.join(toolsTests, 'libwgpu-aaaaaaaaaaaaaaaa.rlib')
  const newRlib = path.join(toolsTests, 'libwgpu-bbbbbbbbbbbbbbbb.rlib')
  fs.writeFileSync(oldExe, 'old-exe')
  fs.writeFileSync(newExe, 'new-exe')
  fs.writeFileSync(plainFile, 'keep')
  fs.writeFileSync(oldRlib, 'old-rlib')
  fs.writeFileSync(newRlib, 'new-rlib')
  fs.writeFileSync(path.join(tmpDir, 'fixture.bin'), 'temp')
  const earlier = new Date(Date.now() - 60_000)
  fs.utimesSync(oldExe, earlier, earlier)
  fs.utimesSync(oldRlib, earlier, earlier)

  // Without RUSTC_WRAPPER: tmp/ is removed, stale hashed generations are pruned, tools-tests/ stays warm.
  const withoutWrapper = cleanupSdkOutputs(scratch, {})
  assert.deepEqual(withoutWrapper.removed, ['tmp'])
  assert.equal(withoutWrapper.pruned.removed, 2)
  assert.equal(fs.existsSync(tmpDir), false)
  assert.equal(fs.existsSync(oldExe), false)
  assert.equal(fs.existsSync(newExe), true)
  assert.equal(fs.existsSync(plainFile), true)
  assert.equal(fs.existsSync(oldRlib), false)
  assert.equal(fs.existsSync(newRlib), true)
  assert.equal(fs.existsSync(path.join(scratch, 'tools-tests')), true)

  // With RUSTC_WRAPPER (e.g. sccache): tools-tests/ is also reclaimed after publish.
  const withWrapper = cleanupSdkOutputs(scratch, { RUSTC_WRAPPER: 'sccache' })
  assert.deepEqual(withWrapper.removed, ['tools-tests'])
  assert.equal(fs.existsSync(path.join(scratch, 'tools-tests')), false)
  assert.equal(pruneStaleCargoArtifacts(scratch).removed, 0)
})
