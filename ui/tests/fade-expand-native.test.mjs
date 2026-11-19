import test from 'node:test'
import assert from 'node:assert/strict'
import { build } from 'esbuild'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'

const require = createRequire(import.meta.url)
const { NATIVE_VUE, CSSR_NATIVE, nativeVuePlugin, naiveEsmPlugin } = require('../../tools/lib/ui-build-plugins.cjs')
const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '..')
const bundled = await build({
  stdin: { resolveDir: uiRoot, contents: `
    import Fade from 'naive-ui/es/_internal/fade-in-expand-transition/src/FadeInExpandTransition.mjs'
    import { createRenderer, defineComponent, h, nextTick, ref, vShow, withDirectives } from 'vue'
    import { createShell, createTap } from './native/components/ops-core.js'
    import { installPreviewTimers } from './native/components/host-shims.js'
    export const shell = createShell(), timers = installPreviewTimers(shell.onError)
    export const root = shell.makeRoot('body'), tap = createTap(shell), events = []
    export { nextTick }
    const options = globalThis.__fadeOptions || {}
    const Root = defineComponent({ setup() {
      const visible = ref(true), mounted = ref(true), items = ref(options.group ? [1, 2] : [1])
      return () => h('main', [
        h('button', { class: 'fade-toggle', onClick: () => { visible.value = !visible.value } }, 'Toggle'),
        h('button', { class: 'fade-unmount', onClick: () => { mounted.value = false } }, 'Unmount'),
        mounted.value ? h(Fade, { appear: true, width: !!options.width, reverse: !!options.reverse,
          group: !!options.group, onAfterEnter: () => events.push('entered'), onAfterLeave: () => events.push('left'),
        }, { default: () => items.value.map(id => {
          const node = h('div', { key: id, class: 'fade-item', style: { transition: options.transition || '' } }, 'Item ' + id)
          return options.persisted ? withDirectives(node, [[vShow, visible.value]]) : visible.value ? node : null
        }) }) : null,
      ])
    } })
    const app = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps }).createApp(Root)
    app.config.errorHandler = shell.onError
    app.config.warnHandler = shell.onWarn
    app.mount(root)
    export const stop = () => { try { app.unmount() } finally { timers.dispose() } }
  ` },
  bundle: true, write: false, platform: 'neutral', format: 'cjs', target: 'es2020', minify: true,
  conditions: ['require', 'default'], mainFields: ['module', 'main'],
  alias: { vue: NATIVE_VUE, '@css-render/vue3-ssr': CSSR_NATIVE }, nodePaths: [join(uiRoot, 'node_modules')],
  define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
  plugins: [naiveEsmPlugin, nativeVuePlugin], logLevel: 'silent', metafile: true,
})
assert.equal(Object.keys(bundled.metafile.inputs).some(file => /@vue[\\/]runtime-dom/.test(file)), false)

function nodes(root, name) {
  const result = []
  const walk = node => {
    if (String(node.__className || '').split(/\s+/).includes(name)) result.push(node)
    for (const child of node.__children || []) walk(child)
  }
  walk(root)
  return result
}

async function withFade(run, options = {}) {
  let now = 0
  const module = { exports: {} }
  const host = { module, exports: module.exports, __fadeOptions: options, __vlineNowMs: () => now }
  runInNewContext(bundled.outputFiles[0].text, host, { timeout: 10000 })
  const api = module.exports
  const flush = async () => { await api.nextTick(); await api.nextTick() }
  const frame = async (el, width, height) => {
    // Lifecycle-only host feedback; real CSS/GPU timing is a separate gate.
    el.__rect = [0, 0, width, height]
    el.__setLayoutSize([width, height, width, height, 0, 0, width, height])
    el.__setNativeFrame({ transitions: [], animations: [], box: [0, 0, width, height] })
    await flush()
  }
  const click = async name => {
    const matches = nodes(api.root, name)
    assert.equal(matches.length, 1)
    api.tap(matches[0].__id, '{"type":"click","x":12,"y":12}')
    await flush()
  }
  const tick = async () => { now += 16; api.timers.pump(); await flush() }
  try {
    await flush()
    await run({ ...api, flush, frame, click, tick, items: () => nodes(api.root, 'fade-item') })
    await flush()
    assert.equal(api.shell.errs.error, '')
    assert.equal(api.shell.errs.warn, '')
  } finally { api.stop() }
}

for (const [name, options, property, first, last] of [
  ['height', {}, 'maxHeight', '0', '42px'],
  ['width', { width: true }, 'maxWidth', '0', '224px'],
  ['reverse height', { reverse: true }, 'maxHeight', '42px', '0'],
  ['width takes precedence over reverse', { width: true, reverse: true }, 'maxWidth', '0', '224px'],
]) {
  test(`original fade expansion ${name} starts only after two native geometry frames`, async () => {
    await withFade(async ({ items, frame }) => {
      const el = items()[0]
      assert.equal(el.style[property] || '', '', 'no zero dimension guessed before native layout')
      await frame(el, 224, 42)
      assert.equal(el.style[property], first)
      assert.equal(el.style.transition, 'none')
      await frame(el, options.width ? 0 : 224, options.reverse && !options.width ? 42 : 0)
      assert.equal(el.style[property], last)
      assert.equal(el.style.transition, '')
    }, options)
  })
}

test('missing native geometry cannot finish the CSS class phase before expansion has been seeded', async () => {
  await withFade(async ({ items, tick, flush, frame, events }) => {
    const el = items()[0]
    await tick(); await tick()
    el.__setNativeFrame({ transitions: [], animations: [] }); await flush()
    assert.deepEqual(Array.from(events), [], 'CSS to-class alone cannot complete pending native measurement')
    await frame(el, 224, 42)
    await frame(el, 224, 0)
    assert.deepEqual(Array.from(events), [], 'the newly written expansion target has not yet been laid out')
    await frame(el, 224, 42)
    await frame(el, 224, 42)
    assert.deepEqual(Array.from(events), ['entered'])
  })
})

test('an early CSS end cannot finish expansion while the native measurement target is pending', async () => {
  await withFade(async ({ items, tick, frame, shell, events }) => {
    const el = items()[0]
    await tick(); await tick()
    const event = type => shell.transitionEvent(JSON.stringify({
      id: el.__id, type, propertyName: 'opacity', elapsedTime: 0.3,
    }))
    event('transitionrun')
    event('transitionend')
    await tick()
    assert.deepEqual(Array.from(events), [], 'the short opacity channel cannot finish an unseeded size target')
    await frame(el, 224, 42); await frame(el, 224, 0)
    await frame(el, 224, 42); await frame(el, 224, 42)
    assert.deepEqual(Array.from(events), ['entered'])
  })
})

test('a pre-target CSS cancel cannot finish a measured leave before its class target is applied', async () => {
  await withFade(async ({ items, tick, frame, click, shell, events }) => {
    const el = items()[0]
    await tick(); await tick()
    await frame(el, 224, 42); await frame(el, 224, 0)
    await frame(el, 224, 42); await frame(el, 224, 42)
    assert.deepEqual(Array.from(events), ['entered'])
    await click('fade-toggle')
    await frame(el, 224, 42)
    await frame(el, 224, 0)
    assert.equal(el.hasAttribute('__nativeLayoutPending'), false, 'the native leave target has been consumed')
    assert.ok(el.classList.contains('fade-in-height-expand-transition-leave-from'))
    const event = type => shell.transitionEvent(JSON.stringify({ id: el.__id, type, propertyName: 'opacity', elapsedTime: 0 }))
    event('transitionrun')
    event('transitioncancel')
    await tick()
    assert.deepEqual(Array.from(events), ['entered'], 'completion waits for the to-class, not just an empty event set')
    assert.equal(items().includes(el), true, 'leaving owner remains before the second animation frame')
    // This frame writes the class target, while an older cancel task is already
    // in the same timer batch. Completion still waits for the new layout sample.
    event('transitionrun')
    event('transitioncancel')
    await tick()
    assert.deepEqual(Array.from(events), ['entered'], 'a class write is not a consumed native target')
    await frame(el, 224, 0); await frame(el, 224, 0)
    assert.deepEqual(Array.from(events), ['entered', 'left'])
  })
})

test('group expansion measures each owner independently rather than sharing one pending callback', async () => {
  await withFade(async ({ items, frame }) => {
    const [first, second] = items()
    await frame(first, 224, 42)
    await frame(second, 224, 84)
    assert.equal(first.style.maxHeight, '0')
    assert.equal(second.style.maxHeight, '0')
    await frame(first, 224, 0)
    assert.equal(first.style.maxHeight, '42px')
    assert.equal(second.style.maxHeight, '0')
    await frame(second, 224, 0)
    assert.equal(second.style.maxHeight, '84px')
  }, { group: true })
})

test('pending expansion restores the original inline transition when it starts', async () => {
  await withFade(async ({ items, frame }) => {
    const el = items()[0]
    await frame(el, 224, 42)
    await frame(el, 224, 0)
    assert.equal(el.style.transition, 'opacity 1s linear')
  }, { transition: 'opacity 1s linear' })
})

test('cancelled v-show entry cannot leave a stale measurement that expands a hidden node', async () => {
  await withFade(async ({ items, frame, click, flush, shell }) => {
    const el = items()[0]
    await frame(el, 224, 42)
    await click('fade-toggle')
    assert.equal(el.style.maxHeight, '42px', 'leave begins from measured geometry, not the cancelled enter target')
    await frame(el, 224, 42)
    assert.equal(el.style.maxHeight, '0', 'old enter must not expand the leaving node')
    await click('fade-unmount')
    assert.equal(el.__nativeFrames.size, 0)
    shell.take()
    await frame(el, 224, 42); await flush()
    assert.equal(shell.take(), '', 'unmounted owner never receives a late expansion')
  }, { persisted: true })
})

test('unmount before measurement releases native observers and restores temporary inline styles', async () => {
  await withFade(async ({ items, frame, click, shell }) => {
    const el = items()[0]
    await frame(el, 224, 42)
    assert.equal(el.style.transition, 'none')
    await click('fade-unmount')
    assert.equal(el.__nativeFrames.size, 0)
    assert.equal(el.hasAttribute('__nativeFrameObserver'), false)
    assert.equal(el.style.transition, 'opacity 1s linear')
    assert.equal(el.style.maxHeight || '', '')
    shell.take()
    await frame(el, 224, 0)
    assert.equal(shell.take(), '')
  }, { transition: 'opacity 1s linear' })
})
