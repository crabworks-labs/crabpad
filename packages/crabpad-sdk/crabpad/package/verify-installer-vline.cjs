#!/usr/bin/env node
'use strict'
// Behavioural probe for the installer (opt-in, --installer-probe): installs the Setup silently
// into a scratch directory, compares the installed tree with the package tree minus Data\ file by
// file (sha256), uninstalls silently and checks that the uninstall registration is gone.
// It registers an HKCU uninstall key for the duration and takes about a minute, which is why it is
// not part of the default pipeline. It refuses to run when the same AppId is already registered.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync } = require('node:child_process')
const { resolveApplicationBuildPaths, assertPlainTree } = require('../lib/build-paths.cjs')
const { productVersion, installerFileName } = require('../lib/release-names.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const ISS = path.join(__dirname, 'crabpad-vline.iss')
// Must match [Setup] AppId in crabpad-vline.iss (checked below so the two cannot drift silently).
const APP_ID = '{9C4E7A31-2F6B-4D18-8A55-7E0B1D6C2F4A}'
const UNINSTALL_KEYS = [
  `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${APP_ID}_is1`,
  `HKLM\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${APP_ID}_is1`,
  `HKLM\\Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${APP_ID}_is1`,
]
// Files Inno Setup adds next to the payload; everything else must match the package tree.
const INSTALLER_FILES = new Set(['unins000.exe', 'unins000.dat'])
const INSTALL_TIMEOUT_MS = 10 * 60 * 1000
const UNINSTALL_WAIT_MS = 60 * 1000

const sha256 = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex')
// The Setup log is the only evidence of a failed silent install; failures quote its tail.
const logTail = file => {
  try {
    return `--- ${path.basename(file)} (tail) ---\n${fs.readFileSync(file, 'utf8').trimEnd().split(/\r?\n/).slice(-15).join('\n')}`
  } catch { return '(Setup wrote no log)' }
}

function parseArgs(args) {
  let outDir = ''
  let setup = ''
  for (let i = 0; i < args.length; i++) {
    if (args[i] === '--setup') {
      if (i + 1 >= args.length || !args[i + 1] || args[i + 1].startsWith('--')) throw new Error('--setup requires a value')
      setup = args[++i]
      continue
    }
    if (args[i] !== '--out-dir') throw new Error(`Unknown option: ${args[i]}`)
    if (i + 1 >= args.length || !args[i + 1] || args[i + 1].startsWith('--')) throw new Error('--out-dir requires a value')
    outDir = args[++i]
  }
  return { outDir, setup }
}

function registryKeyExists(key) {
  const result = spawnSync('reg.exe', ['query', key], { encoding: 'utf8', windowsHide: true })
  if (result.error) throw new Error(`reg.exe could not start: ${result.error.message}`)
  return result.status === 0
}

function registeredKeys() {
  return UNINSTALL_KEYS.filter(key => registryKeyExists(key))
}

function walk(directory) {
  const files = new Map()
  const visit = (current, prefix) => {
    for (const entry of fs.readdirSync(current, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const absolute = path.join(current, entry.name)
      const relative = prefix ? `${prefix}/${entry.name}` : entry.name
      if (entry.isSymbolicLink()) throw new Error(`Linked file in probed tree: ${absolute}`)
      if (entry.isDirectory()) visit(absolute, relative)
      else if (entry.isFile()) files.set(relative, { size: fs.statSync(absolute).size, sha256: sha256(absolute) })
    }
  }
  visit(directory, '')
  return files
}

function assertIssAppId() {
  const source = fs.readFileSync(ISS, 'utf8')
  // Inno escapes a literal brace as {{, so AppId={{9C4E…} denotes {9C4E…}.
  const expected = `AppId=${APP_ID.replace(/^\{/, '{{')}`
  if (!source.includes(expected)) throw new Error(`${path.basename(ISS)} no longer declares AppId ${APP_ID}; update verify-installer-vline.cjs UNINSTALL_KEYS`)
}

function installerProbe({ paths, version, setup: requested, log = console.log }) {
  assertIssAppId()
  const setup = requested ? path.resolve(requested) : path.join(paths.deliverables, installerFileName(version))
  const info = fs.lstatSync(setup, { throwIfNoEntry: false })
  if (!info?.isFile()) throw new Error(`Installer is missing: ${setup}`)
  const existing = registeredKeys()
  if (existing.length) {
    throw new Error(`An installation with the same AppId is already registered (${existing.join('; ')}); `
      + 'the probe would uninstall it. Uninstall it first or skip --installer-probe')
  }
  assertPlainTree(paths.package)
  const expected = new Map([...walk(paths.package)].filter(([relative]) => !relative.startsWith('Data/')))
  if (!expected.size) throw new Error(`Package tree is empty: ${paths.package}`)
  const scratch = path.join(paths.target, 'tmp')
  fs.mkdirSync(scratch, { recursive: true })
  const directory = path.join(scratch, `installer-probe-${process.pid}`)
  if (fs.existsSync(directory)) throw new Error(`Probe directory already exists: ${directory}`)
  fs.mkdirSync(directory)
  const setupLog = `${directory}.log`
  // Inno's Setup extracts itself into %TEMP% before installing; keep every byte it writes under <target>/tmp.
  const childEnv = { ...process.env, TEMP: scratch, TMP: scratch }
  let succeeded = false
  try {
    const startedAt = Date.now()
    const install = spawnSync(setup, [
      '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/NOCANCEL', '/SP-', '/NOICONS',
      '/MERGETASKS=!desktopicon', `/DIR=${directory}`, `/LOG=${setupLog}`,
    ], { encoding: 'utf8', windowsHide: true, timeout: INSTALL_TIMEOUT_MS, env: childEnv })
    const installSeconds = (Date.now() - startedAt) / 1000
    if (install.error) throw new Error(`Setup could not start: ${install.error.message}`)
    if (install.status !== 0) {
      throw new Error(`Silent install failed (exit=${install.status ?? install.signal ?? 'unknown'}); setup log kept at ${setupLog}\n${logTail(setupLog)}`)
    }
    const installed = walk(directory)
    const missing = [...expected.keys()].filter(relative => !installed.has(relative))
    const changed = [...expected].filter(([relative, file]) => installed.has(relative)
      && (installed.get(relative).size !== file.size || installed.get(relative).sha256 !== file.sha256)).map(([relative]) => relative)
    const extra = [...installed.keys()].filter(relative => !expected.has(relative) && !INSTALLER_FILES.has(relative))
    if (missing.length || changed.length || extra.length) {
      const detail = [
        missing.length ? `missing (${missing.length}): ${missing.slice(0, 8).join(', ')}${missing.length > 8 ? '…' : ''}` : '',
        changed.length ? `different bytes (${changed.length}): ${changed.slice(0, 8).join(', ')}${changed.length > 8 ? '…' : ''}` : '',
        extra.length ? `unexpected (${extra.length}): ${extra.slice(0, 8).join(', ')}${extra.length > 8 ? '…' : ''}` : '',
      ].filter(Boolean).join('; ')
      throw new Error(`Installed tree does not match the package payload: ${detail}`)
    }
    const bytes = [...expected.values()].reduce((sum, file) => sum + file.size, 0)
    const uninstaller = path.join(directory, 'unins000.exe')
    if (!fs.existsSync(uninstaller)) throw new Error(`Installer did not create unins000.exe in ${directory}`)
    const uninstallStartedAt = Date.now()
    const uninstall = spawnSync(uninstaller, ['/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'],
      { encoding: 'utf8', windowsHide: true, timeout: INSTALL_TIMEOUT_MS, env: childEnv })
    if (uninstall.error) throw new Error(`Uninstaller could not start: ${uninstall.error.message}`)
    if (uninstall.status !== 0) throw new Error(`Silent uninstall failed (exit=${uninstall.status ?? uninstall.signal ?? 'unknown'})`)
    // Inno's uninstaller hands over to a temporary copy and may return before the files are gone.
    while (fs.existsSync(uninstaller) && Date.now() - uninstallStartedAt < UNINSTALL_WAIT_MS) {
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 250)
    }
    const uninstallSeconds = (Date.now() - uninstallStartedAt) / 1000
    const left = fs.existsSync(directory) ? fs.readdirSync(directory) : []
    if (left.length) throw new Error(`Uninstall left files behind (${left.length}): ${left.slice(0, 8).join(', ')}`)
    const remaining = registeredKeys()
    if (remaining.length) throw new Error(`Uninstall registration still present: ${remaining.join('; ')}`)
    const result = { setup, files: expected.size, bytes, installSeconds, uninstallSeconds }
    log(`probe: PASS ${setup} installed ${expected.size} files (${(bytes / 1048576).toFixed(1)} MB) byte-identical to the package, `
      + `uninstalled cleanly in ${uninstallSeconds.toFixed(1)}s`)
    succeeded = true
    return result
  } finally {
    fs.rmSync(directory, { recursive: true, force: true })
    if (succeeded) fs.rmSync(setupLog, { force: true })
  }
}

if (require.main === module) {
  try {
    const options = parseArgs(process.argv.slice(2))
    const paths = resolveApplicationBuildPaths(ROOT, options.outDir || '', process.env)
    installerProbe({ paths, version: productVersion(paths.productManifest), setup: options.setup })
  } catch (error) { console.error(`verify-installer-vline: ${error.message}`); process.exitCode = 1 }
}

module.exports = { parseArgs, installerProbe, registeredKeys, walk, INSTALLER_FILES, UNINSTALL_KEYS }
