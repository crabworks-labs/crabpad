import test from 'node:test'
import assert from 'node:assert/strict'
import { runInNewContext } from 'node:vm'
import { build } from 'esbuild'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '..')
const compiled = new Map()
async function fixture(product = false) {
  if (!compiled.has(product)) compiled.set(product, build({
    absWorkingDir: uiRoot, stdin: { contents: `
      import './native/components/host-shims.js'
      ${product ? "import './native/components/editor-shim.js'" : ''}
      import { createShell, createTap } from './native/components/ops-core.js'
      import { on, off } from 'evtd'
      export { on, off }
      export const shell = createShell()
      export const root = shell.makeRoot('ROOT')
      export const child = shell.nodeOps.createElement('button')
      shell.nodeOps.insert(child, root)
      export const tap = createTap(shell)
    `, resolveDir: uiRoot },
    bundle: true, format: 'cjs', platform: 'neutral', write: false, target: 'es2020',
    conditions: ['require', 'default'], mainFields: ['module', 'main'], logLevel: 'silent',
  }))
  const module = { exports: {} }
  const sandbox = { module, exports: module.exports }
  runInNewContext((await compiled.get(product)).outputFiles[0].text, sandbox, { timeout: 10000 })
  return { ...module.exports, sandbox }
}

test('product editor shim preserves document listener registration and removal', async () => {
  const { child, tap, sandbox } = await fixture(true)
  const calls = []
  const capture = event => calls.push(['capture', event.target === child, event.eventPhase])
  const bubble = event => calls.push(['bubble', event.target === child, event.eventPhase])
  sandbox.document.addEventListener('click', capture, { capture: true, once: true })
  sandbox.document.addEventListener('click', bubble)
  tap(child.__id, '{"type":"click"}')
  assert.deepEqual(calls, [['capture', true, 1], ['bubble', true, 3]])
  sandbox.document.removeEventListener('click', bubble)
  tap(child.__id, '{"type":"click"}')
  assert.equal(calls.length, 2, 'both once removal and explicit removal use the same table')
})

test('element events traverse native document and window with real listener options', async () => {
  const { root, child, tap, sandbox } = await fixture()
  const calls = []
  const capture = event => calls.push(['window capture', event.eventPhase, event.target === child])
  sandbox.addEventListener('click', capture, true)
  sandbox.document.addEventListener('click', event => calls.push(['document capture', event.eventPhase, event.target === child]), true)
  child.addEventListener('click', event => calls.push(['target', event.eventPhase, event.target === child]))
  sandbox.document.addEventListener('click', event => calls.push(['document bubble', event.eventPhase, event.target === child]))
  sandbox.addEventListener('click', event => calls.push(['window bubble', event.eventPhase, event.target === child]))
  tap(child.__id, '{"type":"click"}')
  assert.deepEqual(calls, [['window capture', 1, true], ['document capture', 1, true], ['target', 2, true], ['document bubble', 3, true], ['window bubble', 3, true]])
  assert.equal(root.parentNode, sandbox.document)
  assert.equal(child.getRootNode(), sandbox.document)
  sandbox.removeEventListener('click', capture, true)
})

test('evtd delegated element and window listeners receive one matching native event', async () => {
  const { root, child, tap, on, off, sandbox } = await fixture()
  const calls = []
  const callback = event => calls.push([event.target === child, event.currentTarget === root])
  on('click', root, callback)
  tap(child.__id, '{"type":"click"}')
  assert.deepEqual(calls, [[true, true]], 'Naive delegates through window, not the element listener table')
  off('click', root, callback)
  tap(child.__id, '{"type":"click"}')
  assert.equal(calls.length, 1)
  let resized = 0
  const resize = () => resized++
  on('resize', sandbox.window, resize)
  sandbox.__vlineDispatchWindow('resize')
  assert.equal(resized, 1)
  off('resize', sandbox.window, resize)
})

test('delegated capture does not replace the stop hooks used by later native listeners', async () => {
  const { root, child, tap, on, sandbox } = await fixture()
  const calls = []
  on('click', root, () => calls.push('delegated capture'), true)
  child.addEventListener('click', event => { calls.push('target'); event.stopPropagation() })
  sandbox.addEventListener('click', () => calls.push('window bubble'))
  tap(child.__id, '{"type":"click"}')
  assert.deepEqual(calls, ['delegated capture', 'target'])
})

test('window listener after evtd still sees the real current target', async () => {
  const { root, child, tap, on, sandbox } = await fixture()
  let current
  on('click', root, () => {})
  sandbox.addEventListener('click', event => { current = event.currentTarget })
  tap(child.__id, '{"type":"click"}')
  assert.equal(current, sandbox.window)
})

test('native window once capture listeners remove correctly and cannot cancel resize', async () => {
  const { sandbox } = await fixture()
  const calls = []
  sandbox.addEventListener('resize', event => { event.preventDefault(); calls.push([event.eventPhase, event.defaultPrevented]) }, { once: true, capture: true })
  sandbox.__vlineDispatchWindow('resize')
  sandbox.__vlineDispatchWindow('resize')
  assert.deepEqual(calls, [[2, false]])
})
