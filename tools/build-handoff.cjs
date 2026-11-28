// Release orchestration only. The existing collectors and verify.cjs own their
// source seals, frame/DPI coverage and verdicts. This receipt binds two invocations.
'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { randomUUID } = require('node:crypto')
const { spawnSync } = require('node:child_process')
const { isDeepStrictEqual } = require('node:util')
const { identity, plain } = require('./lib/incremental-evidence.cjs')
const ROOT = path.resolve(__dirname, '..')
const TARGET = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
const DIR = path.join(TARGET, 'check-handoff')
const RECEIPT = path.join(DIR, 'crabpad-check-handoff.json')
const CAPTURE = path.join(DIR, 'webref')
const CAPTURE_MANIFEST = path.join(CAPTURE, 'capture-manifest.json')
const LAYOUT_SEAL = path.join(TARGET, 'layoutref', 'sources.json')
const RESULTS = {
  CRABPAD_WEBREF_BROWSER_RESULTS: path.join(CAPTURE, 'browser-results.json'),
  CRABPAD_LAYOUT_BROWSER_RESULTS: path.join(DIR, 'layout-results.json'),
}
const STATE = 'AWAITING_EXTERNAL_CAPTURE'
function json(file) {
  if (!plain(file).isFile()) throw Error(`Expected ordinary input: ${file}`)
  return JSON.parse(fs.readFileSync(file, 'utf8'))
}
function unchanged(expected, actual) {
  for (const name of new Set([...Object.keys(expected), ...Object.keys(actual)])) {
    if (!isDeepStrictEqual(expected[name], actual[name])) {
      throw Error(`Build/capture input changed: ${name}; expected=${JSON.stringify(expected[name])} actual=${JSON.stringify(actual[name])}`)
    }
  }
}
function buildInputs() {
  const directory = path.join(TARGET, 'bundles')
  const manifest = json(path.join(directory, 'assets.manifest.json'))
  const buildId = fs.readFileSync(path.join(directory, 'build-id.txt'), 'utf8').trim()
  if (!buildId || manifest.buildId !== buildId || !Array.isArray(manifest.assets)) throw Error('Invalid sealed bundle build ID or manifest')
  const entries = {}
  const names = fs.readdirSync(directory).filter(n => n !== 'assets.manifest.json').sort()
  if (!isDeepStrictEqual(names, manifest.assets.map(row => row.path).sort())) throw Error('Sealed bundle file set changed')
  for (const { path: name, size, sha256 } of manifest.assets) {
    const id = identity(path.join(directory, name))
    if (id.size !== size || id.sha256 !== sha256) throw Error(`Sealed bundle bytes changed: ${name}`)
  }
  entries['bundles/assets.manifest.json'] = identity(path.join(directory, 'assets.manifest.json'))
  for (const exe of ['crabpad', 'crabpad-tools', 'crabpad-native', 'crabpad-stylec', 'k0']) {
    const key = `release/${exe}.exe`
    entries[key] = identity(path.join(TARGET, key))
  }
  entries['tools/build-handoff.cjs'] = identity(__filename)
  return entries
}
async function prepare() {
  const build = buildInputs()
  plain(TARGET)
  fs.mkdirSync(DIR) // Exclusive: preparation cannot adopt or overwrite a previous capture.
  const runId = randomUUID()
  const web = require('./lib/webref-browser-results.cjs').prepareBrowserCapture({ root: ROOT, captureRoot: CAPTURE, runId })
  const layout = await require('./build-layoutref.cjs').main()
  if (web.runId !== runId || web.captureRoot !== CAPTURE) throw Error('Fresh Webref preparation identity mismatch')
  unchanged(build, buildInputs())
  const receipt = { schemaVersion: 1, state: STATE, root: ROOT, target: TARGET, runId, build,
    webrefManifest: identity(CAPTURE_MANIFEST), layoutSeal: identity(LAYOUT_SEAL) }
  fs.writeFileSync(RECEIPT, JSON.stringify(receipt, null, 2) + '\n', { flag: 'wx' })
  console.log(`NOT_RUN: ${STATE} runId=${runId}\nWebref: ${CAPTURE_MANIFEST}\nLayout: ${layout.html}  run=${runId} source=${layout.seal.sourceHash}`)
  console.log(`Official Browser Use outputs:\n${Object.values(RESULTS).join('\n')}\nThen: tools/build-all.ps1 -FinishChecks (same target)`)
}
function verify() {
  if (!fs.existsSync(RECEIPT)) throw Error(`No prepared release: ${RECEIPT}; use -PrepareChecks -Test first`)
  const ticket = json(RECEIPT)
  if (ticket.schemaVersion !== 1 || ticket.state !== STATE || ticket.root !== ROOT || ticket.target !== TARGET ||
      !/^[a-f0-9-]{36}$/.test(ticket.runId)) throw Error(`Wrong build handoff: ${RECEIPT}`)
  // Do not redirect nested test fixtures to the product's bundles/tools via global overrides.
  const overrides = { ...RESULTS, CRABPAD_BUNDLE_DIR: path.join(TARGET, 'bundles'), CRABPAD_TOOLS_EXE: path.join(TARGET, 'release/crabpad-tools.exe') }
  for (const [key, wanted] of Object.entries(overrides)) {
    if (process.env[key] && path.relative(wanted, path.resolve(ROOT, process.env[key]))) throw Error(`Conflicting ${key}; expected ${wanted}`)
  }
  const check = () => {
    unchanged(ticket.build, buildInputs())
    unchanged({ webrefManifest: ticket.webrefManifest, layoutSeal: ticket.layoutSeal },
      { webrefManifest: identity(CAPTURE_MANIFEST), layoutSeal: identity(LAYOUT_SEAL) })
    if (json(CAPTURE_MANIFEST).runId !== ticket.runId) throw Error('Prepared Webref runId changed')
    const input = {}
    for (const file of Object.values(RESULTS)) {
      if (!fs.existsSync(file)) throw Error(`Missing official collection input: ${file}`)
      if (json(file).runId !== ticket.runId) throw Error(`Wrong capture runId: ${file}; expected ${ticket.runId}`)
      input[file] = identity(file)
    }
    return input
  }
  const before = check()
  const result = spawnSync(process.execPath, [path.join(ROOT, 'tools/verify.cjs')], {
    cwd: ROOT, env: { ...process.env, CARGO_TARGET_DIR: TARGET, ...RESULTS }, stdio: 'inherit', windowsHide: true,
  })
  if (result.error || result.status !== 0) throw Error(`verify failed: exit=${result.status} signal=${result.signal} ${result.error?.message || ''}`)
  unchanged(before, check())
}
if (require.main === module) {
  const [mode, ...rest] = process.argv.slice(2)
  Promise.resolve().then(() => {
    if (rest.length || !['prepare', 'verify'].includes(mode)) throw Error('Usage: build-handoff.cjs prepare|verify')
    return mode === 'prepare' ? prepare() : verify()
  }).catch(e => { console.error(`build-handoff: ${e.message}`); process.exitCode = 1 })
}
