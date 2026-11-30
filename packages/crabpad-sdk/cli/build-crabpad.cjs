#!/usr/bin/env node
'use strict'
const fs = require('node:fs')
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
  const options = { sdk: false, installer: false, outDir: '', force: false }
  for (let i = 0; i < args.length; i++) {
    if (args[i] === '--sdk') { options.sdk = true; continue }
    if (args[i] === '--installer') { options.installer = true; continue }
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
  if (options.sdk && (options.installer || options.outDir)) throw new Error('--sdk uses a fixed SDK output; --installer and --out-dir are application options')
  if (options.force && !options.sdk) throw new Error('--force rebuilds and retests the SDK; it applies to --sdk only')
  return options
}

function resolveBuildPolicy(config) {
  const build = config.build || {}
  const maxRunMinutes = build.maxRunMinutes ?? MAX_RUN_MS / 60000
  const minFreeMemoryMb = build.minFreeMemoryMb ?? DEFAULT_MIN_FREE_MEMORY_MB
  if (!Number.isSafeInteger(maxRunMinutes) || maxRunMinutes < 1 || maxRunMinutes > MAX_RUN_MS / 60000) {
    throw new Error(`crabpad.config.cjs build.maxRunMinutes must be an integer from 1 to ${MAX_RUN_MS / 60000}`)
  }
  if (!Number.isSafeInteger(minFreeMemoryMb) || minFreeMemoryMb < DEFAULT_MIN_FREE_MEMORY_MB) {
    throw new Error(`crabpad.config.cjs build.minFreeMemoryMb must be an integer of at least ${DEFAULT_MIN_FREE_MEMORY_MB}`)
  }
  return { maxRunMs: maxRunMinutes * 60000, minFreeMemoryMb }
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
    () => options.sdk ? runSdkBuild(paths, runner, { force: options.force }) : runBuild(options, paths, runner), { directory, timeoutMs: 1 })
  if (!succeeded) throw new Error('Build stopped before completing all required stages')
  console.log(`\nBuild target: ${paths.target}`)
  if (!options.sdk) console.log(`Runnable folder: ${paths.package}`)
  if (options.installer) console.log(`Installer directory: ${paths.installer}`)
  console.log(`Total elapsed: ${(runner.elapsedMs() / 1000).toFixed(1)}s; ${budget === null ? 'SDK has no overall deadline' : `maximum ${budget / 60000} minutes`}; system RAM reserve ${policy.minFreeMemoryMb} MiB`)
  return 0
}

if (require.main === module) {
  main().then(code => { process.exitCode = code }).catch(error => {
    console.error(`build-all: ${error.message}`)
    process.exitCode = error.code === 'RUN_DEADLINE' ? 124 : error.code === 'MEMORY_BUDGET' ? 125 : 1
  })
}

module.exports = { MAX_RUN_MS, DEFAULT_MIN_FREE_MEMORY_MB, parseArgs, validateOptions, resolveBuildPolicy, loadBuildPolicy, main }
