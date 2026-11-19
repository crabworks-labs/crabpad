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
  stdin: { resolveDir: uiRoot, contents: `
    import { h } from 'vue'
    import { mountNative } from './native/components/starter-runtime.js'
    const nodes = globalThis.nodes = {}
    mountNative({ render: () => h('main', null, [
      h('button', { ref: el => nodes.open = el, onClick: () => nodes.file.click() }, 'Choose files'),
      h('input', { ref: el => nodes.file = el, type: 'file', accept: '.txt,.md', multiple: true, hidden: true }),
      h('input', { ref: el => nodes.text = el, type: 'text' }),
    ]) })
    VLINE.mount(null, '{}')
  ` },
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
function activate(f) {
  f.VLINE.input(JSON.stringify({ id: f.nodes.open.__id, type: 'click', nativeActivation: true }))
}
function requests(f) {
  return f.VLINE.take().split('\x1e').filter(op => op.split('\x1f')[2] === '__filePickerRequest')
    .map(op => ({ id: Number(op.split('\x1f')[1]), ...JSON.parse(op.split('\x1f')[3]) }))
}
const metadata = { handle: 'drop-1-1-1', name: '会议 notes.txt', size: 12, type: 'text/plain', lastModified: 1700000000000 }

test('a synchronous native click can activate a hidden file input once without sending a path', () => {
  const f = fixture()
  activate(f)
  assert.equal(JSON.parse(f.VLINE.diag()).error, '')
  assert.deepEqual(requests(f), [{ id: f.nodes.file.__id, request: 1 }])
  activate(f)
  assert.deepEqual(requests(f), [], 'one open picker cannot queue a second system dialog')
  assert.equal(f.nodes.file.files.length, 0)
  assert.equal(f.nodes.text.files, null)
  assert.equal(f.nodes.file.selectionStart, null)
})

test('file input activation outside a native event is rejected and cannot leak into a later task', async () => {
  const f = fixture()
  assert.throws(() => f.nodes.file.click(), error => error.name === 'NotAllowedError')
  assert.deepEqual(requests(f), [])
  activate(f)
  requests(f)
  f.VLINE.pickerResult(JSON.stringify({ request: 1, status: 'cancel' }))
  await Promise.resolve()
  assert.throws(() => f.nodes.file.click(), error => error.name === 'NotAllowedError')
  assert.deepEqual(requests(f), [])
})

test('selected file snapshots produce input then change with immutable metadata and acknowledged release', async () => {
  const f = fixture(), events = []
  for (const type of ['input', 'change', 'cancel']) f.nodes.file.addEventListener(type, event => events.push(event.type))
  activate(f)
  requests(f)
  f.VLINE.pickerResult(JSON.stringify({ request: 1, status: 'selected', files: [metadata] }))
  assert.deepEqual(events, ['input', 'change'])
  const files = f.nodes.file.files
  assert.equal(files.item(0), files[0])
  assert.equal(files.item(1), null)
  assert.equal(files[0].name, metadata.name)
  assert.equal(files[0].path, undefined)
  assert.equal(f.nodes.file.value, 'C:\\fakepath\\' + metadata.name)
  assert.throws(() => files.push(metadata), error => error.name === 'TypeError')
  const text = files[0].text()
  const raw = f.VLINE.take().split('\x1e').find(op => op.split('\x1f')[2] === '__fileRequest')
  assert.ok(raw, 'picker files reuse the asynchronous read-only capability channel')
  const read = JSON.parse(raw.split('\x1f')[3])
  f.VLINE.fileResult(JSON.stringify({ request: read.request, mode: 'text', ok: true, text: 'Hi 会议' }))
  assert.equal(await text, 'Hi 会议')
  const release = files[0].release()
  const released = JSON.parse(f.VLINE.take().split('\x1e').find(op => op.split('\x1f')[2] === '__fileRequest').split('\x1f')[3])
  assert.equal(released.mode, 'release')
  f.VLINE.fileResult(JSON.stringify({ request: released.request, mode: 'release', ok: true, text: '' }))
  await release
  await assert.rejects(files[0].text(), /released/)
  assert.throws(() => { f.nodes.file.value = 'C:/private.txt' }, error => error.name === 'InvalidStateError')
  f.nodes.file.value = ''
  assert.equal(f.nodes.file.files.length, 0)
  assert.equal(f.nodes.file.value, '')
})

test('cancel preserves the previous selected files and errors are attributed without a fabricated change', () => {
  const f = fixture(), events = []
  for (const type of ['input', 'change', 'cancel', 'fileerror']) f.nodes.file.addEventListener(type,
    event => events.push([event.type, event.error || '']))
  activate(f)
  requests(f)
  f.VLINE.pickerResult(JSON.stringify({ request: 1, status: 'selected', files: [metadata] }))
  const previous = f.nodes.file.files
  events.length = 0
  activate(f)
  requests(f)
  f.VLINE.pickerResult(JSON.stringify({ request: 2, status: 'cancel' }))
  assert.equal(f.nodes.file.files, previous)
  assert.deepEqual(events, [['cancel', '']])
  activate(f)
  requests(f)
  f.VLINE.pickerResult(JSON.stringify({ request: 3, status: 'error', error: 'file size limit exceeded (8 MiB)' }))
  assert.equal(f.nodes.file.files, previous)
  assert.deepEqual(events, [['cancel', ''], ['fileerror', 'file size limit exceeded (8 MiB)']])
})

test('disabled inputs and canceled synthetic clicks cannot request a system picker', () => {
  const f = fixture()
  f.nodes.file.disabled = true
  activate(f)
  assert.deepEqual(requests(f), [])
  f.nodes.file.disabled = false
  f.nodes.file.addEventListener('click', event => event.preventDefault())
  activate(f)
  assert.deepEqual(requests(f), [])
  assert.equal(JSON.parse(f.VLINE.diag()).error, '')
})

test('picker replies validate metadata and ignore retired or unmounted request identities', () => {
  const f = fixture(), events = []
  f.nodes.file.addEventListener('change', () => events.push('change'))
  activate(f)
  requests(f)
  assert.throws(() => f.VLINE.pickerResult(JSON.stringify({ request: 1, status: 'selected', files: [{ ...metadata, path: 'C:/private.txt' }] })), /Invalid native file transfer/)
  assert.equal(f.nodes.file.files.length, 0)
  f.VLINE.pickerResult(JSON.stringify({ request: 99, status: 'selected', files: [metadata] }))
  assert.deepEqual(events, [])
  f.VLINE.unmount()
  f.VLINE.pickerResult(JSON.stringify({ request: 1, status: 'selected', files: [metadata] }))
  assert.deepEqual(events, [])
})
