'use strict'
const fs = require('node:fs')
const path = require('node:path')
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
  return Object.freeze({
    root,
    target,
    bundles: path.join(target, 'bundles'),
    distribution,
    package: path.join(distribution, 'crabpad-vline'),
    installer: path.join(target, 'installer'),
    productManifest: path.join(root, 'backend', 'Cargo.toml'),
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

function assertPlainTree(directory) {
  const selected = path.resolve(directory)
  const root = path.parse(selected).root
  for (let current = selected; ; current = path.dirname(current)) {
    let info
    try { info = fs.lstatSync(current) } catch (error) {
      if (error.code !== 'ENOENT') throw error
      if (current === root) break
      continue
    }
    if (info.isSymbolicLink()) throw new Error(`Build path contains a link/reparse point: ${current}`)
    if (!info.isDirectory()) throw new Error(`Build path ancestor is not a directory: ${current}`)
    if (current === root) break
  }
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
