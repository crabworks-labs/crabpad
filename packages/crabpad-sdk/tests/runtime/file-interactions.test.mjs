import { test, describe } from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'

const requireUi = createRequire(new URL('../../../../ui/package.json', import.meta.url))
const { build } = requireUi('esbuild')

await describe("File drop", async () => {
  const require = createRequire(import.meta.url)
  const plugins = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const built = await build({
    stdin: { contents: `
    import { h } from 'vue'
    import { mountNative } from '../packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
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
})

await describe("File picker", async () => {
  const require = createRequire(import.meta.url)
  const plugins = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const built = await build({
    stdin: { resolveDir: uiRoot, contents: `
    import { h } from 'vue'
    import { mountNative } from '../packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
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
})

await describe("Document selection", async () => {
  const require = createRequire(import.meta.url)
  const plugins = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const built = await build({
    stdin: { contents: `
    import { h } from 'vue'
    import { mountNative } from '../packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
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
})

await describe("Dropped file access", async () => {
  const require = createRequire(import.meta.url)
  const plugins = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const built = await build({
    stdin: { contents: `
    import { h } from 'vue'
    import { mountNative } from '../packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
    mountNative({render:()=>h('div',{ref:el=>{globalThis.zone=el}},'Drop here')})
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

  const file = { handle: 'drop-1-1-1', name: '会议.txt', size: 7, lastModified: 0, type: 'text/plain' }

  test('native file drop exposes a read-only host capability, never the original filesystem path', () => {
    const f = fixture()
    let received
    f.zone.addEventListener('drop', event => { received = event; event.preventDefault() })
    assert.equal(f.VLINE.input(JSON.stringify({ id: f.zone.__id, type: 'drop', clientX: 20, clientY: 30, files: [file] })), '1')
    assert.ok(received.dataTransfer, 'drop must carry a real component-facing data transfer contract')
    assert.deepEqual(Array.from(received.dataTransfer.types), ['Files'])
    const dropped = received.dataTransfer.files[0]
    assert.equal(dropped.name, '会议.txt')
    assert.equal(dropped.size, 7)
    assert.equal(dropped.path, undefined)
    assert.equal(Object.isFrozen(dropped), true)
    assert.equal(Object.isFrozen(received.dataTransfer.files), true)
    assert.equal(typeof dropped.text, 'function')
    assert.equal(typeof dropped.arrayBuffer, 'function')
    assert.equal(typeof dropped.release, 'function')
    assert.equal(received.dataTransfer.getData('text/plain'), '', 'private paths must not leak through text/URI fallbacks')
  })

  test('hover advertises Files but cannot mint a readable handle before a host-accepted drop', () => {
    const f = fixture()
    let received
    f.zone.addEventListener('dragover', event => { received = event; event.preventDefault() })
    assert.equal(f.VLINE.input(JSON.stringify({ id: f.zone.__id, type: 'dragover', files: [] })), '1')
    assert.ok(received.dataTransfer)
    assert.deepEqual(Array.from(received.dataTransfer.types), ['Files'])
    assert.equal(received.dataTransfer.files.length, 0)
  })

  test('file text and bytes are asynchronous private requests with host-confirmed results', async () => {
    const f = fixture()
    let dropped
    f.zone.addEventListener('drop', event => { dropped = event.dataTransfer?.files[0] })
    f.VLINE.input(JSON.stringify({ id: f.zone.__id, type: 'drop', files: [file] }))
    assert.ok(dropped, 'the native drop consumer must create an accepted file capability')
    assert.equal(typeof f.VLINE.fileResult, 'function', 'background host results need their own non-DOM callback')
    const pending = dropped.text()
    const records = f.VLINE.take().split('\x1e').map(record => record.split('\x1f'))
    const request = records.find(fields => fields[2] === '__fileRequest')
    assert.ok(request, 'text() must ask Rust rather than reading a path in JS')
    const value = JSON.parse(request[3])
    assert.equal(value.handle, file.handle)
    assert.equal(value.mode, 'text')
    f.VLINE.fileResult(JSON.stringify({ request: value.request, ok: true, mode: 'text', text: 'Hi 会议' }))
    assert.equal(await pending, 'Hi 会议')
    const bytes = dropped.arrayBuffer()
    const next = f.VLINE.take().split('\x1e').map(record => record.split('\x1f')).find(fields => fields[2] === '__fileRequest')
    const binary = JSON.parse(next[3])
    f.VLINE.fileResult(JSON.stringify({ request: binary.request, ok: true, mode: 'bytes', base64: 'QQD/' }))
    assert.deepEqual(Array.from(new Uint8Array(await bytes)), [65, 0, 255])
  })

  test('concurrent file reads survive one native take without collapsing to the last private prop', async () => {
    const f = fixture()
    let dropped
    f.zone.addEventListener('drop', event => { dropped = event.dataTransfer?.files[0] })
    f.VLINE.input(JSON.stringify({ id: f.zone.__id, type: 'drop', files: [file] }))
    const first = dropped.text()
    const second = dropped.arrayBuffer()
    const records = f.VLINE.take().split('\x1e').map(record => record.split('\x1f'))
    const requests = records.filter(fields => fields[2] === '__fileRequest').flatMap(fields => {
      const request = JSON.parse(fields[3])
      return Array.isArray(request) ? request : [request]
    })
    // Tree::PatchProp retains only the final value of one private key. Two writes
    // with the same key in one take are not two host requests.
    const lastRecord = records.filter(fields => fields[2] === '__fileRequest').at(-1)
    const last = JSON.parse(lastRecord[3])
    assert.equal(Array.isArray(last) ? last.length : 1, 2, 'both reads must be encoded in the one arena prop that survives replay')
    assert.equal(requests.length, 2)
    for (const request of requests) f.VLINE.fileResult(JSON.stringify({ request: request.request, ok: true,
      mode: request.mode, ...(request.mode === 'text' ? { text: 'concurrent' } : { base64: 'QQ==' }) }))
    assert.equal(await first, 'concurrent')
    assert.deepEqual(Array.from(new Uint8Array(await second)), [65])
  })

  test('requests remain in the surviving arena batch until Rust acknowledges their admission', async () => {
    const f = fixture()
    let dropped
    f.zone.addEventListener('drop', event => { dropped = event.dataTransfer.files[0] })
    f.VLINE.input(JSON.stringify({ id: f.zone.__id, type: 'drop', files: [file] }))
    const first = dropped.text()
    const initial = JSON.parse(f.VLINE.take().split('\x1e').find(record => record.split('\x1f')[2] === '__fileRequest').split('\x1f')[3])
    const second = dropped.arrayBuffer()
    const later = JSON.parse(f.VLINE.take().split('\x1e').find(record => record.split('\x1f')[2] === '__fileRequest').split('\x1f')[3])
    assert.equal(Array.isArray(later) ? later.length : 1, 2, 'a later geometry callback cannot overwrite an earlier unconsumed request')
    assert.equal(typeof f.VLINE.fileAck, 'function')
    f.VLINE.fileAck(JSON.stringify([initial.request, later.find(request => request.mode === 'bytes').request]))
    assert.doesNotMatch(f.VLINE.take(), /__fileRequest/, 'acknowledgement prevents an endless geometry invalidation loop')
    for (const request of later) f.VLINE.fileResult(JSON.stringify({ request: request.request, ok: true,
      mode: request.mode, ...(request.mode === 'text' ? { text: 'retained' } : { base64: 'QQ==' }) }))
    assert.equal(await first, 'retained')
    assert.deepEqual(Array.from(new Uint8Array(await second)), [65])
  })

  test('file errors are noncancelable notifications and preserve their host attribution', () => {
    const f = fixture()
    let received
    f.zone.addEventListener('fileerror', event => { received = event; event.preventDefault() })
    assert.equal(f.VLINE.input(JSON.stringify({ id: f.zone.__id, type: 'fileerror', error: 'file worker queue limit exceeded' })), '0')
    assert.equal(received.cancelable, false)
    assert.equal(received.defaultPrevented, false)
    assert.equal(received.error, 'file worker queue limit exceeded')
  })

  test('release remains observable and does not silently lose its host request at the read limit', async () => {
    const f = fixture()
    let dropped
    f.zone.addEventListener('drop', event => { dropped = event.dataTransfer.files[0] })
    f.VLINE.input(JSON.stringify({ id: f.zone.__id, type: 'drop', files: [file] }))
    const reads = Array.from({ length: 64 }, () => assert.rejects(dropped.text(), /released/i))
    const released = dropped.release()
    assert.equal(typeof released?.then, 'function', 'release returns host confirmation or a readable failure, not silent fire-and-forget')
    const requests = f.VLINE.take().split('\x1e').filter(record => record.split('\x1f')[2] === '__fileRequest')
      .flatMap(record => { const value = JSON.parse(record.split('\x1f')[3]); return Array.isArray(value) ? value : [value] })
    const request = requests.find(request => request.mode === 'release')
    assert.ok(request, 'the release command needs capacity even when 64 reads were pending')
    f.VLINE.fileResult(JSON.stringify({ request: request.request, mode: 'release', ok: true, text: '' }))
    await released
    await Promise.all(reads)
  })

  test('release failures reject their returned confirmation instead of disappearing in a catch', async () => {
    const f = fixture()
    let dropped
    f.zone.addEventListener('drop', event => { dropped = event.dataTransfer.files[0] })
    f.VLINE.input(JSON.stringify({ id: f.zone.__id, type: 'drop', files: [file] }))
    const released = dropped.release()
    assert.equal(typeof released?.then, 'function')
    const rejected = assert.rejects(released, /queue limit/)
    const value = JSON.parse(f.VLINE.take().split('\x1e').find(record => record.split('\x1f')[2] === '__fileRequest').split('\x1f')[3])
    f.VLINE.fileResult(JSON.stringify({ request: value.request, mode: 'release', ok: false, error: 'file worker queue limit exceeded' }))
    await rejected
    assert.equal(JSON.parse(f.VLINE.diag()).error, '', 'an error handled by the author is not a fatal scene diagnostic')
  })

  test('a handled release refusal can retry once the worker queue has room and reclaim its snapshot', async () => {
    const f = fixture()
    let dropped
    f.zone.addEventListener('drop', event => { dropped = event.dataTransfer.files[0] })
    f.VLINE.input(JSON.stringify({ id: f.zone.__id, type: 'drop', files: [file] }))
    const snapshots = new Map([[file.handle, Buffer.from('notes!\n')]])
    const requests = () => f.VLINE.take().split('\x1e').map(op => op.split('\x1f'))
      .filter(([, , key]) => key === '__fileRequest').flatMap(([, , , json]) => JSON.parse(json))
    const serveRelease = (busy) => {
      const batch = requests()
      assert.equal(batch.length, 1, 'each attempt must submit exactly one release to the worker')
      const [request] = batch
      assert.equal(request.mode, 'release')
      f.VLINE.fileAck(JSON.stringify([request.request]))
      const ok = !busy && snapshots.delete(request.handle)
      f.VLINE.fileResult(JSON.stringify({ request: request.request, mode: request.mode, ok,
        ...(ok ? { text: '' } : { error: busy ? 'file worker queue limit exceeded' : 'unknown file' }) }))
      return request.request
    }
    const first = dropped.release()
    assert.equal(dropped.release(), first)
    const refused = serveRelease(true)
    await assert.rejects(first, /queue limit/)
    assert.equal(snapshots.get(file.handle).length, file.size, 'a refused command did not reclaim the snapshot')

    const retry = dropped.release()
    assert.equal(dropped.release(), retry)
    assert.ok(serveRelease(false) > refused, 'retry needs a fresh request id')
    await retry
    assert.equal(dropped.release(), retry)
    assert.deepEqual(requests(), [])
    await assert.rejects(dropped.text(), /released/)
    assert.equal(snapshots.size, 0)
    assert.equal([...snapshots.values()].reduce((n, bytes) => n + bytes.length, 0), 0)
    assert.equal(JSON.parse(f.VLINE.diag()).error, '', 'a failure handled by the author must not poison the scene')
  })

  test('released files and runtime unmount reject pending reads and do not retain host capabilities', async () => {
    const f = fixture()
    let dropped
    f.zone.addEventListener('drop', event => { dropped = event.dataTransfer?.files[0] })
    f.VLINE.input(JSON.stringify({ id: f.zone.__id, type: 'drop', files: [file] }))
    assert.ok(dropped)
    dropped.release()
    assert.match(f.VLINE.take(), /__fileRequest/)
    await assert.rejects(dropped.text(), /released|unavailable/i)
    f.VLINE.input(JSON.stringify({ id: f.zone.__id, type: 'drop', files: [{ ...file, handle: 'drop-1-1-2' }] }))
    const pending = dropped.text()
    const rejected = assert.rejects(pending, /unmount|disposed/i)
    f.VLINE.unmount()
    await rejected
  })
})
