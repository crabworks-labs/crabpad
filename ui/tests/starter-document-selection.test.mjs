import test from 'node:test'
import assert from 'node:assert/strict'
import { build } from 'esbuild'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'

const require = createRequire(import.meta.url)
const plugins = require('../../tools/lib/ui-build-plugins.cjs')
const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '..')
const built = await build({
  stdin: { contents: `
    import { h } from 'vue'
    import { mountNative } from './native/components/starter-runtime.js'
    mountNative({render:()=>h('div',{ref:el=>{globalThis.owner=el}},'A😀e\\u0301你Z')})
    VLINE.mount(null, '{}')
  `, resolveDir: uiRoot },
  bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020',
  conditions: ['require', 'default'], mainFields: ['module', 'main'],
  define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
  alias: { vue: plugins.NATIVE_VUE }, nodePaths: [join(uiRoot, 'node_modules')], plugins: [plugins.nativeVuePlugin], logLevel: 'silent',
})

function fixture() {
  const module = { exports: {} }, sandbox = { module, exports: module.exports }
  runInNewContext(built.outputFiles[0].text, sandbox, { timeout: 10000 })
  sandbox.VLINE.take()
  return sandbox
}

function confirm(f, changes = {}) {
  return f.VLINE.input(JSON.stringify({ id: f.owner.__id, type: 'documentselection',
    text: '😀e\u0301', selectionStart: 1, selectionEnd: 5, selectionDirection: 'backward', ...changes }))
}

test('native static selection is readable before the noncancelable document selectionchange', () => {
  const f = fixture(), events = []
  assert.equal(typeof f.document.getSelection, 'function', 'a reported static selection must have an author-facing read consumer')
  f.document.addEventListener('selectionchange', event => {
    const selection = f.document.getSelection()
    events.push({ text: String(selection), anchor: selection.anchorOffset, focus: selection.focusOffset,
      node: selection.anchorNode, type: event.type, target: event.target, bubbles: event.bubbles, cancelable: event.cancelable })
    event.preventDefault()
  })
  f.addEventListener('selectionchange', () => assert.fail('document selectionchange must not bubble into window'))
  assert.equal(confirm(f), '0')
  assert.equal(events.length, 1)
  assert.equal(events[0].text, '😀e\u0301')
  assert.equal(events[0].anchor, 5)
  assert.equal(events[0].focus, 1)
  assert.equal(events[0].node, f.owner)
  assert.equal(events[0].target, f.document)
  assert.equal(events[0].bubbles, false)
  assert.equal(events[0].cancelable, false)
})

test('static selection echoes do not mutate the component text or issue an editable-input request', () => {
  const f = fixture(), before = f.owner.textContent
  confirm(f)
  assert.equal(f.owner.textContent, before)
  assert.notEqual(f.owner.value, '😀e\u0301', 'selected text is not a v-model value update')
  assert.doesNotMatch(f.VLINE.take(), /__selectionRequest|__inputValue/, 'a host echo must not become an editing request loop')
  assert.equal(f.document.activeElement, null)
})

test('static selection clears on host revocation and runtime unmount', () => {
  const f = fixture()
  confirm(f)
  assert.equal(String(f.document.getSelection()), '😀e\u0301')
  confirm(f, { text: '', selectionStart: 0, selectionEnd: 0, selectionDirection: 'none' })
  assert.equal(String(f.document.getSelection()), '')
  assert.equal(f.document.getSelection().isCollapsed, true)
  confirm(f)
  f.VLINE.unmount()
  assert.equal(String(f.document.getSelection()), '', 'an old runtime cannot retain selected text after unmount')
  assert.equal(f.document.getSelection().anchorNode, null)
})
