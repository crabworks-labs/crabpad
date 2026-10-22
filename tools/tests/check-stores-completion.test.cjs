// Run directly with Node; separate from the build-error regression cases.
// VM fixtures test checker orchestration, not the real UI store.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { EventEmitter } = require('node:events')
const { format } = require('node:util')
const vm = require('node:vm')

const scriptPath = path.resolve(__dirname, '..', 'check-stores.cjs')
const source = fs.readFileSync(scriptPath, 'utf8')

function makeFixture(overrides = {}) {
  return {
    hangAfterConfirm: false,
    badLineCount: false,
    answers: [],
    dirtyCloses: 0,
    disposed: 0,
    entry: '',
    ...overrides,
  }
}

function installFixture() {
  const f = globalThis.__fixture
  const msgState = { current: null }
  let resolveClose = null

  function settleMsgBox(answer) {
    f.answers.push(answer)
    if (resolveClose === null) return
    const resolve = resolveClose
    resolveClose = null
    msgState.current = null
    // Fault injection: confirmation was consumed, but close never settles.
    if (!f.hangAfterConfirm) resolve(answer)
  }

  const docs = {
    tabs: [],
    activeIndex: -1,
    get activeTab() {
      return this.tabs[this.activeIndex] || null
    },
    newTab() {
      const kb = globalThis.__kb
      const handle = kb.kernelCreate('')
      const tab = { id: handle, path: null, dirty: false, model: null }
      tab.model = {
        getValue() {
          return kb.kernelGetValue(handle)
        },
        setValue(value) {
          kb.kernelSetValue(handle, value)
          tab.dirty = true
        },
        getLineCount() {
          return f.badLineCount ? 99 : this.getValue().split('\n').length
        },
        getLineContent(line) {
          return this.getValue().split('\n')[line - 1] || ''
        },
        dispose() {
          kb.kernelDispose(handle)
          f.disposed += 1
        },
      }
      this.tabs.push(tab)
      this.activeIndex = this.tabs.length - 1
    },
    async closeTab(index) {
      const tab = this.tabs[index]
      if (!tab) return
      if (tab.dirty) {
        f.dirtyCloses += 1
        const confirmed = new Promise((resolve) => {
          resolveClose = resolve
          msgState.current = { id: 1, isConfirm: true, danger: true }
        })
        if (!(await confirmed)) return
      }
      this.tabs.splice(this.tabs.indexOf(tab), 1)
      tab.model.dispose()
      this.activeIndex = this.tabs.length - 1
    },
  }

  globalThis.__monacoShimInstalled = true
  globalThis.localStorage = {}
  globalThis.__monacoShimDiag = () => JSON.stringify({ fixture: true, disposed: f.disposed })
  module.exports = {
    probe: {
      useDocuments: () => docs,
      basename: (value) => String(value || 'untitled'),
      msgState,
      settleMsgBox,
    },
    activatePinia() {},
  }
}

function makeSandbox(fixture, processApi, consoleApi, scheduling) {
  return {
    __dirname: path.dirname(scriptPath),
    __filename: scriptPath,
    __fixture: fixture,
    Buffer,
    process: processApi,
    console: consoleApi,
    ...scheduling,
    require(id) {
      if (id === 'path') return path
      if (id === 'fs') return {}
      if (path.basename(id) === 'esbuild') {
        return {
          buildSync(options) {
            fixture.entry = options.stdin.contents
            return {
              outputFiles: [{ contents: Buffer.from(`(${installFixture.toString()})();`, 'utf8') }],
            }
          },
        }
      }
      throw new Error(`Unexpected require in completion fixture: ${id}`)
    },
  }
}

async function runFixture(overrides = {}) {
  const fixture = makeFixture(overrides)
  const processApi = new EventEmitter()
  const exitCodes = []
  const lines = []
  const immediates = []
  processApi.exitCode = undefined
  processApi.cwd = () => path.parse(scriptPath).root
  // Do not throw here: async main().catch would manufacture a second failure.
  processApi.exit = (code) => exitCodes.push(code ?? processApi.exitCode ?? 0)
  const consoleApi = {
    log: (...args) => lines.push(format(...args)),
    error: (...args) => lines.push(format(...args)),
  }
  const sandbox = makeSandbox(fixture, processApi, consoleApi, {
    setImmediate(callback) {
      immediates.push(callback)
      return callback
    },
  })
  vm.runInNewContext(source, sandbox, { filename: scriptPath })

  // Drain runnable jobs only. A pending Promise adds no event-loop handle.
  for (let turn = 0; turn < 8; turn += 1) {
    const ready = immediates.splice(0)
    for (const callback of ready) callback()
    await new Promise(setImmediate)
    if (immediates.length === 0) break
  }
  assert.equal(immediates.length, 0, 'completion fixture did not become idle')
  if (exitCodes.length === 0) processApi.emit('beforeExit', processApi.exitCode ?? 0)
  return {
    fixture,
    exitCodes,
    effectiveExitCode: exitCodes.at(-1) ?? processApi.exitCode ?? 0,
    output: lines.join('\n'),
  }
}

if (process.argv.includes('--hang-after-confirm')) {
  console.log('Injected pending close Promise (VM fixture only; no child process or user data)')
  vm.runInNewContext(
    source,
    makeSandbox(makeFixture({ hangAfterConfirm: true }), process, console, { setImmediate }),
    { filename: scriptPath },
  )
} else {
  const test = require('node:test')

  test('completion: dirty close is confirmed and emits every terminal marker', async () => {
    const r = await runFixture()
    assert.deepEqual(r.exitCodes, [0], r.output)
    assert.equal(r.fixture.dirtyCloses, 1)
    assert.deepEqual(r.fixture.answers, [true])
    assert.equal(r.fixture.disposed, 1)
    assert.match(r.output, /PASS\s+closeTab\(\) 减少标签/)
    assert.match(r.output, /shim diag:/)
    assert.match(r.output, /\nstore 装载预检 PASS(?:\n|$)/)
    const ui = path.resolve(__dirname, '..', '..', 'ui')
    const msgbox = path.join(ui, 'src', 'msgbox.ts').replace(/\\/g, '/')
    assert.ok(r.fixture.entry.includes(`'${msgbox}'`), r.fixture.entry)
    assert.match(r.fixture.entry, /export const probe\s*=\s*\{[^}]*\bmsgState\b[^}]*\bsettleMsgBox\b/)
  })

  test('completion: a still-pending close Promise fails instead of natural exit zero', async () => {
    const r = await runFixture({ hangAfterConfirm: true })
    assert.equal(r.effectiveExitCode, 1, r.output)
    assert.deepEqual(r.fixture.answers, [true])
    assert.equal(r.fixture.disposed, 0)
    assert.match(r.output, /未完成/)
    assert.doesNotMatch(r.output, /\nstore 装载预检 PASS(?:\n|$)/)
  })

  test('completion: a finished probe with an assertion failure remains nonzero', async () => {
    const r = await runFixture({ badLineCount: true })
    assert.deepEqual(r.exitCodes, [1], r.output)
    assert.equal(r.fixture.disposed, 1)
    assert.match(r.output, /FAIL\s+getLineCount 正确/)
    assert.match(r.output, /shim diag:/)
    assert.match(r.output, /\nstore 装载预检 FAIL \(\d+\)/)
    assert.doesNotMatch(r.output, /\nstore 装载预检 PASS(?:\n|$)/)
  })
}
