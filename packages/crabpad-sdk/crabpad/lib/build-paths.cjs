'use strict'
const fs = require('node:fs')
const path = require('node:path')
const PROTECTED_SOURCE_DIRS = Object.freeze(['backend', 'ui', 'assets', 'docs', 'tools', 'templates', 'packages', 'tests', '.git', '.cargo', '.tmp'])

function inside(parent, candidate) {
  const relative = path.relative(parent, candidate)
  return relative === '' || (!relative.startsWith(`..${path.sep}`) && relative !== '..' && !path.isAbsolute(relative))
}

function samePath(a, b) {
  return path.resolve(a).toLowerCase() === path.resolve(b).toLowerCase()
}

function resolveBuildPaths(repositoryRoot, outputDirectory = '', env = process.env) {
  const root = path.resolve(repositoryRoot)
  const selected = env.CARGO_TARGET_DIR || 'target'
  const target = path.resolve(root, selected)
  const targetRoot = path.parse(target).root
  if (samePath(target, targetRoot) || samePath(target, root) || inside(target, root)) {
    throw new Error(`Build target cannot be a volume/repository root or an ancestor: ${target}`)
  }
  for (const name of PROTECTED_SOURCE_DIRS) {
    const source = path.join(root, name)
    if (inside(source, target)) throw new Error(`Build target cannot be inside source directory ${name}: ${target}`)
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

module.exports = { resolveBuildPaths, assertPlainTree, PROTECTED_SOURCE_DIRS }
