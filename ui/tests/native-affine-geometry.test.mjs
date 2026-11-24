import test from 'node:test'
import assert from 'node:assert/strict'
import { build } from 'esbuild'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'

const require = createRequire(import.meta.url)
const { NATIVE_VUE, nativeVuePlugin } = require('../../tools/lib/ui-build-plugins.cjs')
const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '..')
const result = await build({
  stdin: { contents: `
    import { h, ref, onMounted } from 'vue'
    import { mountNative } from './native/components/starter-runtime.js'
    mountNative({ setup() {
      const element=ref()
      onMounted(()=>globalThis.testElement=element.value)
      return ()=>h('div',{ref:element})
    } })
  `, resolveDir: uiRoot },
  bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020',
  conditions: ['require', 'default'], mainFields: ['module', 'main'],
  define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
  alias: { vue: NATIVE_VUE }, nodePaths: [join(uiRoot, 'node_modules')], plugins: [nativeVuePlugin], logLevel: 'silent',
})

test('ResizeObserver fires for first layout and changed content size, not translation or unchanged frames', () => {
  const context = { console }
  runInNewContext(result.outputFiles[0].text, context, { timeout: 10000 })
  context.VLINE.mount('', '{}')
  try {
    const el = context.testElement, calls = []
    const observer = new context.ResizeObserver(entries => calls.push(entries))
    observer.observe(el)
    const send = (rect, size) => context.VLINE.setRects(JSON.stringify({ w: 640, h: 480,
      rects: { [el.__id]: rect }, sizes: { [el.__id]: size } }))
    const size = [100, 20, 96, 16, 4, 2, 88, 12]
    send([30, 40, 100, 20], size)
    assert.equal(calls.length, 1)
    send([50, 60, 100, 20], size)
    send([50, 60, 100, 20], size)
    assert.equal(calls.length, 1, 'position-only and identical native frames must not reschedule follower sizing')
    send([50, 60, 120, 20], [120, 20, 116, 16, 4, 2, 108, 12])
    assert.equal(calls.length, 2)
    observer.unobserve(el)
    observer.observe(el)
    send([50, 60, 120, 20], [120, 20, 116, 16, 4, 2, 108, 12])
    assert.equal(calls.length, 3, 'a newly observed target receives its initial measurement')
    observer.disconnect()
    send([50, 60, 120, 20], [120, 20, 116, 16, 4, 2, 108, 12])
    assert.equal(calls.length, 3)
  } finally { context.VLINE.unmount() }
})

test('unchanged viewport frames do not emit window resize while real viewport changes do', () => {
  const context = { console }
  runInNewContext(result.outputFiles[0].text, context, { timeout: 10000 })
  context.VLINE.mount('', '{}')
  try {
    const calls = []
    context.addEventListener('resize', () => calls.push([context.__vlineViewport.w, context.__vlineViewport.h]))
    for (const [w, h] of [[640, 480], [640, 480], [640, 480], [800, 480], [800, 600]]) {
      context.VLINE.setRects(JSON.stringify({ w, h, rects: {} }))
    }
    assert.deepEqual(calls, [[640, 480], [800, 480], [800, 600]], 'CSS animation frames are not window resize events')
  } finally { context.VLINE.unmount() }
})

test('logical window dimensions are published before native geometry and resize callbacks', () => {
  const context = { console }
  runInNewContext(result.outputFiles[0].text, context, { timeout: 10000 })
  context.VLINE.mount('', '{}')
  try {
    const el = context.testElement, calls = []
    const read = () => calls.push([context.window.innerWidth, context.window.innerHeight, el.getBoundingClientRect().width])
    context.addEventListener('resize', read)
    const stop = el.__observeNativeGeometry(read)
    const observer = new context.ResizeObserver(read)
    observer.observe(el)
    context.VLINE.setRects(JSON.stringify({ w: 960, h: 600, rects: { [el.__id]: [30, 40, 100, 20] } }))
    assert.ok(calls.length >= 3, 'geometry, viewport and size observers must all run')
    for (const call of calls) assert.deepEqual(call, [960, 600, 100])
    calls.length = 0
    context.VLINE.setRects(JSON.stringify({ w: 640, h: 360, rects: { [el.__id]: [30, 40, 100, 20] } }))
    assert.deepEqual(calls, [[640, 360, 100]])
    stop()
    observer.disconnect()
  } finally { context.VLINE.unmount() }
})

test('native geometry subscriptions use presented position without turning movement into ResizeObserver', () => {
  const context = { console }
  runInNewContext(result.outputFiles[0].text, context, { timeout: 10000 })
  context.VLINE.mount('', '{}')
  try {
    const el = context.testElement, calls = []
    assert.equal(typeof el.__observeNativeGeometry, 'function')
    const stop = el.__observeNativeGeometry(() => calls.push(el.getBoundingClientRect().x))
    const send = x => context.VLINE.setRects(JSON.stringify({ w: 640, h: 480,
      rects: { [el.__id]: [x, 20, 100, 40] }, frames: { [el.__id]: { transitions: [], animations: [], box: [0, 0, 100, 40] } } }))
    send(10); send(10); send(30); send(30)
    assert.deepEqual(calls, [10, 30], 'presented rect, not unchanged flow-box data, drives follower geometry')
    stop()
    send(50)
    assert.deepEqual(calls, [10, 30])
  } finally { context.VLINE.unmount() }
})

test('starter geometry keeps transformed DOMRect separate from layout dimensions and ResizeObserver', () => {
  const context = { console }
  runInNewContext(result.outputFiles[0].text, context, { timeout: 10000 })
  context.VLINE.mount('', '{}')
  try {
    const el = context.testElement
    assert.ok(el)
    const entries = []
    const observer = new context.ResizeObserver(values => entries.push(values[0]))
    observer.observe(el)
    const send = (rect, sizes) => context.VLINE.setRects(JSON.stringify({ w: 640, h: 480,
      rects: { [el.__id]: rect }, sizes: { [el.__id]: sizes } }))
    send([30, 40, 20, 100], [100, 20, 96, 16, 4, 2, 88, 12])
    assert.equal(el.getBoundingClientRect().width, 20)
    assert.equal(el.getBoundingClientRect().height, 100)
    assert.deepEqual([el.offsetWidth, el.offsetHeight, el.clientWidth, el.clientHeight], [100, 20, 96, 16])
    const observed = entries.at(-1).contentRect
    assert.deepEqual([observed.x, observed.y, observed.width, observed.height], [4, 2, 88, 12])
    send([30, 40, 20, 100], [120, 25, 116, 21, 4, 2, 108, 17])
    assert.equal(el.offsetWidth, 120, 'changed layout must publish even when world bounds are unchanged')
    assert.equal(entries.at(-1).contentRect.width, 108)
    send([30, 40, 20, 100], ['bad'])
    assert.equal(el.offsetWidth, 20, 'malformed optional dimensions fall back rather than leave stale data')
    observer.disconnect()
  } finally { context.VLINE.unmount() }
})
