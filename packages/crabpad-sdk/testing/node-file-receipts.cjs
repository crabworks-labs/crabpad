// Runner receipts are independent per test file, so the configured number of file workers
// may interleave safely. TAP and exit status still belong to Node.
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

  let terminal = null
  const active = new Map()
  function finish(state, details) {
    checkpoint('file-end', fileEnd(state, details))
    active.delete(state.absolute)
    state.pending = null
  }
  async function * observe() {
    for await (const event of source) {
      const { type, data } = event
      if (type === 'test:summary') {
        if (data.file == null) {
          // Only the run boundary proves no more buffered file events can arrive.
          for (const state of active.values()) {
            if (state.pending) finish(state, state.pending)
          }
          terminal = { success: data.success, counts: data.counts }
        } else {
          const state = active.get(path.resolve(data.file))
          if (state) {
            state.summary = data
            // A case at the wrapper's exact location can complete before the
            // file summary. Its result is not evidence of worker exit.
            if (state.collision) state.pending = null
            else if (state.pending) finish(state, state.pending)
          }
        }
      } else if ((type === 'test:dequeue' || type === 'test:complete') && isFileWrapper(data)) {
        const absolute = path.resolve(data.file)
        if (type === 'test:dequeue') {
          let state = active.get(absolute)
          if (!state) {
            const file = path.relative(process.cwd(), absolute).split(path.sep).join('/')
            state = { absolute, file, summary: null, collision: false, pending: null }
            active.set(absolute, state)
            checkpoint('file-begin', { file })
          } else {
            state.collision = true
          }
        } else {
          const state = active.get(absolute)
          if (state) {
            state.pending = data.details
            if (state.summary) finish(state, state.pending)
          }
        }
      }
      yield event
    }
  }

  const fd = fs.openSync(journal, 'wx')
  try {
    checkpoint('run-begin', { pid: process.pid, node: process.version, concurrency: 2 })
    yield * tap(observe())
    if (terminal) checkpoint('runner-summary', { ...terminal, openFiles: [...active.values()].map(state => state.file).sort() })
  } finally {
    fs.closeSync(fd)
  }
}
