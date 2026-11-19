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
    globalThis.seen = []
    mountNative({ render: () => h('section', { onScroll: () => seen.push('bubbled') }, [
      h('div', { ref: el => { globalThis.scroller = el }, onScroll: e => {
        seen.push({ left:e.target.scrollLeft, top:e.target.scrollTop, width:e.target.scrollWidth,
          height:e.target.scrollHeight, bubbles:e.bubbles, cancelable:e.cancelable }); e.preventDefault()
      } }, [h('span', 'Long content')]),
    ]) })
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
function feedback(f, scroll) {
  return f.VLINE.setRects(JSON.stringify({ w:400, h:300, rects:{ [f.scroller.__id]:[20,30,120,80] },
    sizes:{ [f.scroller.__id]:[120,80,120,80,0,0,120,80] }, scrolls:{ [f.scroller.__id]:scroll } }))
}
function requests(f) {
  return f.VLINE.take().split('\x1e').filter(op => op.includes('__scrollRequest'))
    .map(op => JSON.parse(op.split('\x1f')[3]))
}

test('scroll feedback uses host content extents and updates offsets before one non-bubbling notification', () => {
  const f = fixture()
  feedback(f, [0,40,280,500])
  assert.equal(f.scroller.scrollTop, 40)
  assert.equal(f.scroller.scrollHeight, 500)
  assert.equal(f.scroller.scrollWidth, 280)
  assert.deepEqual(Array.from(f.seen, value => ({ ...value })), [{ left:0, top:40, width:280, height:500, bubbles:false, cancelable:false }])
  feedback(f, [0,40,280,500])
  assert.equal(f.seen.length, 1, 'an unchanged frame must not emit another scroll event')
  assert.equal(requests(f).length, 0, 'host feedback cannot become a scroll request loop')
})

test('scroll setters merge pending axes but readable offsets remain host-confirmed', () => {
  const f = fixture()
  feedback(f, [10,20,280,500])
  f.VLINE.take()
  f.scroller.scrollTop = 100
  f.scroller.scrollLeft = 30
  assert.equal(f.scroller.scrollTop, 20, 'JS cannot claim the host already scrolled')
  assert.deepEqual(requests(f), [{ top:100 }, { top:100, left:30 }])
  feedback(f, [30,100,280,500])
  assert.equal(f.scroller.scrollTop, 100)
  assert.equal(f.scroller.scrollLeft, 30)
  assert.equal(requests(f).length, 0)
})

test('scrollTo and scrollBy compose pending requests without fabricating geometry or dropping an omitted axis', () => {
  const f = fixture()
  feedback(f, [10,20,280,500])
  f.VLINE.take()
  f.scroller.scrollTo({ top:100, behavior:'auto' })
  f.scroller.scrollBy({ top:25 })
  f.scroller.scrollBy(5, -10)
  assert.deepEqual(requests(f), [{ top:100 }, { top:125 }, { top:115, left:15 }])
  assert.equal(f.scroller.scrollTop, 20)
  assert.throws(() => f.scroller.scrollTo({ top:0, behavior:'smooth' }), /smooth scrolling is not supported/)
  assert.throws(() => f.scroller.scrollTo({ top:Infinity }), /finite scroll offset/)
})

test('scroll sizes remain read-only and invalid host payload cannot partially change offsets', () => {
  const f = fixture()
  feedback(f, [10,20,280,500])
  assert.throws(() => { f.scroller.scrollHeight = 1 }, TypeError)
  assert.throws(() => feedback(f, [30,-1,280,500]), /Invalid scroll-state payload/)
  assert.equal(f.scroller.scrollLeft, 10)
  assert.equal(f.scroller.scrollTop, 20)
})

test('detached scroll nodes ignore late frame callbacks and cannot retain scrolling requests', () => {
  const f = fixture(), el = f.scroller
  f.VLINE.unmount()
  f.VLINE.take()
  f.VLINE.setRects(JSON.stringify({ w:400, h:300, scrolls:{ [el.__id]:[0,80,280,500] } }))
  assert.equal(f.seen.length, 0)
  el.scrollTop = 30
  assert.equal(requests(f).length, 0)
})
