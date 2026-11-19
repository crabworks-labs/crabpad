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
    mountNative({render:()=>h('section',{ref:el=>{globalThis.parent=el}},[
      h('div',{ref:el=>{globalThis.zone=el}},'Drop files here')
    ])})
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
const file = { handle: 'drop-1-1-2', name: '会议 notes.txt', size: 12, type: 'text/plain', lastModified: 1700000000000 }
function send(f, type, extra = {}) {
  return f.VLINE.input(JSON.stringify({ id:f.zone.__id, type, clientX:12.5, clientY:8, files:[], ...extra }))
}

test('native dragover exposes a protected Files transfer and its cancellation reaches the host', () => {
  const f = fixture(), calls = []
  f.parent.addEventListener('dragover', event => {
    calls.push(event)
    assert.ok(event.dataTransfer, 'file drags require a DataTransfer facade, not an untyped files property')
    assert.deepEqual(Array.from(event.dataTransfer.types), ['Files'])
    assert.equal(event.dataTransfer.files.length, 0, 'hover is protected mode; files become readable only on drop')
    assert.equal(event.dataTransfer.getData('text/uri-list'), '', 'native paths are not exposed through clipboard formats')
    event.preventDefault()
  })
  assert.equal(send(f, 'dragover'), '1')
  assert.equal(calls.length, 1)
  assert.equal(calls[0].target, f.zone)
  assert.equal(calls[0].currentTarget, null, 'currentTarget is reset after dispatch')
  assert.equal(calls[0].clientX, 12.5)
  assert.equal(calls[0].clientY, 8)
})

test('native drop exposes immutable file metadata and opaque handles without paths or arbitrary IO', () => {
  const f = fixture(), phases = []
  f.zone.addEventListener('drop', event => {
    assert.ok(event.dataTransfer, 'native drop must expose host-validated resources')
    const transfer = event.dataTransfer
    phases.push(event.type)
    assert.equal(transfer.files.length, 1)
    assert.equal(transfer.files.item(0), transfer.files[0])
    assert.equal(transfer.files.item(99), null)
    assert.deepEqual(Object.fromEntries(Object.keys(file).map(key => [key, transfer.files[0][key]])), file)
    assert.equal(transfer.items.length, 1)
    assert.equal(transfer.items[0].kind, 'file')
    assert.equal(transfer.items[0].getAsFile(), transfer.files[0])
    assert.equal(transfer.files[0].path, undefined)
    assert.equal(typeof transfer.files[0].text, 'function', 'file IO is a host-scoped asynchronous request, not direct JS disk access')
    assert.equal(typeof transfer.files[0].arrayBuffer, 'function')
    assert.equal(event.files, undefined, 'raw transport fields are not a second unvalidated resource surface')
    assert.throws(() => { transfer.files[0].size = 999 }, error => error.name === 'TypeError')
    assert.throws(() => transfer.files.push(file), error => error.name === 'TypeError')
    event.preventDefault()
  })
  assert.equal(send(f, 'drop', { files:[file] }), '1', f.VLINE.diag())
  assert.deepEqual(phases, ['drop'])
  assert.doesNotMatch(f.VLINE.take(), /__inputValue|__selectionRequest/, 'dropping a file does not edit a text input')
})

test('dragenter bubbles while dragleave is noncancelable and invalid handles fail closed', () => {
  const f = fixture(), seen = []
  for (const type of ['dragenter','dragleave']) f.parent.addEventListener(type, event => {
    seen.push([event.type,event.cancelable])
    event.preventDefault()
  })
  assert.equal(send(f, 'dragenter'), '1')
  assert.equal(send(f, 'dragleave'), '0')
  assert.deepEqual(seen, [['dragenter',true],['dragleave',false]])
  for (const invalid of [
    { ...file, handle:'../../private.txt' }, { ...file, path:'C:/private.txt' },
    { ...file, name:'../notes.txt' }, { ...file, size:-1 }, { ...file, size:NaN },
  ]) {
    assert.throws(() => send(f, 'drop', { files:[invalid] }), /Invalid native file transfer/)
  }
  assert.throws(() => send(f, 'drop', { files:Array(33).fill(file) }), /Invalid native file transfer/)
})
