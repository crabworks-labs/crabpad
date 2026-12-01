'use strict'
const fs = require('node:fs')
const path = require('node:path')
const releaseNames = require('./release-names.cjs')
const SDK_BUILD_TARGET = 'packages/target'
const PROTECTED_SOURCE_DIRS = Object.freeze(['backend', 'ui', 'assets', 'docs', 'tools', 'templates', 'packages', 'tests', '.git', '.cargo', '.tmp'])

function inside(parent, candidate) {
  const relative = path.relative(parent, candidate)
  return relative === '' || (!relative.startsWith(`..${path.sep}`) && relative !== '..' && !path.isAbsolute(relative))
}

function samePath(a, b) {
  return path.resolve(a).toLowerCase() === path.resolve(b).toLowerCase()
}

function buildPaths(repositoryRoot, outputDirectory, env, scope) {
  const root = path.resolve(repositoryRoot)
  const sdk = scope === 'sdk'
  const selected = env.CARGO_TARGET_DIR || (sdk ? SDK_BUILD_TARGET : 'target')
  const target = path.resolve(root, selected)
  const targetRoot = path.parse(target).root
  if (samePath(target, targetRoot) || samePath(target, root) || inside(target, root)) {
    throw new Error(`Build target cannot be a volume/repository root or an ancestor: ${target}`)
  }
  const sdkTarget = path.join(root, SDK_BUILD_TARGET)
  const sdkTmp = path.join(sdkTarget, 'tmp')
  const isSdkTarget = path.relative(sdkTarget, target) === ''
  // The SDK suite exercises the same commands inside disposable fixture targets.
  const isSdkFixture = inside(sdkTmp, target) && path.relative(sdkTmp, target) !== ''
  const canUsePackages = (scope !== 'app' && isSdkTarget) || isSdkFixture
  for (const name of PROTECTED_SOURCE_DIRS) {
    const source = path.join(root, name)
    if (inside(source, target) && !(name === 'packages' && canUsePackages)) {
      throw new Error(`Build target cannot be inside source directory ${name}: ${target}`)
    }
  }
  if (sdk && inside(path.join(root, 'target'), target)) {
    throw new Error(`SDK build target cannot overlap the application target: ${target}`)
  }
  const distribution = outputDirectory
    ? path.resolve(root, outputDirectory)
    : path.join(target, 'dist-app')
  if (!inside(target, distribution) || samePath(target, distribution)) throw new Error(`Package output must be under selected target as a child: ${distribution}`)
  for (const name of ['release', 'bundles']) {
    const input = path.join(target, name)
    if (inside(input, distribution)) throw new Error(`Package output overlaps build input ${name}: ${distribution}`)
  }
  const productManifest = path.join(root, 'backend', 'Cargo.toml')
  return Object.freeze({
    root,
    target,
    bundles: path.join(target, 'bundles'),
    distribution,
    // The application package folder carries the product version. It is resolved lazily because
    // cleanup and verification callers pass fixture roots that have no backend/Cargo.toml and never
    // package anything; the application scope fails loudly on first use when the manifest is gone.
    get package() {
      return path.join(distribution, releaseNames.packageName(releaseNames.productVersion(productManifest)))
    },
    installer: path.join(target, 'installer'),
    // Finished deliverables (portable zip + Setup exe + SHA256SUMS.txt) are moved here next to
    // the staged executables by publish-release.cjs; package output itself never lives here.
    deliverables: path.join(target, 'release'),
    productManifest,
  })
}

function resolveApplicationBuildPaths(repositoryRoot, outputDirectory = '', env = process.env) {
  return buildPaths(repositoryRoot, outputDirectory, env, 'app')
}

function resolveSdkBuildPaths(repositoryRoot, env = process.env) {
  return buildPaths(repositoryRoot, '', env, 'sdk')
}

function resolveVerificationBuildPaths(repositoryRoot, env = process.env) {
  return buildPaths(repositoryRoot, '', env, 'verify')
}

// Refuses linked entries inside the tree (a deletion or publish must never follow them); the
// tree's own ancestors are the user's filesystem and are followed as laid out.
function assertPlainTree(directory) {
  const selected = path.resolve(directory)
  if (!fs.existsSync(selected)) return
  const visit = current => {
    const info = fs.lstatSync(current)
    if (info.isSymbolicLink()) throw new Error(`Build directory contains a link/reparse point: ${current}`)
    if (!info.isDirectory()) return
    for (const name of fs.readdirSync(current)) visit(path.join(current, name))
  }
  visit(selected)
}

module.exports = { resolveApplicationBuildPaths, resolveSdkBuildPaths, resolveVerificationBuildPaths, assertPlainTree }
