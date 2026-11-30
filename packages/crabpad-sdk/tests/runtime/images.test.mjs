import test from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'
import { createShell } from '../../vue-native/runtime/ops-core.js'

const requireUi = createRequire(new URL('../../../../ui/package.json', import.meta.url))
const { build } = requireUi('esbuild')

const require = createRequire(import.meta.url)
const plugins = require('../helpers/native-ui-compiler.cjs')
const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
const built = await build({
  stdin: { contents: `
    import { h, ref, nextTick } from 'vue'
    import { mountNative } from '../packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
    const source = ref('first.svg'), shown = ref(true)
    globalThis.seen = []
    globalThis.changeImage = async value => { source.value = value; await nextTick() }
    globalThis.hideImage = async () => { shown.value = false; await nextTick() }
    const record = e => { seen.push({ type:e.type, complete:e.target.complete, width:e.target.naturalWidth,
      height:e.target.naturalHeight, target:e.target.__id, current:e.currentTarget.__id,
      cancelable:e.cancelable, bubbles:e.bubbles, source:e.target.currentSrc }); e.preventDefault() }
    mountNative({ render:() => h('section', { ref:el=>globalThis.parent=el, onLoad:()=>seen.push('bubbled'), onError:()=>seen.push('bubbled-error') }, [
      shown.value ? h('img', { ref:el=>{if(el)globalThis.image=el}, src:source.value, onLoad:record, onError:record }) : null,
      h('img', { ref:el=>globalThis.emptyImage=el }),
    ]) })
    VLINE.mount(null, '{}')
  `, resolveDir: uiRoot },
  bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020',
  conditions: ['require', 'default'], mainFields: ['module', 'main'],
  define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
  alias: { vue: plugins.NATIVE_VUE }, nodePaths: [join(uiRoot, 'node_modules')], plugins: [plugins.nativeVuePlugin], logLevel: 'silent',
})

function fixture() {
  const f = { console }
  runInNewContext(built.outputFiles[0].text, f, { timeout: 10000 })
  f.VLINE.take()
  return f
}
function state(f, status, extra = {}) {
  assert.equal(typeof f.VLINE.imageState, 'function', 'every starter needs a host image-state consumer')
  f.VLINE.imageState(JSON.stringify([{ id: f.image.__id, request: f.image.__imageRequest,
    generation: '1:0', status, width: status === 'ready' ? 80 : 0, height: status === 'ready' ? 40 : 0,
    ...extra }]))
}

test('image source assignment resets readonly native dimensions before a load finishes', async () => {
  const f = fixture()
  try {
    assert.equal(f.image.src, 'first.svg')
    assert.equal(f.image.complete, false)
    assert.equal(f.image.naturalWidth, 0)
    assert.equal(f.emptyImage.complete, true, 'no source is complete without a load event')
    assert.equal(f.emptyImage.naturalHeight, 0)
    state(f, 'ready')
    assert.equal(f.image.naturalWidth, 80)
    const first = f.image.__imageRequest
    await f.changeImage('second.svg')
    assert.notEqual(f.image.__imageRequest, first)
    assert.equal(f.image.complete, false)
    assert.equal(f.image.naturalWidth, 0, 'old image metadata must not leak after src change')
    assert.equal(f.image.naturalHeight, 0)
    f.image.removeAttribute('src')
    assert.equal(f.image.complete, true)
    assert.equal(f.image.src, '')
  } finally { f.VLINE.unmount() }
})

test('load and error publish metadata first and do not bubble or repeat on a normal redraw', () => {
  const f = fixture()
  try {
    let captures = 0
    f.parent.addEventListener('load', () => captures++, true)
    state(f, 'pending')
    assert.equal(f.seen.length, 0)
    state(f, 'ready')
    state(f, 'ready')
    assert.equal(f.seen.length, 1)
    assert.equal(captures, 1)
    assert.deepEqual(JSON.parse(JSON.stringify(f.seen[0])), { type:'load', complete:true, width:80, height:40,
      target:f.image.__id, current:f.image.__id, cancelable:false, bubbles:false, source:'first.svg' })
    f.image.src = 'bad.svg'
    state(f, 'failed', { error:'SVG: unsupported element filter' })
    state(f, 'failed', { error:'SVG: unsupported element filter' })
    assert.equal(f.seen.length, 2)
    assert.equal(f.seen[1].type, 'error')
    assert.equal(f.seen[1].complete, true)
    assert.equal(f.seen[1].width, 0)
    assert.equal(f.seen[1].source, 'bad.svg')
  } finally { f.VLINE.unmount() }
})

test('stale source replies and replies after removal cannot fire image events', async () => {
  const f = fixture()
  try {
    const request = f.image.__imageRequest
    await f.changeImage('second.svg')
    state(f, 'ready', { request })
    assert.equal(f.seen.length, 0)
    assert.equal(f.image.complete, false)
    await f.hideImage()
    state(f, 'ready')
    assert.equal(f.seen.length, 0)
  } finally { f.VLINE.unmount() }
})

test('generation changes can reload the same source and image event properties use normal listeners', () => {
  const f = fixture()
  try {
    let propertyCalls = 0
    f.image.onload = () => propertyCalls++
    state(f, 'ready')
    state(f, 'pending', { generation:'1:1' })
    assert.equal(f.image.complete, false)
    state(f, 'ready', { generation:'1:1', width:120, height:60 })
    assert.equal(f.seen.length, 2)
    assert.equal(propertyCalls, 2)
    assert.equal(f.image.naturalWidth, 120)
    f.image.onload = null
    state(f, 'ready', { generation:'1:2' })
    assert.equal(propertyCalls, 2)
  } finally { f.VLINE.unmount() }
})

test('malformed image-state payload cannot turn a pending image into successful zero dimensions', () => {
  const f = fixture()
  try {
    for (const extra of [{ width:-1 }, { width:0 }, { height:null }, { status:'unexpected' }, { generation:null }]) {
      assert.throws(() => state(f, 'ready', extra), /image|state|payload/i)
      assert.equal(f.image.complete, false)
      assert.equal(f.image.naturalWidth, 0)
    }
    assert.equal(f.seen.length, 0)
  } finally { f.VLINE.unmount() }
})

test('a stale resource generation cannot overwrite a newer image result', () => {
  const f = fixture()
  try {
    state(f, 'ready', { generation:'1:2', width:120, height:60 })
    state(f, 'failed', { generation:'1:1', error:'stale result' })
    assert.equal(f.image.naturalWidth, 120)
    assert.equal(f.image.complete, true)
    assert.equal(f.seen.length, 1)
  } finally { f.VLINE.unmount() }
})

test('settled image state survives cache-pending without a duplicate terminal event', () => {
  const f = fixture()
  try {
    state(f, 'ready')
    state(f, 'pending')
    assert.equal(f.image.complete, true, 'cache eviction is not a new element image request')
    assert.equal(f.image.naturalWidth, 80)
    state(f, 'ready')
    assert.equal(f.seen.length, 1)
  } finally { f.VLINE.unmount() }
})

test('static and cloned image nodes carry separate source request state and readonly properties', () => {
  const shell = createShell()
  const root = shell.makeRoot('ROOT')
  const [image] = shell.nodeOps.insertStaticContent('<img src="static.svg">', root, null)
  assert.equal(image.src, 'static.svg')
  assert.equal(image.complete, false)
  const cloned = shell.nodeOps.cloneNode(image)
  shell.nodeOps.insert(cloned, root, null)
  assert.notEqual(cloned.__id, image.__id)
  assert.equal(cloned.src, 'static.svg')
  assert.equal(cloned.complete, false, 'cloning cannot retain empty-image complete state')
  assert.match(shell.take(), new RegExp(`p\\x1f${cloned.__id}\\x1fsrc\\x1fstatic.svg`))
  assert.throws(() => { cloned.naturalWidth = 7 }, TypeError)
  assert.equal(cloned.naturalWidth, 0)
})

test('image callbacks can replace or detach later targets without consuming their stale replies', () => {
  for (const action of ['replace', 'detach']) {
    const shell = createShell(), root = shell.makeRoot('ROOT')
    const first = shell.nodeOps.createElement('img'), second = shell.nodeOps.createElement('img')
    shell.nodeOps.insert(first, root, null)
    shell.nodeOps.insert(second, root, null)
    first.src = 'first.svg'; second.src = 'second.svg'
    let secondCalls = 0
    first.onload = () => action === 'replace' ? second.src = 'new.svg' : shell.nodeOps.remove(second)
    second.onload = () => secondCalls++
    const replies = [first, second].map(el => ({ id:el.__id, request:el.__imageRequest, generation:'1:0', status:'ready', width:12, height:8 }))
    shell.imageState(JSON.stringify(replies))
    assert.equal(secondCalls, 0, action)
    assert.equal(second.complete, false, 'stale result cannot publish dimensions')
  }
})

test('one throwing image listener is diagnosed without suppressing another listener or target', () => {
  const shell = createShell(), root = shell.makeRoot('ROOT')
  const first = shell.nodeOps.createElement('img'), second = shell.nodeOps.createElement('img')
  shell.nodeOps.insert(first, root, null); shell.nodeOps.insert(second, root, null)
  first.src = 'first.svg'; second.src = 'second.svg'
  const calls = []
  first.onload = () => { throw Error('image listener fixture failure') }
  first.addEventListener('load', () => calls.push('first'))
  second.onload = () => calls.push('second')
  shell.imageState(JSON.stringify([first, second].map(el => ({ id:el.__id, request:el.__imageRequest, generation:'1:0', status:'ready', width:12, height:8 }))))
  assert.deepEqual(calls, ['first', 'second'])
  assert.match(shell.errs.error, /image listener fixture failure/)
})

test('static image request metadata is emitted after its native node is created', () => {
  const shell = createShell(), root = shell.makeRoot('ROOT')
  const [image] = shell.nodeOps.insertStaticContent('<img src="static.svg">', root, null)
  const ops = shell.take().split('\x1e').map(op => op.split('\x1f'))
  const create = ops.findIndex(op => op[0] === 'c' && Number(op[1]) === image.__id)
  const request = ops.findIndex(op => op[0] === 'p' && Number(op[1]) === image.__id && op[2] === '__imageRequest')
  assert.ok(create >= 0 && request > create, `Rust ignores props preceding Create: create=${create} request=${request}`)
  assert.equal(Number(ops[request][3]), image.__imageRequest)
})
