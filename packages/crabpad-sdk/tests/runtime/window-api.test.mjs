import test from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const require = createRequire(import.meta.url)
const esbuild = require(path.join(__dirname, '../../../../ui/node_modules/esbuild'))

async function loadWindowApiModule() {
  const result = await esbuild.build({
    entryPoints: [path.join(__dirname, '../../vue-native/runtime/window-api.js')],
    bundle: true,
    write: false,
    format: 'esm',
    platform: 'neutral',
    mainFields: ['module', 'main'],
    nodePaths: [path.join(__dirname, '../../../../ui/node_modules')],
  })
  const code = result.outputFiles[0].text
  const url = `data:text/javascript;base64,${Buffer.from(code).toString('base64')}`
  return import(url)
}

test('window API queues validated commands and rejects invalid arguments', async () => {
  const { createWindowApi } = await loadWindowApiModule()
  const queue = []
  const ctrl = createWindowApi({ enqueue: cmd => queue.push(cmd), onError: err => { throw err } })

  ctrl.api.setTitle('Workspace')
  ctrl.api.setSize(1280, 720)
  ctrl.api.setMinSize(640, 480)
  ctrl.api.setMaxSize(null, 1080)
  ctrl.api.setDecorations(false)
  ctrl.api.setResizable(true)
  ctrl.api.setAlwaysOnTop(true)
  ctrl.api.startDragging()
  ctrl.api.toggleMaximize()
  ctrl.api.close()
  ctrl.api.destroy()

  assert.deepEqual(queue, [
    { op: 'setTitle', title: 'Workspace' },
    { op: 'setSize', width: 1280, height: 720 },
    { op: 'setMinSize', width: 640, height: 480 },
    { op: 'setMaxSize', width: null, height: 1080 },
    { op: 'setDecorations', decorations: false },
    { op: 'setResizable', resizable: true },
    { op: 'setAlwaysOnTop', alwaysOnTop: true },
    { op: 'startDragging' },
    { op: 'toggleMaximize' },
    { op: 'close' },
    { op: 'destroy' },
  ])

  assert.throws(() => ctrl.api.setSize(50, 500), RangeError)
  assert.throws(() => ctrl.api.setDecorations('yes'), TypeError)
  assert.throws(() => ctrl.api.setTitle('bad\x00title'), TypeError)
})

test('window API syncs reactive state and handles sync/async close interception', async () => {
  const { createWindowApi } = await loadWindowApiModule()
  const queue = []
  const ctrl = createWindowApi({ enqueue: cmd => queue.push(cmd), onError: err => { throw err } })

  let observed = null
  const unsubState = ctrl.api.onStateChange(next => { observed = { title: next.title, maximized: next.maximized } })
  ctrl.applyState({ title: 'Synced', width: 1024, height: 768, maximized: true, focused: false })
  assert.deepEqual(observed, { title: 'Synced', maximized: true })
  assert.equal(ctrl.api.state.focused, false)
  unsubState()

  // No close handler -> allow immediately.
  assert.equal(ctrl.handleWindowEvent({ type: 'closeRequested', requestId: 1 }), 'allow')

  // Sync preventDefault -> prevent immediately.
  const unsubSync = ctrl.api.onCloseRequested(ev => { ev.preventDefault() })
  assert.equal(ctrl.handleWindowEvent({ type: 'closeRequested', requestId: 2 }), 'prevent')
  unsubSync()

  // Async handler -> pending, then emits closeResponse(allow: false) once settled.
  const unsubAsync = ctrl.api.onCloseRequested(async ev => {
    await Promise.resolve()
    ev.preventDefault()
  })
  assert.equal(ctrl.handleWindowEvent({ type: 'closeRequested', requestId: 3 }), 'pending')
  await new Promise(resolve => setTimeout(resolve, 0))
  assert.deepEqual(queue, [{ op: 'closeResponse', requestId: 3, allow: false }])
  unsubAsync()

  // Async handler without preventDefault -> emits closeResponse(allow: true).
  queue.length = 0
  ctrl.api.onCloseRequested(async () => { await Promise.resolve() })
  assert.equal(ctrl.handleWindowEvent({ type: 'closeRequested', requestId: 4 }), 'pending')
  await new Promise(resolve => setTimeout(resolve, 0))
  assert.deepEqual(queue, [{ op: 'closeResponse', requestId: 4, allow: true }])
})
