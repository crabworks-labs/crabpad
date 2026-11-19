import test from 'node:test'
import assert from 'node:assert/strict'
import { build } from 'esbuild'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'

const require = createRequire(import.meta.url)
const { NATIVE_VUE, CSSR_NATIVE, nativeVuePlugin } = require('../../tools/lib/ui-build-plugins.cjs')
const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '..')
const result = await build({
  stdin: { contents: `
    import './native/components/host-shims.js'
    import { h, ref, nextTick } from 'vue'
    import { VBinder, VTarget, VFollower } from 'vueuc'
    import { mountNative } from './native/components/starter-runtime.js'
    mountNative({ setup() {
      const shown = ref(true), generation = ref(0)
      globalThis.testControls = {
        flush: () => nextTick(),
        show: value => { shown.value = value; return nextTick() },
        replace: () => { generation.value++; return nextTick() },
      }
      return () => h(VBinder, null, { default: () => [
        h(VTarget, null, { default: () => h('button', {
          key: generation.value, ref: el => { if (el) globalThis.testTarget = el }
        }, 'Anchor') }),
        h(VFollower, { ref: instance => { if (instance) globalThis.testFollower = instance },
          show: shown.value, placement: 'bottom-start', teleportDisabled: true, flip: false, zindexable: false },
          { default: () => h('div', null, 'Popup') }),
      ] })
    } })
  `, resolveDir: uiRoot },
  bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020',
  conditions: ['require', 'default'], mainFields: ['module', 'main'],
  define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
  alias: { vue: NATIVE_VUE, '@css-render/vue3-ssr': CSSR_NATIVE },
  nodePaths: [join(uiRoot, 'node_modules')], plugins: [nativeVuePlugin], logLevel: 'silent',
})

async function context() {
  const errors = []
  const vm = { console: { log() {}, warn(...values) { errors.push(values.join(' ')) },
    error(...values) { errors.push(values.join(' ')) } } }
  runInNewContext(result.outputFiles[0].text, vm, { timeout: 10000 })
  vm.VLINE.mount('', '{}')
  await vm.testControls.flush()
  assert.equal(JSON.parse(vm.VLINE.diag()).error, '')
  assert.deepEqual(errors, [])
  return vm
}

function send(vm, x = 50, offsetX = 0) {
  const target = vm.testTarget, follower = vm.testFollower.followerRef, offset = vm.testFollower.offsetContainerRef
  assert.ok(target && follower && offset, 'real VBinder/VTarget/VFollower DOM must be mounted')
  vm.VLINE.setRects(JSON.stringify({ w: 640, h: 480, rects: {
    1: [0, 0, 640, 480], [target.__id]: [x, 60, 100, 20],
    [offset.__id]: [offsetX, 0, 640, 0], [follower.__id]: [0, 0, 40, 20],
  } }))
  return follower
}

function translation(el) {
  const match = /^translateX\(([-\d.]+)px\) translateY\(([-\d.]+)px\)/.exec(el.style.transform)
  assert.ok(match, `expected an actual Follower transform, got ${el.style.transform}`)
  return match.slice(1).map(Number)
}

test('real vueuc Follower tracks target and offset-container movement without repeated window resize or RO', async () => {
  const vm = await context()
  let observer
  try {
    const resizes = [], sizes = []
    vm.addEventListener('resize', () => resizes.push(1))
    observer = new vm.ResizeObserver(entries => sizes.push(entries[0].contentRect.width))
    observer.observe(vm.testTarget)
    const follower = send(vm)
    const initial = translation(follower)
    vm.VLINE.take()
    send(vm, 90)
    assert.deepEqual(translation(follower), [initial[0] + 40, initial[1]], 'presented target displacement must reach the real component')
    vm.VLINE.take()
    send(vm, 90, 20)
    assert.deepEqual(translation(follower), [initial[0] + 20, initial[1]], 'offset-container displacement must also reach the real component')
    vm.VLINE.take()
    for (let i = 0; i < 8; i++) {
      send(vm, 90, 20)
      assert.equal(vm.VLINE.take(), '', `stable presented frame ${i} must not manufacture new layout ops`)
    }
    assert.equal(resizes.length, 1)
    assert.deepEqual(sizes, [100])
    assert.equal(JSON.parse(vm.VLINE.diag()).error, '')
  } finally { observer?.disconnect(); vm.VLINE.unmount() }
})

test('real Follower releases subscriptions when hidden, changes target ownership and cleans up on unmount', async () => {
  const vm = await context()
  try {
    send(vm)
    const old = vm.testTarget
    assert.ok(old.__nativeGeometryObservers?.size > 0, 'active follower owns target geometry')
    await vm.testControls.show(false)
    assert.equal(old.__nativeGeometryObservers.size, 0)
    await vm.testControls.show(true)
    send(vm)
    assert.ok(old.__nativeGeometryObservers.size > 0)
    await vm.testControls.replace()
    const next = vm.testTarget
    assert.notEqual(next, old)
    assert.equal(old.__nativeGeometryObservers.size, 0, 'changed ref releases old target')
    send(vm, 110)
    assert.ok(next.__nativeGeometryObservers.size > 0)
    const offset = vm.testFollower.offsetContainerRef
    assert.ok(offset.__nativeGeometryObservers.size > 0)
    vm.VLINE.unmount()
    assert.equal(next.__nativeGeometryObservers.size, 0)
    assert.equal(offset.__nativeGeometryObservers.size, 0)
    assert.equal(vm.VLINE.timerWaitMs(), '-1')
  } finally { vm.VLINE.unmount() }
})
