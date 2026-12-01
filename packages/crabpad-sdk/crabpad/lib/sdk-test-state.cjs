'use strict'
// SDK test-state receipt. A passing SDK build records, for one exact source
// identity + platform + toolchain + test command set, that both SDK test
// families passed. A later `npm run sdk:build` with the same inputs skips those
// stages instead of repeating them. Only a passing stage writes. A missing,
// corrupt, incomplete or mismatched receipt means "not covered" and the stages
// run again; failures never produce receipts; `--force` ignores the receipt.
// Test data outside the source identity (for example ASR voice fixtures) does
// not invalidate a receipt; use `--force` after changing such data.
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { createHash } = require('node:crypto')

const VERSION = 1
const FILE = 'sdk-test-state.json'
const FAMILIES = Object.freeze(['rust-workspace-tests', 'sdk-node-tests'])
const TOOLCHAIN_KEYS = Object.freeze(['node', 'rustc', 'cargo'])
const platform = () => `${process.platform}-${process.arch}`

function stateFile(root) {
  return path.join(root, 'packages', '.artifacts', FILE)
}

function commandVersion(file) {
  const result = spawnSync(file, ['-V'], { encoding: 'utf8', windowsHide: true, timeout: 30000 })
  if (result.error || result.status !== 0) return null
  return (result.stdout || '').trim() || null
}

function toolchain({ versions = commandVersion, node = process.version } = {}) {
  return { node, rustc: versions('rustc'), cargo: versions('cargo') }
}

function validState(state) {
  return !!state && state.version === VERSION && typeof state.identity === 'string' && !!state.identity
    && typeof state.platform === 'string' && !!state.toolchain && typeof state.toolchain === 'object'
    && !!state.families && typeof state.families === 'object' && !Array.isArray(state.families)
}

function load(root) {
  let state
  try { state = JSON.parse(fs.readFileSync(stateFile(root), 'utf8')) } catch { return null }
  return validState(state) ? state : null
}

function sameToolchain(a, b) {
  return !!a && !!b && TOOLCHAIN_KEYS.every(key => typeof a[key] === 'string' && !!a[key] && a[key] === b[key])
}

function describe({ identity, toolchain: currentToolchain, commands }) {
  if (typeof identity !== 'string' || !identity || !currentToolchain || !commands) throw new Error('SDK test state needs identity, toolchain and commands')
  return { identity, platform: platform(), toolchain: currentToolchain, commands }
}

// Both families must have passed for this exact identity, platform, toolchain
// and command set. Partial coverage never skips: the Node stage consumes the
// test executable that the Rust stage's Cargo run produces.
function covers(state, current) {
  if (!state) return { ok: false, reason: 'no SDK test state on disk' }
  if (state.identity !== current.identity) return { ok: false, reason: 'source identity changed' }
  if (state.platform !== current.platform) return { ok: false, reason: 'platform changed' }
  if (!sameToolchain(state.toolchain, current.toolchain)) return { ok: false, reason: 'toolchain changed or unknown' }
  for (const family of FAMILIES) {
    const entry = state.families[family]
    if (!entry || entry.failed !== 0 || typeof entry.verifiedAt !== 'string') return { ok: false, reason: `${family} has no passing receipt` }
    if (JSON.stringify(entry.command) !== JSON.stringify(current.commands[family])) return { ok: false, reason: `${family} command changed` }
  }
  return { ok: true, families: state.families }
}

function begin(current) {
  return { version: VERSION, platform: current.platform, identity: current.identity, toolchain: current.toolchain, families: {} }
}

function record(state, family, entry) {
  if (!FAMILIES.includes(family)) throw new Error(`Unknown SDK test family: ${family}`)
  if (!Array.isArray(entry?.command) || !Number.isSafeInteger(entry.failed) || entry.failed < 0) {
    throw new Error(`Invalid SDK test receipt for ${family}`)
  }
  state.families[family] = { ...entry, verifiedAt: new Date().toISOString() }
  return state
}

function save(root, state) {
  const file = stateFile(root)
  fs.mkdirSync(path.dirname(file), { recursive: true })
  const temporary = `${file}.${process.pid}.tmp`
  fs.writeFileSync(temporary, JSON.stringify(state, null, 2) + '\n')
  fs.renameSync(temporary, file)
  return file
}

function summary(entry) {
  const parts = []
  if (Number.isSafeInteger(entry?.passed)) parts.push(`${entry.passed} passed`)
  if (Number.isSafeInteger(entry?.binaries)) parts.push(`${entry.binaries} binaries`)
  if (Number.isSafeInteger(entry?.files)) parts.push(`${entry.files} files`)
  parts.push(`${entry?.failed} failed`)
  if (Number.isSafeInteger(entry?.ignored)) parts.push(`${entry.ignored} ignored`)
  return parts.join(' / ')
}

function fileDigest(file) {
  return createHash('sha256').update(fs.readFileSync(file)).digest('hex')
}

// The Node runner's last journal line is its runner-summary; file-end records
// count the finished test files.
function nodeJournalSummary(journal) {
  let records
  try { records = fs.readFileSync(journal, 'utf8').split('\n').filter(line => line.trim()).map(line => JSON.parse(line)) } catch { return null }
  const results = records.filter(record => record.kind === 'runner-summary')
  const last = results[results.length - 1]
  if (!last || typeof last.counts !== 'object' || !last.counts) return null
  return {
    run: typeof last.run === 'string' ? last.run : null,
    success: last.success === true,
    counts: last.counts,
    files: records.filter(record => record.kind === 'file-end' && record.status === 'PASS').length,
    sha256: fileDigest(journal),
    // Per-file wall times feed longest-first scheduling of the next run.
    durations: Object.fromEntries(records
      .filter(record => record.kind === 'file-end' && typeof record.file === 'string' && Number.isFinite(record.durationMs))
      .map(record => [record.file, Math.round(record.durationMs)])),
  }
}

module.exports = { VERSION, FILE, FAMILIES, stateFile, toolchain, describe, load, covers, begin, record, save, summary, nodeJournalSummary, fileDigest }
