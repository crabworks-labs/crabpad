import { test, describe } from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'
import { createShell } from '../../vue-native/runtime/ops-core.js'

const requireUi = createRequire(new URL('../../../../ui/package.json', import.meta.url))
const { build } = requireUi('esbuild')

await describe("Fade and expand", async () => {
  const require = createRequire(import.meta.url)
  const { NATIVE_VUE, CSSR_NATIVE, nativeVuePlugin, naiveEsmPlugin } = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const bundled = await build({
    stdin: { resolveDir: uiRoot, contents: `
    import Fade from 'naive-ui/es/_internal/fade-in-expand-transition/src/FadeInExpandTransition.mjs'
    import { createRenderer, defineComponent, h, nextTick, ref, vShow, withDirectives } from 'vue'
    import { createShell, createTap } from '../packages/crabpad-sdk/vue-native/runtime/ops-core.js'
    import { installPreviewTimers } from '../packages/crabpad-sdk/vue-native/runtime/host-shims.js'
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
})

await describe("CSS animations", () => {
  function fixture() {
    const shell = createShell(), root = shell.makeRoot('ROOT')
    const child = shell.nodeOps.createElement('div')
    shell.nodeOps.insert(child, root, null)
    return { shell, root, child }
  }
  function deliver(shell, child, type = 'animationend', extra = {}) {
    assert.equal(typeof shell.animationEvent, 'function', 'native shell must receive CSS animation events')
    shell.animationEvent(JSON.stringify({ id: child.__id, type, animationName: 'spin', elapsedTime: 0.1, ...extra }))
  }

  test('animation events bubble with their name and elapsed time but cannot be cancelled', () => {
    const { shell, root, child } = fixture(), seen = []
    root.addEventListener('animationend', () => seen.push('capture'), true)
    shell.patchProp(child, 'onAnimationend', null, e => {
      seen.push('target')
      assert.equal(e.target, child); assert.equal(e.currentTarget, child)
      assert.equal(e.animationName, 'spin'); assert.equal(e.elapsedTime, 0.1)
      assert.equal(e.pseudoElement, ''); assert.equal(e.bubbles, true)
      assert.equal(e.cancelable, false)
      e.preventDefault(); assert.equal(e.defaultPrevented, false)
    })
    root.addEventListener('animationend', () => seen.push('bubble'))
    deliver(shell, child)
    assert.deepEqual(seen, ['capture', 'target', 'bubble'])
  })

  test('animation lifecycle names share once, stop and error handling', () => {
    const { shell, root, child } = fixture(), seen = []
    for (const type of ['animationstart', 'animationiteration', 'animationend', 'animationcancel']) {
      child.addEventListener(type, e => { seen.push(type); e.stopPropagation() }, { once: true })
      root.addEventListener(type, () => seen.push('bubble-' + type))
      deliver(shell, child, type)
      deliver(shell, child, type)
    }
    assert.deepEqual(seen, ['animationstart', 'bubble-animationstart', 'animationiteration', 'bubble-animationiteration',
      'animationend', 'bubble-animationend', 'animationcancel', 'bubble-animationcancel'])
    child.addEventListener('animationend', () => { throw Error('animation callback fixture') })
    child.addEventListener('animationend', () => seen.push('survived'))
    deliver(shell, child)
    assert.ok(seen.includes('survived'))
    assert.match(shell.errs.error, /animation callback fixture/)
  })

  test('detached targets and malformed animation payloads cannot trigger unrelated events', () => {
    const { shell, child } = fixture()
    let calls = 0
    child.addEventListener('animationend', () => calls++)
    for (const extra of [{ id: 0 }, { id: 1.1 }, { type: 'click' }, { animationName: '' },
      { animationName: 'a b' }, { elapsedTime: -1 }, { elapsedTime: null }]) {
      assert.throws(() => deliver(shell, child, 'animationend', extra), /animation|payload/i)
      assert.equal(calls, 0)
    }
    shell.nodeOps.remove(child)
    deliver(shell, child)
    assert.equal(calls, 0)
  })

  test('bounded CSS identifiers and long cumulative animation time are preserved by the event channel', () => {
    const { shell, child } = fixture()
    const seen = []
    child.addEventListener('animationiteration', event => seen.push([event.animationName, event.elapsedTime]))
    deliver(shell, child, 'animationiteration', { animationName: '_Pulse', elapsedTime: 86401 })
    deliver(shell, child, 'animationiteration', { animationName: '-Pulse', elapsedTime: 86400 * 1000000 })
    assert.deepEqual(seen, [['_Pulse', 86401], ['-Pulse', 86400 * 1000000]])
    assert.throws(() => deliver(shell, child, 'animationend', { elapsedTime: 86400 * 1000000 + 1 }), /animation|payload/i)
  })
})

await describe("CSS transitions", () => {
  function fixture() {
    const shell = createShell(), root = shell.makeRoot('ROOT')
    const child = shell.nodeOps.createElement('div')
    shell.nodeOps.insert(child, root, null)
    return { shell, root, child }
  }
  function deliver(shell, child, type = 'transitionend', extra = {}) {
    assert.equal(typeof shell.transitionEvent, 'function', 'native shell must receive CSS transition events')
    shell.transitionEvent(JSON.stringify({ id: child.__id, type, propertyName: 'opacity', elapsedTime: 0.1, ...extra }))
  }

  test('transition events bubble with their property and elapsed time but cannot be cancelled', () => {
    const { shell, root, child } = fixture(), seen = []
    root.addEventListener('transitionend', () => seen.push('capture'), true)
    shell.patchProp(child, 'onTransitionend', null, e => {
      seen.push('target')
      assert.equal(e.target, child); assert.equal(e.currentTarget, child)
      assert.equal(e.propertyName, 'opacity'); assert.equal(e.elapsedTime, 0.1)
      assert.equal(e.pseudoElement, ''); assert.equal(e.bubbles, true)
      assert.equal(e.cancelable, false)
      e.preventDefault(); assert.equal(e.defaultPrevented, false)
    })
    root.addEventListener('transitionend', () => seen.push('bubble'))
    deliver(shell, child)
    assert.deepEqual(seen, ['capture', 'target', 'bubble'])
  })

  test('all transition lifecycle names share once, stop and error handling', () => {
    const { shell, root, child } = fixture(), seen = []
    for (const type of ['transitionrun', 'transitionstart', 'transitionend', 'transitioncancel']) {
      child.addEventListener(type, e => { seen.push(type); e.stopPropagation() }, { once: true })
      root.addEventListener(type, () => seen.push('bubble-' + type))
      deliver(shell, child, type)
      deliver(shell, child, type)
    }
    assert.deepEqual(seen, ['transitionrun', 'bubble-transitionrun', 'transitionstart', 'bubble-transitionstart',
      'transitionend', 'bubble-transitionend', 'transitioncancel', 'bubble-transitioncancel'])
    child.addEventListener('transitionend', () => { throw Error('transition callback fixture') })
    child.addEventListener('transitionend', () => seen.push('survived'))
    deliver(shell, child)
    assert.ok(seen.includes('survived'))
    assert.match(shell.errs.error, /transition callback fixture/)
  })

  test('detached targets and malformed transition payloads cannot trigger unrelated events', () => {
    const { shell, child } = fixture()
    let calls = 0
    child.addEventListener('transitionend', () => calls++)
    for (const extra of [{ id: 0 }, { id: 1.1 }, { type: 'click' }, { propertyName: '' },
      { elapsedTime: -1 }, { elapsedTime: null }]) {
      assert.throws(() => deliver(shell, child, 'transitionend', extra), /transition|payload/i)
      assert.equal(calls, 0)
    }
    shell.nodeOps.remove(child)
    deliver(shell, child)
    assert.equal(calls, 0)
  })
})

await describe("Frame scheduling", async () => {
  const require = createRequire(import.meta.url)
  const { NATIVE_VUE, nativeVuePlugin } = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const built = await build({
    stdin: { resolveDir: uiRoot, contents: `
    import { h, ref, nextTick, Transition } from 'vue'
    import { mountNative } from '../packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
    const shown = ref(true), events = [], element = ref()
    mountNative({ setup() { return () => h(Transition, { appear: true,
      onAfterEnter: () => events.push('enter'), onAfterLeave: () => events.push('leave'),
    }, { default: () => shown.value ? h('div', { ref: element }, 'Content') : null }) } })
    globalThis.fixture = { shown, events, element, nextTick }
  ` },
    bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020',
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
    alias: { vue: NATIVE_VUE }, nodePaths: [join(uiRoot, 'node_modules')], plugins: [nativeVuePlugin], logLevel: 'silent',
  })

  async function fixture() {
    let now = 0
    const host = { __vlineNowMs: () => now }
    runInNewContext(built.outputFiles[0].text, host, { timeout: 10000 })
    host.VLINE.mount('', '{}')
    const flush = async () => { await host.fixture.nextTick(); await host.fixture.nextTick() }
    await flush()
    const el = host.fixture.element.value
    const at = async value => { now = value; host.VLINE.pumpTimers(); await flush() }
    const frame = async (transitions = [], animations = []) => {
      host.VLINE.setRects(JSON.stringify({ w: 200, h: 100,
        rects: { [el.__id]: [0, 0, 100, 30] },
        frames: { [el.__id]: { transitions, animations, box: [0, 0, 100, 30], transform: [1, 0, 0, 1, 0, 0] } },
      }))
      await flush()
    }
    return { host, el, at, frame, flush }
  }

  test('native phase ownership remains observable until a real frame finishes or cancels it', async () => {
    const { host, el, at, frame } = await fixture()
    try {
      assert.equal(el.getAttribute('__nativeTransitionPhase'), 'appear')
      await at(16); await at(32)
      assert.equal(el.getAttribute('__nativeTransitionPhase'), 'appear', 'a timer alone cannot release the owner')
      await frame()
      assert.equal(el.hasAttribute('__nativeTransitionPhase'), false)
      host.fixture.shown.value = false
      await host.fixture.nextTick()
      assert.equal(el.getAttribute('__nativeTransitionPhase'), 'leave')
      host.VLINE.unmount()
      assert.equal(el.hasAttribute('__nativeTransitionPhase'), false, 'unmount cancels phase ownership')
    } finally { host.VLINE.unmount() }
  })

  test('a native frame with no CSS motion finishes a default Transition without a watchdog', async () => {
    const { host, el, at, frame, flush } = await fixture()
    try {
      await frame()
      await at(16); await at(32)
      assert.deepEqual(Array.from(host.fixture.events), [], 'the to-phase still needs a native frame acknowledgement')
      await frame()
      assert.deepEqual(Array.from(host.fixture.events), ['enter'])
      assert.equal(el.classList.contains('v-enter-to'), false)
      assert.equal(host.VLINE.timerWaitMs(), '-1')
      host.fixture.shown.value = false
      await flush()
      await at(48); await at(64); await frame()
      assert.deepEqual(Array.from(host.fixture.events), ['enter', 'leave'])
      assert.equal(el.__parent, null, 'completed leave detaches the real host node')
      assert.equal(host.VLINE.timerWaitMs(), '-1')
    } finally { host.VLINE.unmount() }
  })

  test('old CSS end on the first rAF cannot finish a new to-target without layout acknowledgement', async () => {
    const { host, el, at, frame } = await fixture()
    try {
      await frame()
      await at(16); await at(32); await frame()
      assert.deepEqual(Array.from(host.fixture.events), ['enter'])
      host.fixture.shown.value = false
      await host.fixture.nextTick()
      const event = type => host.VLINE.transitionEvent(JSON.stringify({ id: el.__id, type,
        propertyName: 'opacity', elapsedTime: 0.03 }))
      await at(48)
      event('transitionrun'); event('transitioncancel')
      await at(64)
      assert.deepEqual(Array.from(host.fixture.events), ['enter'], 'the to-class must reach a real frame before an older cancel may complete')
      assert.equal(el.getAttribute('__nativeTransitionPhase'), 'leave')
      await frame([{ name: 'opacity', remainingMs: 100 }])
      assert.deepEqual(Array.from(host.fixture.events), ['enter'])
      await frame()
      assert.deepEqual(Array.from(host.fixture.events), ['enter', 'leave'])
    } finally { host.VLINE.unmount() }
  })

  test('short CSS end cannot override an authoritative frame with longer native motion', async () => {
    const { host, el, at, frame } = await fixture()
    try {
      await frame()
      await at(16); await at(32)
      await frame([{ name: 'max-height', remainingMs: 180 }, { name: 'opacity', remainingMs: 20 }])
      for (const type of ['transitionrun', 'transitionend']) host.VLINE.transitionEvent(JSON.stringify({
        id: el.__id, type, propertyName: 'opacity', elapsedTime: 0.03,
      }))
      await at(33)
      assert.deepEqual(Array.from(host.fixture.events), [], 'an empty event set is not an empty native timeline')
      assert.equal(el.getAttribute('__nativeTransitionPhase'), 'appear')
      await frame([{ name: 'max-height', remainingMs: 179 }])
      assert.deepEqual(Array.from(host.fixture.events), [])
      await frame()
      assert.deepEqual(Array.from(host.fixture.events), ['enter'])
      assert.equal(host.VLINE.timerWaitMs(), '-1')
    } finally { host.VLINE.unmount() }
  })

  test('native motion metadata controls remaining completion time without parsing author CSS in JavaScript', async () => {
    const { host, at, frame } = await fixture()
    try {
      await frame()
      await at(16); await at(32)
      await frame([{ name: 'opacity', remainingMs: 120 }, { name: 'transform', remainingMs: 400 }])
      await at(152)
      await frame([{ name: 'transform', remainingMs: 280 }])
      assert.deepEqual(Array.from(host.fixture.events), [], 'a short property cannot finish the long property')
      await at(431)
      assert.deepEqual(Array.from(host.fixture.events), [])
      await at(432)
      assert.deepEqual(Array.from(host.fixture.events), [], 'time alone cannot override a later native pause')
      await frame()
      assert.deepEqual(Array.from(host.fixture.events), ['enter'])
      assert.equal(host.VLINE.timerWaitMs(), '-1')
    } finally { host.VLINE.unmount() }
  })

  test('paused or indefinite CSS motion owns completion until a later native frame releases it', async () => {
    const { host, at, frame } = await fixture()
    try {
      await frame()
      await at(16); await at(32)
      await frame([], [{ name: 'pulse', remainingMs: null }])
      await at(100_000)
      assert.deepEqual(Array.from(host.fixture.events), [])
      assert.equal(host.VLINE.timerWaitMs(), '-1', 'waiting for motion cannot install permanent polling')
      await frame()
      assert.deepEqual(Array.from(host.fixture.events), ['enter'])
    } finally { host.VLINE.unmount() }
  })
})

await describe("Vue transition lifecycle", async () => {
  const require = createRequire(import.meta.url)
  const { NATIVE_VUE, nativeVuePlugin } = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  let bundled
  async function harness(options = {}) {
    bundled ||= build({
      stdin: { resolveDir: uiRoot, contents: `
      import { installPreviewTimers } from '../packages/crabpad-sdk/vue-native/runtime/host-shims.js'
      import { createRenderer, defineComponent, h, nextTick, ref, Transition, TransitionGroup, vShow, withDirectives } from 'vue'
      import { createShell, createTap } from '../packages/crabpad-sdk/vue-native/runtime/ops-core.js'
      const shell = createShell()
      const timers = installPreviewTimers(shell.onError)
      const events = []
      const options = globalThis.__options
      let done
      const group = ref(['a', 'b'])
      const shown = ref(true)
      const label = ref('Content')
      const record = name => () => events.push(name)
      const enter = options.holdEnter ? (el, complete) => { events.push('enter'); done = complete }
        : record('enter')
      const leave = options.hold ? (el, complete) => { events.push('leave'); done = complete }
        : record('leave')
      const App = defineComponent({ setup() {
        return () => h('main', [
          h('button', { class: 'toggle', onClick: () => { shown.value = !shown.value } }, 'Toggle'),
          h('button', { class: 'finish', onClick: () => { if (done) done() } }, 'Finish'),
          h(Transition, {
            name: 'fade', css: options.css !== false,
            duration: options.eventsOnly ? undefined : options.duration ?? 30,
            type: options.type, appear: options.appear !== false,
            onBeforeEnter: record('before-enter'), onEnter: enter,
            onAfterEnter: record('after-enter'), onEnterCancelled: record('enter-cancelled'),
            onBeforeLeave: record('before-leave'), onLeave: leave,
            onAfterLeave: record('after-leave'), onLeaveCancelled: record('leave-cancelled'),
            ...(options.appearHooks ? {
              onBeforeAppear: record('before-appear'), onAppear: record('appear'),
              onAfterAppear: record('after-appear'), onAppearCancelled: record('appear-cancelled'),
            } : {}),
            ...(options.customClasses ? {
              enterFromClass: 'custom-from extra-from', enterActiveClass: 'custom-active', enterToClass: 'custom-to',
            } : {}),
          }, { default: () => options.show
            ? withDirectives(h('p', { class: 'content ' + label.value, key: 'same',
                style: { color: label.value === 'Content' ? '#111111' : '#222222' } }, [h('i', { class: 'nested' }, label.value)]), [[vShow, shown.value]])
            : shown.value ? h('p', { class: 'content ' + label.value, key: 'same' }, [h('i', { class: 'nested' }, label.value)]) : null }),
          h(TransitionGroup, { name: 'list', duration: 30, tag: 'section' },
            { default: () => group.value.map(key => h('span', { class: 'group-' + key, key,
              style: options.groupTransform ? { transform: options.groupTransform } : undefined }, key.toUpperCase())) }),
        ])
      } })
      const app = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps }).createApp(App)
      app.config.errorHandler = shell.onError
      app.config.warnHandler = shell.onWarn
      const root = shell.makeRoot('body')
      app.mount(root)
      export { shell, root, events, nextTick, group, shown, label, timers }
      export const tap = createTap(shell)
      export const stop = () => { try { app.unmount() } finally { timers.dispose() } }
    ` },
      absWorkingDir: join(uiRoot, '..'), bundle: true, write: false, format: 'cjs', platform: 'neutral',
      conditions: ['require', 'default'], mainFields: ['module', 'main'],
      define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
      alias: { vue: NATIVE_VUE }, nodePaths: [join(uiRoot, 'node_modules')],
      plugins: [nativeVuePlugin], target: 'es2020', minify: true, logLevel: 'silent',
    })
    let now = 0
    const module = { exports: {} }
    runInNewContext((await bundled).outputFiles[0].text, {
      module, exports: module.exports, __options: options, __vlineNowMs: () => now,
    })
    const api = module.exports
    const find = (name, node = api.root) => {
      if (String(node.__className || '').split(/\s+/).includes(name)) return node
      for (const child of node.__children || []) { const found = find(name, child); if (found) return found }
      return null
    }
    const settle = async () => {
      await api.nextTick()
      await api.nextTick()
      assert.equal(api.shell.errs.error, '')
      assert.equal(api.shell.errs.warn, '')
    }
    const at = async value => {
      assert.ok(value >= now, 'test clock must be monotonic')
      now = value
      api.timers.pump()
      await settle()
    }
    const click = async name => {
      const el = find(name)
      assert.ok(el, `missing click target: ${name}`)
      assert.ok(api.tap(el.__id, '{"type":"click"}') > 0)
      await settle()
    }
    const end = async (name, type = 'transitionend', propertyName = 'opacity') => {
      const el = find(name)
      assert.ok(el, `missing event target: ${name}`)
      if (type.startsWith('animation')) api.shell.animationEvent(JSON.stringify({ id: el.__id, type, animationName: 'fade', elapsedTime: 0.03 }))
      else api.shell.transitionEvent(JSON.stringify({ id: el.__id, type, propertyName, elapsedTime: 0.03 }))
      await settle()
    }
    const frame = async (name, transitions = [], animations = []) => {
      const el = find(name)
      assert.ok(el, `missing frame target: ${name}`)
      el.__setNativeFrame({ box: [0, 0, 100, 30], transform: [1, 0, 0, 1, 0, 0], transitions, animations })
      await settle()
    }
    await settle()
    return { ...api, find, settle, at, click, end, frame }
  }

  const classesOf = el => String(el?.__className || '').split(/\s+/).filter(Boolean)
  const phaseClasses = (api, name = 'content', prefix = 'fade-') => classesOf(api.find(name)).filter(c => c.startsWith(prefix))
  const nodeId = el => el?.__id ?? null

  test('css transition toggles enter classes and completes via the explicit duration', async () => {
    const api = await harness()
    try {
      assert.deepEqual(Array.from(api.events), ['before-enter', 'enter'])
      assert.deepEqual(phaseClasses(api), ['fade-enter-from', 'fade-enter-active'])
      await api.at(16)
      await api.at(32)
      assert.deepEqual(phaseClasses(api), ['fade-enter-active', 'fade-enter-to'])
      await api.end('content')
      assert.equal(api.events.includes('after-enter'), false, 'explicit duration does not end at an early CSS event')
      await api.at(61)
      assert.equal(api.events.includes('after-enter'), false)
      await api.at(62)
      assert.deepEqual(Array.from(api.events), ['before-enter', 'enter', 'after-enter'])
      assert.deepEqual(phaseClasses(api), [])
      for (const name of ['name', 'duration', 'css', 'appear']) assert.equal(api.find('content').getAttribute(name), null, name)
      await api.click('toggle')
      assert.deepEqual(Array.from(api.events).slice(-2), ['before-leave', 'leave'])
      await api.at(64)
      await api.at(80)
      await api.at(110)
      assert.equal(nodeId(api.find('content')), null, 'finished leave must detach its element')
      assert.equal(api.events.at(-1), 'after-leave')
      assert.ok(api.find('group-a') && api.find('group-b'))
      assert.equal(api.timers.waitMs(), -1, 'completion must release every timer')
    } finally { api.stop() }
  })

  test('native leave completion follows the explicit callback and runs exactly once', async () => {
    const api = await harness({ hold: true })
    try {
      await api.at(16); await api.at(32); await api.at(62)
      await api.click('toggle')
      assert.ok(api.find('content'), 'two-argument leave owns completion')
      await api.at(64); await api.at(80); await api.at(500)
      assert.ok(api.find('content'), 'CSS timing must not finish a manual leave')
      assert.equal(api.events.includes('after-leave'), false)
      await api.click('finish')
      assert.equal(nodeId(api.find('content')), null, 'manual completion must reach BaseTransition')
      await api.click('finish')
      assert.equal(api.events.filter(event => event === 'leave').length, 1)
      assert.equal(api.events.filter(event => event === 'after-leave').length, 1)
      assert.equal(api.timers.waitMs(), -1)
    } finally { api.stop() }
  })

  test('native keyed re-entry finishes the old leave without letting a stale callback remove the new node', async () => {
    const api = await harness({ hold: true })
    try {
      await api.at(16); await api.at(32); await api.at(62)
      const before = nodeId(api.find('content'))
      await api.click('toggle')
      await api.click('toggle')
      const replacement = nodeId(api.find('content'))
      assert.ok(replacement)
      assert.notEqual(replacement, before)
      assert.equal(api.events.filter(event => event === 'leave-cancelled').length, 0)
      await api.click('finish')
      assert.equal(nodeId(api.find('content')), replacement, 'stale completion must not remove the replacement')
      assert.equal(api.events.filter(event => event === 'after-leave').length, 1)
      await api.at(64); await api.at(80); await api.at(110)
      assert.deepEqual(phaseClasses(api), [], 'cancelled work cannot reinstall old classes')
    } finally { api.stop() }
  })

  test('transition group runs enter for additions and keeps leavers until their classes finish', async () => {
    const api = await harness()
    try {
      await api.at(16); await api.at(32); await api.at(62)
      assert.equal(nodeId(api.find('group-c')), null)
      api.group.value = ['a', 'b', 'c']
      await api.settle()
      const added = api.find('group-c')
      assert.ok(added)
      assert.ok(classesOf(added).includes('list-enter-active'))
      await api.at(64); await api.at(80); await api.at(110)
      api.group.value = ['a', 'b']
      await api.settle()
      const leaver = api.find('group-c')
      assert.ok(leaver, 'leave must retain the actual keyed node')
      assert.ok(classesOf(leaver).includes('list-leave-active'))
      await api.at(112); await api.at(128); await api.at(158)
      assert.equal(nodeId(api.find('group-c')), null)
    } finally { api.stop() }
  })

  test('native-frame transition waits for all own properties and ignores bubbled child events', async () => {
    const api = await harness({ eventsOnly: true })
    try {
      await api.at(16); await api.at(32)
      await api.frame('content', [{ name: 'opacity', remainingMs: 30 }, { name: 'transform', remainingMs: 60 }])
      await api.end('content', 'transitionrun', 'opacity')
      await api.end('content', 'transitionrun', 'transform')
      await api.end('nested')
      await api.frame('nested')
      await api.at(32)
      assert.equal(api.events.includes('after-enter'), false, 'a descendant cannot complete its ancestor')
      await api.end('content', 'transitionend', 'opacity')
      await api.frame('content', [{ name: 'transform', remainingMs: 30 }])
      await api.at(32)
      assert.equal(api.events.includes('after-enter'), false, 'the longer property still owns completion')
      await api.end('content', 'transitionend', 'transform')
      await api.at(32)
      assert.equal(api.events.includes('after-enter'), false, 'event exhaustion cannot replace the final native frame')
      await api.frame('content')
      assert.equal(api.events.filter(event => event === 'after-enter').length, 1)
      assert.deepEqual(phaseClasses(api), [])
      assert.equal(api.timers.waitMs(), -1)
    } finally { api.stop() }
  })

  test('css false delegates synchronous and manual hooks without classes or frame timers', async () => {
    const api = await harness({ css: false, hold: true })
    try {
      assert.deepEqual(Array.from(api.events), ['before-enter', 'enter', 'after-enter'])
      assert.deepEqual(phaseClasses(api), [])
      assert.equal(api.timers.waitMs(), -1)
      await api.click('toggle')
      assert.ok(api.find('content'))
      assert.deepEqual(phaseClasses(api), [])
      assert.equal(api.timers.waitMs(), -1)
      await api.click('finish')
      assert.equal(nodeId(api.find('content')), null)
      assert.equal(api.events.filter(event => event === 'after-leave').length, 1)
    } finally { api.stop() }
  })

  test('appear hooks and custom class tokens stay distinct from subsequent enters', async () => {
    const api = await harness({ appearHooks: true, customClasses: true })
    try {
      assert.deepEqual(Array.from(api.events), ['before-appear', 'appear'])
      assert.ok(classesOf(api.find('content')).includes('extra-from'))
      await api.at(16); await api.at(32); await api.at(62)
      assert.equal(api.events.at(-1), 'after-appear')
      assert.equal(classesOf(api.find('content')).includes('custom-active'), false)
      await api.click('toggle')
      await api.at(64); await api.at(80); await api.at(110)
      await api.click('toggle')
      assert.deepEqual(Array.from(api.events).slice(-2), ['before-enter', 'enter'])
      assert.ok(classesOf(api.find('content')).includes('custom-from'))
    } finally { api.stop() }
  })

  test('v-show holds display during leave and cancels without removing the reused element', async () => {
    const api = await harness({ show: true })
    try {
      await api.at(16); await api.at(32); await api.at(62)
      const id = nodeId(api.find('content'))
      await api.click('toggle')
      assert.notEqual(api.find('content').style.display, 'none', 'hide waits for the leave callback')
      await api.at(64); await api.at(80)
      await api.click('toggle')
      assert.equal(nodeId(api.find('content')), id)
      assert.equal(api.events.filter(event => event === 'leave-cancelled').length, 1)
      await api.at(96); await api.at(112); await api.at(142)
      assert.notEqual(api.find('content').style.display, 'none', 'cancelled leave cannot hide a later enter')
      assert.deepEqual(phaseClasses(api), [])
      await api.click('toggle')
      await api.at(144); await api.at(160); await api.at(190)
      assert.equal(api.find('content').style.display, 'none')
      assert.equal(nodeId(api.find('content')), id, 'v-show retains its DOM identity after hiding')
    } finally { api.stop() }
  })

  test('v-show hidden display survives an unrelated author style patch', async () => {
    const api = await harness({ show: true })
    try {
      await api.at(16); await api.at(32); await api.at(62)
      await api.click('toggle')
      await api.at(64); await api.at(80); await api.at(110)
      assert.equal(api.find('content').style.display, 'none')
      api.label.value = 'Updated'
      await api.settle()
      assert.equal(api.find('content').style.color, '#222222')
      assert.equal(api.find('content').style.display, 'none', 'patching color cannot reveal a v-show-hidden element')
    } finally { api.stop() }
  })


  test('patching author classes cannot erase active Transition classes', async () => {
    const api = await harness()
    try {
      api.label.value = 'Updated'
      await api.settle()
      assert.ok(classesOf(api.find('content')).includes('Updated'))
      assert.deepEqual(phaseClasses(api), ['fade-enter-from', 'fade-enter-active'])
      await api.at(16); await api.at(32); await api.at(62)
      assert.ok(classesOf(api.find('content')).includes('Updated'))
      assert.deepEqual(phaseClasses(api), [])
    } finally { api.stop() }
  })

  test('unmount cancels pending class phases and late manual callbacks', async () => {
    const api = await harness({ holdEnter: true })
    const el = api.find('content')
    api.stop()
    assert.equal(api.timers.stats().pending, 0)
    assert.deepEqual(classesOf(el).filter(c => c.startsWith('fade-')), [])
    await api.at(10_000)
    assert.equal(api.events.includes('after-enter'), false)
  })

  test('group FLIP waits for actual frame geometry rather than a timer guessing when layout finishes', async () => {
    const api = await harness()
    try {
      const a = api.find('group-a')
      const b = api.find('group-b')
      a.__nativeFrame = { box: [0, 0, 40, 20], transform: [1, 0, 0, 1, 0, 0] }
      b.__nativeFrame = { box: [0, 24, 40, 20], transform: [1, 0, 0, 1, 0, 0] }
      api.group.value = ['b', 'a']
      await api.settle()
      await api.at(1_000)
      assert.equal(a.style.transform, '', 'elapsed time is not evidence of new geometry')
      a.__setNativeFrame({ box: [0, 24, 40, 20], transform: [1, 0, 0, 1, 0, 0], transitions: [], animations: [] })
      assert.match(a.style.transform, /-24px/, 'the native frame starts the inversion synchronously')
      await api.at(1_008)
      assert.equal(a.style.transform, '', 'the next frame plays back to the target')
    } finally { api.stop() }
  })

  test('group FLIP maps a scaled ancestor delta back to local CSS coordinates', async () => {
    const api = await harness()
    try {
      const a = api.find('group-a')
      const b = api.find('group-b')
      for (const [el, y] of [[a, 0], [b, 24]]) {
        el.__rect = [0, y * 2, 80, 40]
        el.__nativeFrame = { box: [0, y, 40, 20], transform: [2, 0, 0, 2, 0, 0] }
      }
      api.group.value = ['b', 'a']
      await api.settle()
      a.__setNativeFrame({ box: [0, 24, 40, 20], transform: [2, 0, 0, 2, 0, 0],
        transitions: [], animations: [] })
      assert.match(a.style.transform, /-24px/, 'physical/world displacement must not be applied twice')
    } finally { api.stop() }
  })


  test('transition group applies and plays the inverted transform from layout rects', async () => {
    const api = await harness({ groupTransform: 'rotate(10deg)' })
    try {
      await api.at(16); await api.at(32); await api.at(62)
      const a = api.find('group-a')
      const b = api.find('group-b')
      a.__rect = [0, 0, 40, 20]
      b.__rect = [0, 24, 40, 20]
      a.__nativeFrame = { box: [0, 0, 40, 20], transform: [1, 0, 0, 1, 0, 0] }
      b.__nativeFrame = { box: [0, 24, 40, 20], transform: [1, 0, 0, 1, 0, 0] }
      api.group.value = ['b', 'a']
      await api.settle()
      a.__rect = [0, 24, 40, 20]
      b.__rect = [0, 0, 40, 20]
      a.__setNativeFrame({ box: [0, 24, 40, 20], transform: [1, 0, 0, 1, 0, 0],
        transitions: [], animations: [] })
      b.__setNativeFrame({ box: [0, 0, 40, 20], transform: [1, 0, 0, 1, 0, 0],
        transitions: [], animations: [] })
      assert.ok(classesOf(a).includes('list-move'))
      assert.match(a.style.transform, /translate\(0px,\s*-24px\)/)
      assert.match(a.style.transform, /rotate\(10deg\)/, 'FLIP cannot replace the author transform')
      await api.at(64)
      assert.equal(a.style.transform, 'rotate(10deg)', 'play must restore the target transform before completion')
      assert.ok(classesOf(a).includes('list-move'), 'move class stays while the transform is animating')
      await api.end('group-a', 'transitionend', 'opacity')
      assert.ok(classesOf(a).includes('list-move'), 'unrelated end events cannot finish FLIP')
      await api.end('group-a', 'transitionend', 'transform')
      assert.equal(classesOf(a).includes('list-move'), false)
      assert.equal(a.style.transform, 'rotate(10deg)')
    } finally { api.stop() }
  })
})
