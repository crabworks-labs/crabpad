import test from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'
import { build } from 'esbuild'

const require = createRequire(import.meta.url)
const { NATIVE_VUE, nativeVuePlugin } = require('../../tools/lib/ui-build-plugins.cjs')
const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '..')
let bundled
async function harness(options = {}) {
  bundled ||= build({
    stdin: { resolveDir: uiRoot, contents: `
      import { installPreviewTimers } from './native/components/host-shims.js'
      import { createRenderer, defineComponent, h, nextTick, ref, Transition, TransitionGroup, vShow, withDirectives } from 'vue'
      import { createShell, createTap } from './native/components/ops-core.js'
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
