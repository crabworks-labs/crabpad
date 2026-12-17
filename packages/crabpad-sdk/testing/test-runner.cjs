'use strict'
const { spawn } = require('node:child_process')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const { gateNodeTests } = require('./node-test-gate.cjs')
const { MAX_RUN_MS: DEFAULT_TIMEOUT_MS, MIN_FREE_MEMORY_MB, watchProcessBudget } = require('../build/process-budget.cjs')

// File-level worker count. The default stays conservative; the build policy passes the machine's
// choice through CRABPAD_TEST_WORKERS (crabpad.config.cjs build.nodeTestWorkers).
const DEFAULT_WORKERS = 2
const MAX_WORKERS = 16
const NODE_HEAP_MB = 768
const MAX_CAPTURE_CHARS = 16 * 1024 * 1024

function discoverTests(root, directories, extensions = ['cjs', 'mjs']) {
  const files = directories.flatMap(directory => {
    const matches = extensions.flatMap(ext => fs.globSync(`${directory}/**/*.test.${ext}`, { cwd: root }))
    if (!matches.length) throw new Error(`No test files found under ${directory}`)
    return matches.map(file => file.split(path.sep).join('/'))
  }).sort((a, b) => a.localeCompare(b))
  if (new Set(files).size !== files.length) throw new Error('Node test discovery returned duplicate files')
  return files
}

function safeJournal(target, requested) {
  if (requested && !path.isAbsolute(requested)) throw new Error('Node test receipt path must be absolute')
  const journal = path.resolve(requested || path.join(target, 'verify', 'node-test-files.jsonl'))
  const relative = path.relative(target, journal)
  if (relative === '..' || relative.startsWith(`..${path.sep}`) || path.isAbsolute(relative)) {
    throw new Error(`Node test receipt must stay inside selected target: ${journal}`)
  }
  fs.mkdirSync(path.dirname(journal), { recursive: true })
  fs.rmSync(journal, { force: true })
  return journal
}

function resolveWorkers(env = process.env) {
  const raw = env.CRABPAD_TEST_WORKERS
  if (raw === undefined || raw === '') return DEFAULT_WORKERS
  const workers = Number(raw)
  if (!Number.isSafeInteger(workers) || workers < 1 || workers > MAX_WORKERS) {
    throw new Error(`CRABPAD_TEST_WORKERS must be an integer from 1 to ${MAX_WORKERS}`)
  }
  return workers
}

// node --test hands files to workers in argument order, so the files that took longest last time
// start first and no single long file becomes the tail. Unknown files take the median duration.
function orderTests(files, durations = {}) {
  const known = files.map(file => durations[file]).filter(value => Number.isFinite(value) && value >= 0)
  if (!known.length) return files
  const median = [...known].sort((a, b) => a - b)[Math.floor(known.length / 2)]
  const estimate = file => { const value = durations[file]; return Number.isFinite(value) && value >= 0 ? value : median }
  return [...files].sort((a, b) => estimate(b) - estimate(a) || a.localeCompare(b))
}

function loadOrder(file) {
  let parsed
  try { parsed = JSON.parse(fs.readFileSync(file, 'utf8')) } catch (error) { throw new Error(`Node test order hint is unreadable: ${file}: ${error.message}`) }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) throw new Error(`Node test order hint must be an object: ${file}`)
  return parsed
}

// When multiple Node test workers run in parallel, files that spawn Cargo/rustc must not multiply
// outer CARGO_BUILD_JOBS × workers into a RAM spike. Cap nested Cargo build jobs per worker while
// keeping single-worker runs and RUST_TEST_THREADS unchanged.
function nestedCargoBudget(workers, sourceEnv = process.env) {
  const outerJobs = Math.max(1, Number(sourceEnv.CARGO_BUILD_JOBS) || 2)
  const rustTestThreads = sourceEnv.RUST_TEST_THREADS || '2'
  if (workers <= 1) return { cargoJobs: String(outerJobs), rustTestThreads }
  return {
    cargoJobs: String(Math.max(1, Math.floor(outerJobs / workers))),
    rustTestThreads,
  }
}

async function runTests({ root, target, files, journal, sourceEnv = process.env, checkReceipts = false, unlimited = false }) {
  const tmp = path.join(target, 'tmp')
  fs.mkdirSync(tmp, { recursive: true })
  const requestedTimeout = Number(sourceEnv.CRABPAD_TEST_TIMEOUT_MS || DEFAULT_TIMEOUT_MS)
  if (!Number.isSafeInteger(requestedTimeout) || requestedTimeout <= 0) throw new Error('CRABPAD_TEST_TIMEOUT_MS must be a positive integer')
  const timeoutMs = unlimited ? null : Math.min(requestedTimeout, DEFAULT_TIMEOUT_MS)
  const minimumFreeMb = Number(sourceEnv.CRABPAD_MIN_FREE_MEMORY_MB || MIN_FREE_MEMORY_MB)
  if (!Number.isSafeInteger(minimumFreeMb) || minimumFreeMb < 1024) throw new Error('CRABPAD_MIN_FREE_MEMORY_MB must be an integer of at least 1024')
  const workers = resolveWorkers(sourceEnv)
  const nested = nestedCargoBudget(workers, sourceEnv)
  const env = {
    ...sourceEnv,
    CARGO_TARGET_DIR: target,
    CARGO_BUILD_JOBS: nested.cargoJobs,
    RUST_TEST_THREADS: sourceEnv.RUST_TEST_THREADS || '2',
    CRABPAD_TEST_TMP: tmp,
    TEMP: tmp,
    TMP: tmp,
    TMPDIR: tmp,
    CRABPAD_NODE_TEST_JOURNAL: journal,
  }
  for (const key of Object.keys(env)) {
    if (/^(?:NODE_OPTIONS|NODE_TEST_CONTEXT)$/i.test(key) && env[key]?.trim()) throw new Error(`Refusing inherited ${key}; it can alter test selection/reporting`)
  }
  const freeBefore = os.freemem()
  if (freeBefore < minimumFreeMb * 1024 * 1024) {
    process.stderr.write(`crabpad-test-memory: not started; free=${Math.round(freeBefore / 1048576)}MiB reserve=${minimumFreeMb}MiB\n`)
    return 125
  }
  const orderHint = sourceEnv.CRABPAD_NODE_TEST_ORDER
  const ordered = orderHint && fs.existsSync(orderHint) ? orderTests(files, loadOrder(orderHint)) : files
  const args = [`--max-old-space-size=${NODE_HEAP_MB}`, '--test', `--test-concurrency=${workers}`,
    `--test-reporter=${pathToFileURL(path.join(__dirname, 'node-file-receipts.cjs')).href}`, ...ordered]
  const child = spawn(process.execPath, args, { cwd: root, env, windowsHide: true, detached: process.platform !== 'win32', stdio: ['ignore', 'pipe', 'pipe'] })
  process.stderr.write(`crabpad-test-run pid=${child.pid} workers=${workers} files=${files.length} node-heap=${NODE_HEAP_MB}MiB${orderHint && ordered !== files ? ' order=longest-first' : ''}\n`)
  let spawnError
  const budget = watchProcessBudget(child.pid, { timeoutMs, minimumFreeMb, freeBefore })
  const chunks = []
  let captured = 0
  child.stdout.setEncoding('utf8')
  child.stdout.on('data', chunk => {
    if (checkReceipts) {
      captured += chunk.length
      if (captured <= MAX_CAPTURE_CHARS) chunks.push(chunk)
    }
    process.stdout.write(chunk)
  })
  child.stderr.on('data', chunk => process.stderr.write(chunk))
  const [code, signal] = await new Promise(resolve => {
    child.once('error', error => { spawnError = error; resolve([null, null]) })
    child.once('close', (status, closedBy) => resolve([status, closedBy]))
  })
  const { reason, minimumFree } = budget.stop()
  process.stderr.write(`crabpad-test-memory min-free=${Math.round(minimumFree / 1048576)}MiB stop-below=${minimumFreeMb}MiB workers=${workers}\n`)
  if (spawnError) throw spawnError
  if (reason === 'deadline') return 124
  if (reason === 'memory') return 125
  if (signal) process.stderr.write(`crabpad-test-signal=${signal}\n`)
  if (checkReceipts) {
    if (captured > MAX_CAPTURE_CHARS) throw new Error('Node test output exceeded the TAP verification limit')
    const stdout = chunks.join('')
    const result = gateNodeTests(stdout, { status: code, expected: files, stdout, testPid: child.pid }, journal)
    if (!result.ok) {
      process.stderr.write(`test: FAIL ${result.detail}\n${result.badLines.join('\n')}\n`)
      return code || 1
    }
  }
  return code ?? 1
}

async function runProjectTests(root) {
  const files = discoverTests(root, ['tests'], ['cjs', 'mjs', 'js'])
  const target = path.join(root, 'target')
  const records = path.join(target, 'verify')
  fs.mkdirSync(records, { recursive: true })
  const journal = path.join(fs.mkdtempSync(path.join(records, 'test-')), 'node-test-files.jsonl')
  // Project testing can be exercised in the repository's node:test workers.
  // Never carry the outer worker context or outer journal path into a nested run.
  const sourceEnv = Object.fromEntries(Object.entries(process.env).filter(([key]) =>
    !/^(?:NODE_TEST_CONTEXT|CRABPAD_NODE_TEST_JOURNAL)$/i.test(key)))
  return runTests({ root, target, files, journal, sourceEnv, checkReceipts: true })
}

module.exports = { discoverTests, safeJournal, runTests, runProjectTests, nestedCargoBudget, DEFAULT_WORKERS, MAX_WORKERS, resolveWorkers, orderTests, loadOrder, NODE_HEAP_MB, MIN_FREE_MEMORY_MB, DEFAULT_TIMEOUT_MS }
