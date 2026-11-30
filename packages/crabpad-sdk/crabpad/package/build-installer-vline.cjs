#!/usr/bin/env node
'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { resolveApplicationBuildPaths } = require('../lib/build-paths.cjs')

const ROOT = path.resolve(__dirname, '../../../..')

function parseArgs(args) {
  let outDir = ''
  for (let i = 0; i < args.length; i++) {
    if (args[i] !== '--out-dir') throw new Error(`Unknown option: ${args[i]}`)
    if (i + 1 >= args.length || !args[i + 1] || args[i + 1].startsWith('--')) throw new Error('--out-dir requires a value')
    outDir = args[++i]
  }
  return { outDir }
}

function productVersion(manifest) {
  const source = fs.readFileSync(manifest, 'utf8')
  const match = /^version\s*=\s*"([^"]+)"/m.exec(source)
  if (!match) throw new Error(`Version is missing from ${manifest}`)
  return match[1]
}

function findIscc(env = process.env) {
  const candidates = [
    env.LOCALAPPDATA && path.join(env.LOCALAPPDATA, 'Programs', 'Inno Setup 6', 'ISCC.exe'),
    env['ProgramFiles(x86)'] && path.join(env['ProgramFiles(x86)'], 'Inno Setup 6', 'ISCC.exe'),
    env.ProgramFiles && path.join(env.ProgramFiles, 'Inno Setup 6', 'ISCC.exe'),
  ].filter(Boolean)
  return candidates.find(file => fs.existsSync(file)) || null
}

function buildInstaller(options = {}) {
  const paths = resolveApplicationBuildPaths(ROOT, options.outDir || '', process.env)
  const version = productVersion(paths.productManifest)
  const iscc = findIscc()
  if (!iscc) throw new Error('Inno Setup 6 ISCC.exe was not found')
  const exe = path.join(paths.package, 'crabpad.exe')
  const manifest = path.join(paths.package, 'assets.manifest.json')
  if (!fs.existsSync(exe)) throw new Error(`Packaged executable is missing: ${exe}; run node packages/crabpad-sdk/crabpad/package/package-app.cjs`)
  if (!fs.existsSync(manifest)) throw new Error(`Package asset manifest is missing: ${manifest}; run node packages/crabpad-sdk/crabpad/package/package-app.cjs`)
  fs.mkdirSync(paths.installer, { recursive: true })
  const iss = path.join(__dirname, 'crabpad-vline.iss')
  const env = { ...process.env, CARGO_TARGET_DIR: paths.target }
  console.log(`iscc: ${iscc} version=${version} package=${paths.package}`)
  const result = spawnSync(iscc, [
    `/DMyAppVersion=${version}`,
    `/DPackageDir=${paths.package}`,
    `/DInstallerDir=${paths.installer}`,
    iss,
  ], { cwd: ROOT, env, windowsHide: true, stdio: 'inherit' })
  if (result.error) throw new Error(`ISCC could not start: ${result.error.message}`)
  if (result.status !== 0) throw new Error(`ISCC failed (exit=${result.status ?? result.signal ?? 'unknown'})`)
  const setup = path.join(paths.installer, `CrabPad-VLine-Setup-${version}.exe`)
  if (!fs.existsSync(setup)) throw new Error(`ISCC returned success but installer is missing: ${setup}`)
  const size = fs.statSync(setup).size
  console.log(`installer: ${setup} (${(size / 1024 / 1024).toFixed(1)} MB)`)
  return { setup, size, version }
}

if (require.main === module) {
  try { buildInstaller(parseArgs(process.argv.slice(2))) }
  catch (error) { console.error(`build-installer-vline: ${error.message}`); process.exitCode = 1 }
}

module.exports = { parseArgs, productVersion, findIscc, buildInstaller }
