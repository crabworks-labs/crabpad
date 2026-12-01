#!/usr/bin/env node
'use strict'
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { resolveSdkBuildPaths, resolveApplicationBuildPaths, assertPlainTree } = require('../crabpad/lib/build-paths.cjs')
const { createRunner } = require('../build/build-pipeline.cjs')
const { MIN_FREE_MEMORY_MB: DEFAULT_MIN_FREE_MEMORY_MB } = require('../build/process-budget.cjs')
const { prepareEnvironment, runBuild, runSdkBuild } = require('../crabpad-build.cjs')
const { artifactDirectory } = require('../sdk-artifact.cjs')
const { withResourceLock } = require('../testing/resource-lock.cjs')
const { loadProjectConfig } = require('../project/project-config.cjs')

const ROOT = path.resolve(__dirname, '../../..')
const MAX_RUN_MS = 10 * 60 * 1000

function parseArgs(args) {
  // The installer is a default deliverable: --installer stays accepted (idempotent),
  // --no-installer is the explicit opt-out and --installer-probe adds a silent-install probe.
  const options = { sdk: false, installer: true, installerExplicit: false, probe: false, outDir: '', force: false }
  for (let i = 0; i < args.length; i++) {
    if (args[i] === '--sdk') { options.sdk = true; continue }
    if (args[i] === '--installer') { options.installer = true; options.installerExplicit = true; continue }
    if (args[i] === '--no-installer') { options.installer = false; options.installerExplicit = true; continue }
    if (args[i] === '--installer-probe') { options.probe = true; continue }
    if (args[i] === '--force') { options.force = true; continue }
    if (args[i] === '--test') continue // Existing callers already request full verification.
    if (args[i] === '--out-dir') {
      if (i + 1 >= args.length || !args[i + 1] || args[i + 1].startsWith('--')) throw new Error('--out-dir requires a value')
      options.outDir = args[++i]
      continue
    }
    throw new Error(`Unknown option: ${args[i]}`)
  }
  return options
}

function validateOptions(options) {
  if (options.sdk && (options.installerExplicit || options.probe || options.outDir)) throw new Error('--sdk uses a fixed SDK output; --installer/--no-installer/--installer-probe and --out-dir are application options')
  if (options.probe && !options.installer) throw new Error('--installer-probe needs the installer; drop --no-installer')
  if (options.force && !options.sdk) throw new Error('--force rebuilds and retests the SDK; it applies to --sdk only')
  return options
}

// Concurrency derivation, used only where the config pins no value. The memory reserve stays the
// guard; the formulas just pick a sensible starting point from the machine's RAM and cores:
//   cargoJobs       = RAM / 8 GiB  (rustc peaks around 1.5–2.5 GiB per job)
//   rustTestThreads = RAM / 5 GiB  (test binaries are lighter)
//   nodeTestWorkers = RAM / 8 GiB  (768 MiB heap plus the cargo/esbuild children a file spawns)
// Each is rounded to the nearest unit, capped at logical cores − 2 (the desktop keeps some room) and at its hard maximum.
// [key, GiB per unit, derived maximum, accepted config maximum]
const DERIVED = Object.freeze([['cargoJobs', 8, 8, 16], ['rustTestThreads', 5, 12, 32], ['nodeTestWorkers', 8, 8, 16]])

function detectMachine() {
  const logical = os.cpus().length
  const totalBytes = os.totalmem()
  if (!Number.isSafeInteger(logical) || logical < 1 || !Number.isFinite(totalBytes) || totalBytes <= 0) return null
  return { logical, totalBytes }
}

function deriveConcurrency(machine) {
  const gib = machine.totalBytes / 2 ** 30
  const coreCap = Math.max(1, machine.logical - 2)
  return Object.fromEntries(DERIVED.map(([key, gibPerUnit, max]) => [key, Math.min(max, coreCap, Math.max(1, Math.round(gib / gibPerUnit)))]))
}

function describeConcurrency(policy) {
  if (Object.values(policy.concurrencySources).every(source => source === 'config')) return 'from crabpad.config.cjs'
  return policy.machine ? `derived from ${policy.machine.logical} cores / ${(policy.machine.totalBytes / 2 ** 30).toFixed(1)} GiB` : 'default, machine unknown'
}

function resolveBuildPolicy(config, machine = detectMachine()) {
  const build = config.build || {}
  const maxRunMinutes = build.maxRunMinutes ?? MAX_RUN_MS / 60000
  const minFreeMemoryMb = build.minFreeMemoryMb ?? DEFAULT_MIN_FREE_MEMORY_MB
  if (!Number.isSafeInteger(maxRunMinutes) || maxRunMinutes < 1 || maxRunMinutes > MAX_RUN_MS / 60000) {
    throw new Error(`crabpad.config.cjs build.maxRunMinutes must be an integer from 1 to ${MAX_RUN_MS / 60000}`)
  }
  if (!Number.isSafeInteger(minFreeMemoryMb) || minFreeMemoryMb < DEFAULT_MIN_FREE_MEMORY_MB) {
    throw new Error(`crabpad.config.cjs build.minFreeMemoryMb must be an integer of at least ${DEFAULT_MIN_FREE_MEMORY_MB}`)
  }
  // A pinned value is validated; an unset one is derived from the machine, or falls back to the
  // historical 2 when the machine cannot be described. The memory reserve remains the guard.
  const derived = machine ? deriveConcurrency(machine) : null
  const concurrency = {}, concurrencySources = {}
  for (const [key, , , limit] of DERIVED) {
    const pinned = build[key] !== undefined && build[key] !== null
    const value = pinned ? build[key] : derived ? derived[key] : 2
    if (!Number.isSafeInteger(value) || value < 1 || value > limit) {
      throw new Error(`crabpad.config.cjs build.${key} must be an integer from 1 to ${limit}`)
    }
    concurrency[key] = value
    concurrencySources[key] = pinned ? 'config' : derived ? 'machine' : 'default'
  }
  return { maxRunMs: maxRunMinutes * 60000, minFreeMemoryMb, ...concurrency, concurrencySources, machine }
}

function loadBuildPolicy(root = ROOT) {
  const project = loadProjectConfig(root)
  return { ...project, ...resolveBuildPolicy(project.config) }
}

async function main(args = process.argv.slice(2)) {
  const options = validateOptions(parseArgs(args))
  const policy = loadBuildPolicy()
  const paths = options.sdk
    ? resolveSdkBuildPaths(ROOT)
    : resolveApplicationBuildPaths(ROOT, options.outDir)
  const env = prepareEnvironment(paths, policy)
  const budget = options.sdk ? null : policy.maxRunMs
  const runner = createRunner(ROOT, env, budget, policy.minFreeMemoryMb)
  const directory = path.dirname(artifactDirectory(ROOT))
  assertPlainTree(directory)
  fs.mkdirSync(directory, { recursive: true })
  const succeeded = await withResourceLock('workspace-build',
    () => options.sdk ? runSdkBuild(paths, runner, { force: options.force, rustTestThreads: policy.rustTestThreads, nodeTestWorkers: policy.nodeTestWorkers }) : runBuild(options, paths, runner), { directory, timeoutMs: 1 })
  if (!succeeded) throw new Error('Build stopped before completing all required stages')
  console.log(`\nBuild target: ${paths.target}`)
  if (!options.sdk) {
    const { productVersion, portableArchiveName, installerFileName } = require('../crabpad/lib/release-names.cjs')
    const version = productVersion(paths.productManifest)
    console.log(`Unpacked tree: ${paths.package}`)
    console.log(`Portable zip: ${path.join(paths.deliverables, portableArchiveName(version))}`)
    console.log(options.installer ? `Installer: ${path.join(paths.deliverables, installerFileName(version))}` : 'Installer: SKIPPED (--no-installer requested)')
    console.log(`Checksums: ${path.join(paths.deliverables, 'SHA256SUMS.txt')}`)
  }
  console.log(`Total elapsed: ${(runner.elapsedMs() / 1000).toFixed(1)}s; ${budget === null ? 'SDK has no overall deadline' : `maximum ${budget / 60000} minutes`}; system RAM reserve ${policy.minFreeMemoryMb} MiB; cargo jobs ${policy.cargoJobs}, Rust test threads ${policy.rustTestThreads}, Node test workers ${policy.nodeTestWorkers} (${describeConcurrency(policy)})`)
  return 0
}

if (require.main === module) {
  main().then(code => { process.exitCode = code }).catch(error => {
    console.error(`build-all: ${error.message}`)
    process.exitCode = error.code === 'RUN_DEADLINE' ? 124 : error.code === 'MEMORY_BUDGET' ? 125 : 1
  })
}

module.exports = { MAX_RUN_MS, DEFAULT_MIN_FREE_MEMORY_MB, parseArgs, validateOptions, resolveBuildPolicy, deriveConcurrency, detectMachine, loadBuildPolicy, main }
