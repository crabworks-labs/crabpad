#!/usr/bin/env node
'use strict'
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { resolveApplicationBuildPaths, assertPlainTree } = require('../lib/build-paths.cjs')
const { productVersion, portableArchiveName, installerFileName } = require('../lib/release-names.cjs')
const { PACKAGE_BUNDLES } = require('./package-app.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
// Heuristic floor for "did the payload really get embedded": a Setup that lost its payload is a
// few MB, while the same tree compressed by ISCC stays in the portable zip's ballpark.
const SETUP_SIZE_FLOOR = 0.4
const REQUIRED_PAYLOAD = Object.freeze(['crabpad.exe', ...PACKAGE_BUNDLES, 'assets.manifest.json', 'README.md',
  // The application package ships its third-party license inventory (inventory + originals + NOTICES).
  'third-party/inventory.json', 'third-party/NOTICES.md'])
const PAYLOAD_FAMILIES = Object.freeze([
  ['fonts/', /\.ttf$|\.otf$/i, 'font files'],
  ['plugins/', /plugin\.json$/i, 'plugin manifests'],
  ['asr/', /./, 'speech model assets'],
])

function safeHomedir() {
  try { return os.homedir() } catch { return null }
}

// Inno Setup 6's per-user install location is the first candidate; shells that leave
// LOCALAPPDATA empty (agent sandboxes) must not report an installed compiler as missing.
function isccCandidates(env = process.env, { homedir = safeHomedir() } = {}) {
  return [
    env.LOCALAPPDATA && path.join(env.LOCALAPPDATA, 'Programs', 'Inno Setup 6', 'ISCC.exe'),
    homedir && path.join(homedir, 'AppData', 'Local', 'Programs', 'Inno Setup 6', 'ISCC.exe'),
    env['ProgramFiles(x86)'] && path.join(env['ProgramFiles(x86)'], 'Inno Setup 6', 'ISCC.exe'),
    env.ProgramFiles && path.join(env.ProgramFiles, 'Inno Setup 6', 'ISCC.exe'),
  ].filter(Boolean)
}

function findIscc(env = process.env, options = {}) {
  return isccCandidates(env, options).find(file => fs.existsSync(file)) || null
}

function walkFiles(directory) {
  const files = []
  const visit = (current, prefix) => {
    for (const entry of fs.readdirSync(current, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const relative = prefix ? `${prefix}/${entry.name}` : entry.name
      if (entry.isDirectory()) visit(path.join(current, entry.name), relative)
      else files.push(relative)
    }
  }
  visit(directory, '')
  return files
}

// Structural gate for "the Setup carries the whole package as embedded payload": the expected
// payload is the package tree minus Data\ (the .iss excludes it the same way). It cannot prove
// what ISCC compressed; verify-installer-vline.cjs does that by installing silently.
function verifyInstallerPayload(packageDir, setupPath, zipPath) {
  assertPlainTree(packageDir)
  const all = walkFiles(packageDir)
  const payload = all.filter(relative => !relative.startsWith('Data/'))
  const present = new Set(payload)
  const missing = REQUIRED_PAYLOAD.filter(relative => !present.has(relative))
  if (missing.length) throw new Error(`Installer payload is missing required package files: ${missing.join(', ')}`)
  for (const [family, pattern, label] of PAYLOAD_FAMILIES) {
    if (!payload.some(relative => relative.startsWith(family) && pattern.test(relative))) {
      throw new Error(`Installer payload has no ${label} under ${family}`)
    }
  }
  const setup = fs.lstatSync(setupPath, { throwIfNoEntry: false })
  if (!setup?.isFile() || setup.isSymbolicLink()) throw new Error(`Installer is missing or not a plain file: ${setupPath}`)
  const zip = fs.lstatSync(zipPath, { throwIfNoEntry: false })
  if (!zip?.isFile()) throw new Error(`Portable archive is missing; run package-app first: ${zipPath}`)
  const floor = Math.floor(zip.size * SETUP_SIZE_FLOOR)
  if (setup.size < floor) {
    throw new Error(`Installer is only ${(setup.size / 1048576).toFixed(1)} MB, below ${SETUP_SIZE_FLOOR}x the portable zip `
      + `(${(floor / 1048576).toFixed(1)} MB); the payload was probably not embedded`)
  }
  return { files: payload.length, excluded: all.length - payload.length, setupSize: setup.size, zipSize: zip.size }
}

function parseArgs(args) {
  let outDir = ''
  for (let i = 0; i < args.length; i++) {
    if (args[i] !== '--out-dir') throw new Error(`Unknown option: ${args[i]}`)
    if (i + 1 >= args.length || !args[i + 1] || args[i + 1].startsWith('--')) throw new Error('--out-dir requires a value')
    outDir = args[++i]
  }
  return { outDir }
}

function buildInstaller(options = {}) {
  const paths = resolveApplicationBuildPaths(ROOT, options.outDir || '', process.env)
  const version = productVersion(paths.productManifest)
  const iscc = options.iscc || findIscc()
  if (!iscc) {
    throw new Error(`Inno Setup 6 ISCC.exe was not found; looked in:\n  ${isccCandidates().join('\n  ')}\n`
      + 'Install Inno Setup 6 (a per-user install lands in %LOCALAPPDATA%\\Programs\\Inno Setup 6) '
      + 'or run npm run release -- --no-installer')
  }
  const exe = path.join(paths.package, 'crabpad.exe')
  const manifest = path.join(paths.package, 'assets.manifest.json')
  if (!fs.existsSync(exe)) throw new Error(`Packaged executable is missing: ${exe}; run node packages/crabpad-sdk/crabpad/package/package-app.cjs`)
  if (!fs.existsSync(manifest)) throw new Error(`Package asset manifest is missing: ${manifest}; run node packages/crabpad-sdk/crabpad/package/package-app.cjs`)
  const icon = path.join(ROOT, 'assets', 'crabpad.ico')
  if (!fs.existsSync(icon)) throw new Error(`Setup icon is missing: ${icon}`)
  fs.mkdirSync(paths.installer, { recursive: true })
  const iss = path.join(__dirname, 'crabpad-vline.iss')
  const setup = path.join(paths.installer, installerFileName(version))
  // A Setup from an earlier run must never satisfy the post-build checks.
  if (fs.existsSync(setup)) {
    if (!fs.lstatSync(setup).isFile()) throw new Error(`Refusing to replace non-file installer output: ${setup}`)
    fs.rmSync(setup)
  }
  const env = { ...process.env, CARGO_TARGET_DIR: paths.target }
  console.log(`iscc: ${iscc} version=${version} package=${paths.package}`)
  const startedAt = Date.now()
  const result = (options.spawn || spawnSync)(iscc, [
    `/DMyAppVersion=${version}`,
    `/DPackageDir=${paths.package}`,
    `/DInstallerDir=${paths.installer}`,
    `/DCrabpadIcon=${icon}`,
    iss,
  ], { cwd: ROOT, env, windowsHide: true, stdio: 'inherit' })
  if (result.error) throw new Error(`ISCC could not start: ${result.error.message}`)
  if (result.status !== 0) throw new Error(`ISCC failed (exit=${result.status ?? result.signal ?? 'unknown'})`)
  const zip = path.join(paths.distribution, portableArchiveName(version))
  const payload = verifyInstallerPayload(paths.package, setup, zip)
  const elapsed = (Date.now() - startedAt) / 1000
  console.log(`installer: ${setup} (${(payload.setupSize / 1048576).toFixed(1)} MB; payload files=${payload.files}, `
    + `excluded Data\\ files=${payload.excluded}; ${elapsed.toFixed(1)}s)`)
  return { setup, size: payload.setupSize, version, payload, elapsed }
}

if (require.main === module) {
  try { buildInstaller(parseArgs(process.argv.slice(2))) }
  catch (error) { console.error(`build-installer-vline: ${error.message}`); process.exitCode = 1 }
}

module.exports = { parseArgs, productVersion, findIscc, isccCandidates, verifyInstallerPayload, buildInstaller, SETUP_SIZE_FLOOR }
