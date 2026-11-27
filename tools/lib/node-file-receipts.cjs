// Gate 13 observes Node's serial, process-isolated file wrappers. TAP, test
// execution and exit status still belong to Node; a receipt is not a verdict.
'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { randomUUID } = require('node:crypto')
const { tap } = require('node:test/reporters')

function isFileWrapper(data) {
  return data.nesting === 0 && data.line === 1 && data.column === 1 &&
    typeof data.name === 'string' && typeof data.file === 'string' &&
    path.resolve(data.name) === path.resolve(data.file)
}

function fileEnd({ file, summary }, details) {
  const counts = summary?.counts ?? null
  let status = 'NO_CASE_SUMMARY'
  if (details.passed === false || summary?.success === false) status = 'FAIL'
  else if (details.passed === true && summary?.success === true && counts?.tests > 0) status = 'PASS'
  return {
    file, status, counts, durationMs: details.duration_ms,
    ...(details.error && { error: String(details.error.message || details.error) }),
  }
}

module.exports = async function * report(source) {
  const journal = process.env.CRABPAD_NODE_TEST_JOURNAL
  if (!journal || !path.isAbsolute(journal)) throw new Error('CRABPAD_NODE_TEST_JOURNAL must be an absolute path')
  const run = randomUUID()
  function checkpoint(kind, data) {
    fs.writeFileSync(fd, JSON.stringify({ version: 1, run, at: new Date().toISOString(), kind, ...data }) + '\n')
    fs.fsyncSync(fd)
  }

  let active = null, terminal = null
  const queued = new Set()
  function finish(details) {
    checkpoint('file-end', fileEnd(active, details))
    active = null
  }
  async function * observe() {
    for await (const event of source) {
      const { type, data } = event
      if (type === 'test:summary') {
        if (data.file == null) {
          if (active?.pending) finish(active.pending)
          terminal = { success: data.success, counts: data.counts }
        } else if (active && path.resolve(data.file) === active.absolute) {
          active.summary = data
          active.pending = null // Earlier completions, however named, were cases.
        }
      } else if ((type === 'test:enqueue' || type === 'test:dequeue' || type === 'test:complete') && isFileWrapper(data)) {
        const absolute = path.resolve(data.file)
        if (type === 'test:enqueue') {
          // Node queues the CLI's files before the workers report their cases.
          if (!active?.collision) queued.add(absolute)
        } else if (type === 'test:dequeue') {
          const scheduled = queued.delete(absolute)
          if (active?.pending && absolute !== active.absolute && scheduled) finish(active.pending)
          if (!active) {
            const file = path.relative(process.cwd(), absolute).split(path.sep).join('/')
            active = { absolute, file, summary: null, collision: false, pending: null }
            checkpoint('file-begin', { file })
          } else if (active.absolute === absolute) {
            // Name, nesting and even location (1:1) can all match a real case.
            active.collision = true
          }
        } else if (active?.absolute === absolute) {
          // If the worker exits mid-case there may be no child summary. Only
          // the *last* matching completion at a serial runner boundary is its
          // wrapper; an interruption before that boundary must not settle it.
          if (active.collision && !active.summary) active.pending = data.details
          else finish(data.details)
        }
      }
      yield event
    }
  }

  const fd = fs.openSync(journal, 'wx')
  try {
    checkpoint('run-begin', { pid: process.pid, node: process.version })
    yield * tap(observe())
    // Do not synthesize a terminal record on error, cancellation or partial EOF.
    if (terminal) checkpoint('runner-summary', { ...terminal, openFiles: active ? [active.file] : [] })
  } finally {
    fs.closeSync(fd)
  }
}
