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
