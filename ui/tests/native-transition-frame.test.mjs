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
const built = await build({
  stdin: { resolveDir: uiRoot, contents: `
    import { h, ref, nextTick, Transition } from 'vue'
    import { mountNative } from './native/components/starter-runtime.js'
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
