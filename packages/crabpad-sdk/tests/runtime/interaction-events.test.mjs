import { test, describe } from 'node:test'
import assert from 'node:assert/strict'
import { createShell, createTap } from '../../vue-native/runtime/ops-core.js'
import { dispatchDomEvent } from '../../vue-native/runtime/renderer-ops.js'
import { runInNewContext } from 'node:vm'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'
import { createRequire } from 'node:module'

const requireUi = createRequire(new URL('../../../../ui/package.json', import.meta.url))
const { build } = requireUi('esbuild')
const { createRenderer, h, nextTick, ref, isProxy } = requireUi('@vue/runtime-core')

await describe("Native events", async () => {
  function fixture() {
    const shell = createShell()
    const root = shell.makeRoot('ROOT')
    const panel = shell.nodeOps.createElement('section')
    const child = shell.nodeOps.createElement('button')
    shell.nodeOps.insert(panel, root)
    shell.nodeOps.insert(child, panel)
    shell.take()
    return { shell, root, panel, child }
  }

  test('native events traverse capture, target and bubble with one stable target', () => {
    const { shell, root, panel, child } = fixture()
    const calls = []
    const record = name => function (event) {
      assert.equal(event.target, child)
      assert.equal(event.currentTarget, this)
      assert.deepEqual(event.composedPath(), [child, panel, root])
      calls.push([name, event.eventPhase])
    }
    root.addEventListener('click', record('root capture'), true)
    panel.addEventListener('click', record('panel capture'), { capture: true })
    child.addEventListener('click', record('target capture'), true)
    shell.patchProp(child, 'onClick', null, record('target bubble'))
    panel.addEventListener('click', record('panel bubble'))
    root.addEventListener('click', record('root bubble'))
    const event = { type: 'click', bubbles: true, cancelable: true }
    assert.equal(dispatchDomEvent(child, event, shell.HANDLERS), 6)
    assert.deepEqual(calls, [['root capture', 1], ['panel capture', 1], ['target capture', 2], ['target bubble', 2], ['panel bubble', 3], ['root bubble', 3]])
    assert.equal(event.target, child)
    assert.equal(event.currentTarget, null)
    assert.equal(event.eventPhase, 0)
  })

  test('a non-bubbling event still captures but does not bubble to ancestors', () => {
    const { root, panel, child } = fixture()
    const calls = []
    root.addEventListener('focus', () => calls.push('capture'), true)
    panel.addEventListener('focus', () => calls.push('parent'))
    child.addEventListener('focus', () => calls.push('target'))
    child.dispatchEvent({ type: 'focus', bubbles: false })
    assert.deepEqual(calls, ['capture', 'target'])
  })

  test('stopPropagation keeps same-target listeners but stops the next ancestor', () => {
    const { shell, panel, child } = fixture()
    const calls = []
    child.addEventListener('click', event => { calls.push('first'); event.stopPropagation() })
    shell.patchProp(child, 'onClick', null, () => calls.push('second'))
    panel.addEventListener('click', () => calls.push('parent'))
    child.dispatchEvent({ type: 'click', bubbles: true })
    assert.deepEqual(calls, ['first', 'second'])
  })

  test('stopImmediatePropagation suppresses later callbacks even if the stopping callback throws', () => {
    const { shell, panel, child } = fixture()
    const calls = []
    shell.patchProp(child, 'onClick', null, [
      event => { calls.push('first'); event.stopImmediatePropagation(); throw Error('handler failed') },
      () => calls.push('array tail'),
    ])
    child.addEventListener('click', () => calls.push('later listener'))
    panel.addEventListener('click', () => calls.push('parent'))
    const event = { type: 'click', bubbles: true }
    child.dispatchEvent(event)
    assert.deepEqual(calls, ['first'])
    assert.match(event.__vlineErrors[0], /handler failed/)
  })

  test('capture registration is part of listener identity and removal', () => {
    const { child } = fixture()
    const phases = []
    const callback = event => phases.push(event.eventPhase)
    child.addEventListener('click', callback, true)
    child.addEventListener('click', callback, { capture: true, once: true })
    child.addEventListener('click', callback)
    child.removeEventListener('click', callback, false)
    child.dispatchEvent({ type: 'click' })
    child.dispatchEvent({ type: 'click' })
    assert.deepEqual(phases, [2, 2], 'duplicate add must not change original capture/once options')
    child.removeEventListener('click', callback, true)
    child.dispatchEvent({ type: 'click' })
    assert.deepEqual(phases, [2, 2])
  })

  test('once listeners are removed before reentrant dispatch', () => {
    const { child } = fixture()
    let calls = 0
    child.addEventListener('click', () => {
      calls++
      if (calls === 1) child.dispatchEvent({ type: 'click' })
    }, { once: true })
    child.dispatchEvent({ type: 'click' })
    child.dispatchEvent({ type: 'click' })
    assert.equal(calls, 1)
  })

  test('passive and non-cancelable events cannot prevent default', () => {
    const { child } = fixture()
    const callback = event => event.preventDefault()
    child.addEventListener('wheel', callback, { passive: true })
    const passive = { type: 'wheel', cancelable: true }
    assert.equal(child.dispatchEvent(passive), true)
    assert.equal(passive.defaultPrevented, false)
    child.removeEventListener('wheel', callback)
    child.addEventListener('wheel', callback)
    const active = { type: 'wheel', cancelable: true }
    assert.equal(child.dispatchEvent(active), false)
    assert.equal(active.defaultPrevented, true)
    const fixed = { type: 'wheel', cancelable: false }
    assert.equal(child.dispatchEvent(fixed), true)
    assert.equal(fixed.defaultPrevented, false)
  })

  test('Vue option suffixes dispatch in phase and preserve registration order when updated', () => {
    const { shell, panel, child } = fixture()
    const calls = []
    const first = () => calls.push('old')
    shell.patchProp(child, 'onClick', null, first)
    child.addEventListener('click', () => calls.push('listener'))
    shell.patchProp(child, 'onClick', first, () => calls.push('updated'))
    shell.patchProp(panel, 'onClickOnceCapture', null, event => calls.push(`capture:${event.eventPhase}`))
    child.dispatchEvent({ type: 'click', bubbles: true })
    child.dispatchEvent({ type: 'click', bubbles: true })
    assert.deepEqual(calls, ['capture:1', 'updated', 'listener', 'updated', 'listener'])
  })

  test('removing one Vue option variant leaves other handlers hittable', () => {
    const { shell, child } = fixture()
    const callback = () => {}
    shell.patchProp(child, 'onClick', null, callback)
    shell.patchProp(child, 'onClickCapture', null, callback)
    shell.take()
    shell.patchProp(child, 'onClickCapture', callback, null)
    const ops = shell.take().split('\x1e').map(value => value.split('\x1f'))
    assert.deepEqual(ops, [['p', String(child.__id), 'onClick', '-']], 'native event bit is the union of remaining registrations')
    shell.patchProp(child, 'onClick', callback, null)
    assert.equal(shell.take(), `p\x1f${child.__id}\x1fonClick\x1f0`)
  })

  test('listeners removed during dispatch do not run and newly added peers wait', () => {
    const { child } = fixture()
    const calls = []
    const removed = () => calls.push('removed')
    const added = () => calls.push('added')
    child.addEventListener('click', () => {
      calls.push('first')
      child.removeEventListener('click', removed)
      child.addEventListener('click', added)
    })
    child.addEventListener('click', removed)
    child.dispatchEvent({ type: 'click' })
    assert.deepEqual(calls, ['first'])
    child.dispatchEvent({ type: 'click' })
    assert.deepEqual(calls, ['first', 'first', 'added'])
  })

  test('the propagation path is fixed before an event handler reparents its target', () => {
    const { shell, root, panel, child } = fixture()
    const calls = []
    child.addEventListener('click', () => { calls.push('target'); shell.nodeOps.insert(child, root) })
    panel.addEventListener('click', () => calls.push('old parent'))
    root.addEventListener('click', () => calls.push('root'))
    child.dispatchEvent({ type: 'click', bubbles: true })
    assert.deepEqual(calls, ['target', 'old parent', 'root'])
  })

  test('handleEvent objects receive their own receiver and can be removed by identity', () => {
    const { child } = fixture()
    const listener = { count: 0, handleEvent(event) { this.count++; assert.equal(event.currentTarget, child) } }
    child.addEventListener('click', listener)
    child.dispatchEvent({ type: 'click' })
    child.removeEventListener('click', listener)
    child.dispatchEvent({ type: 'click' })
    assert.equal(listener.count, 1)
  })

  test('native tap carries mouse buttons, modifiers and one bubbling event', () => {
    const { shell, panel, child } = fixture()
    const events = []
    panel.addEventListener('contextmenu', event => events.push({ target: event.target, current: event.currentTarget, button: event.button,
      buttons: event.buttons, x: event.clientX, y: event.clientY, shift: event.shiftKey, ctrl: event.ctrlKey, alt: event.altKey, meta: event.metaKey }))
    createTap(shell)(child.__id, JSON.stringify({ type: 'contextmenu', button: 2, buttons: 2, x: 14, y: 25, shift: true, ctrl: true, alt: true, meta: true }))
    assert.deepEqual(events, [{ target: child, current: panel, button: 2, buttons: 2, x: 14, y: 25, shift: true, ctrl: true, alt: true, meta: true }])
  })

  test('a listener attached by Vue during dispatch does not observe the triggering event', async () => {
    const shell = createShell()
    const root = shell.makeRoot('ROOT')
    const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })
    const calls = []
    const childClick = () => {
      calls.push('child')
      renderer.render(h('section', { onClick: () => calls.push('new parent') }, [h('button', { onClick: childClick }, 'change')]), root)
    }
    renderer.render(h('section', null, [h('button', { onClick: childClick }, 'change')]), root)
    await nextTick()
    const child = root.__children[0].__children[0]
    child.dispatchEvent({ type: 'click', bubbles: true })
    assert.deepEqual(calls, ['child'], 'parent registration belongs to the next event')
    child.dispatchEvent({ type: 'click', bubbles: true })
    assert.deepEqual(calls, ['child', 'child', 'new parent'])
    renderer.render(null, root)
  })

  test('an ancestor removing its target during capture does not change the recorded path', () => {
    const { shell, root, panel, child } = fixture()
    const calls = []
    root.addEventListener('click', () => { calls.push('capture'); shell.nodeOps.remove(panel) }, true)
    child.addEventListener('click', () => calls.push('target'))
    panel.addEventListener('click', () => calls.push('parent'))
    child.dispatchEvent({ type: 'click', bubbles: true })
    assert.deepEqual(calls, ['capture', 'target', 'parent'])
  })

  test('Vue refs keep native element identity instead of reactive proxies', async () => {
    const shell = createShell()
    const root = shell.makeRoot('ROOT')
    const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })
    const element = ref(null)
    const app = renderer.createApp({ setup: () => () => h('button', { ref: element }, 'identity') })
    app.mount(root)
    await nextTick()
    assert.equal(isProxy(element.value), false)
    assert.equal(element.value, root.__children[0])
    const map = new WeakMap([[element.value, 'registered']])
    let received
    root.__children[0].addEventListener('click', event => { received = map.get(event.target) })
    root.__children[0].dispatchEvent({ type: 'click' })
    assert.equal(received, 'registered')
    app.unmount()
  })

  test('capture-only mouse observers do not claim a native press target', () => {
    const { shell, panel, child } = fixture()
    const calls = []
    panel.addEventListener('mousedown', () => calls.push('capture'), true)
    assert.equal(shell.take(), `p\x1f${panel.__id}\x1fonMousedown\x1f0`, 'capture observes descendant presses; it must not consume an editor surface click')
    createTap(shell)(child.__id, '{"type":"mousedown"}')
    assert.deepEqual(calls, ['capture'], 'capture still runs on the deep event path')
    const direct = () => calls.push('direct')
    panel.addEventListener('mousedown', direct)
    assert.equal(shell.take(), `p\x1f${panel.__id}\x1fonMousedown\x1f-`)
    panel.removeEventListener('mousedown', direct)
    assert.equal(shell.take(), `p\x1f${panel.__id}\x1fonMousedown\x1f0`)
  })

  test('event construction does not depend on writable browser Event prototype accessors', () => {
    const { child } = fixture()
    let called = 0
    child.addEventListener('click', event => { called++; assert.equal(event.target, child); event.preventDefault() })
    const event = new Event('click', { bubbles: true, cancelable: true })
    assert.equal(child.dispatchEvent(event), false)
    assert.equal(called, 1)
    assert.equal(event.currentTarget, null)
    assert.equal(event.defaultPrevented, true)
  })
})

await describe("Window events", async () => {
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const compiled = new Map()
  async function fixture(product = false) {
    if (!compiled.has(product)) compiled.set(product, build({
      absWorkingDir: uiRoot, stdin: { contents: `
      import '../packages/crabpad-sdk/vue-native/runtime/host-shims.js'
      ${product ? "import './native/components/editor-shim.js'" : ''}
      import { createShell, createTap } from '../packages/crabpad-sdk/vue-native/runtime/ops-core.js'
      import { on, off } from 'evtd'
      export { on, off }
      export const shell = createShell()
      export const root = shell.makeRoot('ROOT')
      export const child = shell.nodeOps.createElement('button')
      shell.nodeOps.insert(child, root)
      export const tap = createTap(shell)
    `, resolveDir: uiRoot },
      bundle: true, format: 'cjs', platform: 'neutral', write: false, target: 'es2020',
      conditions: ['require', 'default'], mainFields: ['module', 'main'], logLevel: 'silent',
    }))
    const module = { exports: {} }
    const sandbox = { module, exports: module.exports }
    runInNewContext((await compiled.get(product)).outputFiles[0].text, sandbox, { timeout: 10000 })
    return { ...module.exports, sandbox }
  }

  test('product editor shim preserves document listener registration and removal', async () => {
    const { child, tap, sandbox } = await fixture(true)
    const calls = []
    const capture = event => calls.push(['capture', event.target === child, event.eventPhase])
    const bubble = event => calls.push(['bubble', event.target === child, event.eventPhase])
    sandbox.document.addEventListener('click', capture, { capture: true, once: true })
    sandbox.document.addEventListener('click', bubble)
    tap(child.__id, '{"type":"click"}')
    assert.deepEqual(calls, [['capture', true, 1], ['bubble', true, 3]])
    sandbox.document.removeEventListener('click', bubble)
    tap(child.__id, '{"type":"click"}')
    assert.equal(calls.length, 2, 'both once removal and explicit removal use the same table')
  })

  test('element events traverse native document and window with real listener options', async () => {
    const { root, child, tap, sandbox } = await fixture()
    const calls = []
    const capture = event => calls.push(['window capture', event.eventPhase, event.target === child])
    sandbox.addEventListener('click', capture, true)
    sandbox.document.addEventListener('click', event => calls.push(['document capture', event.eventPhase, event.target === child]), true)
    child.addEventListener('click', event => calls.push(['target', event.eventPhase, event.target === child]))
    sandbox.document.addEventListener('click', event => calls.push(['document bubble', event.eventPhase, event.target === child]))
    sandbox.addEventListener('click', event => calls.push(['window bubble', event.eventPhase, event.target === child]))
    tap(child.__id, '{"type":"click"}')
    assert.deepEqual(calls, [['window capture', 1, true], ['document capture', 1, true], ['target', 2, true], ['document bubble', 3, true], ['window bubble', 3, true]])
    assert.equal(root.parentNode, sandbox.document)
    assert.equal(child.getRootNode(), sandbox.document)
    sandbox.removeEventListener('click', capture, true)
  })

  test('evtd delegated element and window listeners receive one matching native event', async () => {
    const { root, child, tap, on, off, sandbox } = await fixture()
    const calls = []
    const callback = event => calls.push([event.target === child, event.currentTarget === root])
    on('click', root, callback)
    tap(child.__id, '{"type":"click"}')
    assert.deepEqual(calls, [[true, true]], 'Naive delegates through window, not the element listener table')
    off('click', root, callback)
    tap(child.__id, '{"type":"click"}')
    assert.equal(calls.length, 1)
    let resized = 0
    const resize = () => resized++
    on('resize', sandbox.window, resize)
    sandbox.__vlineDispatchWindow('resize')
    assert.equal(resized, 1)
    off('resize', sandbox.window, resize)
  })

  test('delegated capture does not replace the stop hooks used by later native listeners', async () => {
    const { root, child, tap, on, sandbox } = await fixture()
    const calls = []
    on('click', root, () => calls.push('delegated capture'), true)
    child.addEventListener('click', event => { calls.push('target'); event.stopPropagation() })
    sandbox.addEventListener('click', () => calls.push('window bubble'))
    tap(child.__id, '{"type":"click"}')
    assert.deepEqual(calls, ['delegated capture', 'target'])
  })

  test('window listener after evtd still sees the real current target', async () => {
    const { root, child, tap, on, sandbox } = await fixture()
    let current
    on('click', root, () => {})
    sandbox.addEventListener('click', event => { current = event.currentTarget })
    tap(child.__id, '{"type":"click"}')
    assert.equal(current, sandbox.window)
  })

  test('native window once capture listeners remove correctly and cannot cancel resize', async () => {
    const { sandbox } = await fixture()
    const calls = []
    sandbox.addEventListener('resize', event => { event.preventDefault(); calls.push([event.eventPhase, event.defaultPrevented]) }, { once: true, capture: true })
    sandbox.__vlineDispatchWindow('resize')
    sandbox.__vlineDispatchWindow('resize')
    assert.deepEqual(calls, [[2, false]])
  })
})

await describe("Keyboard, focus, pointer and selection", async () => {
  const require = createRequire(import.meta.url)
  const plugins = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const built = await build({
    stdin: { contents: `
    import { h } from 'vue'
    import { mountNative } from '../packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
    globalThis.seen = []
    const record = e => { seen.push({ type:e.type, composing:e.isComposing, cancelable:e.cancelable, active:document.activeElement===e.target, key:e.key, code:e.code, meta:e.metaKey, repeat:e.repeat }); e.preventDefault() }
    mountNative({ render:() => h('section', { onFocusin: record, onFocusout: record }, [
      h('input', { ref:el=>{globalThis.input=el}, onKeydown:record, onKeyup:record, onInput:record, onFocus:record, onBlur:record, onCompositionstart:record, onCompositionend:record }),
      h('button', { ref:el=>{globalThis.button=el} }, 'Next'),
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

  test('starter forwards DOM composition and keyboard metadata on both phases', () => {
    const f = fixture()
    for (const type of ['keydown', 'keyup']) f.VLINE.input(JSON.stringify({ id: f.input.__id, type, key: 'F2', code: 'F2', composing: true, meta: true, repeat: type === 'keydown' }))
    assert.deepEqual(Array.from(f.seen, e => ({ ...e })), [
      { type:'keydown', composing:true, cancelable:true, active:false, key:'F2', code:'F2', meta:true, repeat:true },
      { type:'keyup', composing:true, cancelable:true, active:false, key:'F2', code:'F2', meta:true, repeat:false },
    ])
  })

  test('input and composition notifications cannot be canceled after the host already applied the edit', () => {
    const f = fixture()
    for (const type of ['input', 'compositionstart', 'compositionend']) {
      assert.equal(f.VLINE.input(JSON.stringify({ id:f.input.__id, type, text:'a', composing:type==='compositionstart' })), '0', type)
    }
    assert.ok(f.seen.every(e => e.cancelable === false))
  })

  test('host-confirmed focus updates activeElement before focus handlers and clears it before blur', () => {
    const f = fixture()
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'focus' }))
    assert.equal(f.document.activeElement, f.input)
    assert.equal(f.seen[0].active, true)
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'blur' }))
    assert.equal(f.document.activeElement, null)
    assert.equal(f.seen[1].active, false)
  })

  test('blur requests and related targets stay on the host-confirmed focus channel', () => {
    const f = fixture()
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'focus' }))
    f.input.blur()
    assert.match(f.VLINE.take(), new RegExp(`p\\x1f${f.input.__id}\\x1f__blurRequest\\x1f1(?:\\x1e|$)`))
    assert.equal(f.document.activeElement === f.input, true, 'blur is not confirmed until the host replies')
    let related
    f.input.addEventListener('focusout', event => { related = event.relatedTarget })
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'blur', relatedTargetId:f.button.__id }))
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'focusout', relatedTargetId:f.button.__id }))
    assert.equal(related === f.button, true, 'relatedTarget must be the actual native node, not its number')
  })

  test('native selection API keeps UTF16 offsets and requests host normalization', () => {
    const f = fixture()
    f.input.value = 'A😀e\u0301Z'
    f.input.setSelectionRange(1, 3, 'backward')
    assert.equal(f.input.selectionStart, 1)
    assert.equal(f.input.selectionEnd, 3)
    assert.equal(f.input.selectionDirection, 'backward')
    const ops = f.VLINE.take()
    assert.match(ops, /__selectionRequest/)
    assert.match(ops, /"start":1,"end":3,"direction":"backward"/)
    f.input.select()
    assert.equal(f.input.selectionStart, 0)
    assert.equal(f.input.selectionEnd, 6, 'DOM selection offsets count UTF16 code units, not bytes')
    f.input.selectionStart = 2
    assert.equal(f.input.selectionStart, 2)
    f.input.selectionEnd = 1
    assert.equal(f.input.selectionStart, 1)
    assert.equal(f.input.selectionEnd, 1)
  })

  test('host selection echoes update readable offsets before listeners without issuing another request', () => {
    const f = fixture()
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'input', text:'A😀Z', selectionStart:1, selectionEnd:3, selectionDirection:'backward' }))
    assert.equal(f.input.selectionStart, 1)
    assert.equal(f.input.selectionEnd, 3)
    assert.equal(f.input.selectionDirection, 'backward')
    assert.doesNotMatch(f.VLINE.take(), /__selectionRequest/, 'host echo must not become a JS request loop')
  })

  test('pointer capture requests require an active pointer and are confirmed by host events', () => {
    const f = fixture()
    assert.equal(typeof f.input.setPointerCapture, 'function')
    assert.throws(() => f.input.setPointerCapture(1), error => error.name === 'NotFoundError')
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
    f.input.setPointerCapture(1)
    assert.match(f.VLINE.take(), /__pointerCaptureRequest/)
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1 }))
    assert.equal(f.input.hasPointerCapture(1), true)
    f.input.releasePointerCapture(1)
    assert.match(f.VLINE.take(), /"capture":false/)
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'lostpointercapture', pointerId:1 }))
    assert.equal(f.input.hasPointerCapture(1), false)
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerup', pointerId:1, pointerType:'mouse', buttons:0 }))
    assert.throws(() => f.input.setPointerCapture(1), error => error.name === 'NotFoundError')
  })

  test('pointer boundaries carry real targets, metadata and non-bubbling non-cancelable enter/leave', () => {
    const f = fixture(), seen = []
    for (const type of ['pointerenter', 'pointerleave', 'mouseenter', 'mouseleave']) {
      f.input.addEventListener(type, event => {
        seen.push({ type:event.type, target:event.target, current:event.currentTarget, related:event.relatedTarget,
          x:event.clientX, y:event.clientY, buttons:event.buttons, shift:event.shiftKey, cancelable:event.cancelable })
        event.preventDefault()
      })
      f.input.parentNode.addEventListener(type, () => assert.fail(`${type} must not bubble`))
      assert.equal(f.VLINE.input(JSON.stringify({ id:f.input.__id, type, relatedTargetId:f.button.__id,
        pointerId:1, pointerType:'mouse', clientX:12.5, clientY:8, buttons:0, shift:true })), '0')
    }
    assert.equal(seen.length, 4)
    for (const event of seen) {
      assert.equal(event.target, f.input)
      assert.equal(event.current, f.input)
      assert.equal(event.related, f.button)
      assert.equal(event.cancelable, false)
      assert.equal(event.x, 12.5)
      assert.equal(event.y, 8)
      assert.equal(event.shift, true)
    }
  })

  test('pending set then release capture requests cancel before a host confirmation', () => {
    const f = fixture()
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
    f.input.setPointerCapture(1)
    f.input.releasePointerCapture(1)
    const requests = f.VLINE.take().split('\x1e').filter(op => op.includes('__pointerCaptureRequest'))
      .map(op => JSON.parse(op.split('\x1f')[3]))
    assert.deepEqual(requests.map(request => request.capture), [true, false])
    assert.ok(requests[1].sequence > requests[0].sequence, 'private requests retain cross-node ordering')
    assert.equal(f.input.hasPointerCapture(1), false, 'requests are not host confirmation')
  })

  test('capture requests reject detached nodes and unsupported device scope', () => {
    const f = fixture()
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:2, pointerType:'touch', buttons:1 }))
    assert.throws(() => f.input.setPointerCapture(2), error => error.name === 'NotFoundError')
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
    f.input.parentNode.__children.splice(f.input.parentNode.__children.indexOf(f.input), 1)
    assert.throws(() => f.input.setPointerCapture(1), error => error.name === 'InvalidStateError')
  })

  test('capture transfer confirmations cannot clear a newer owner through a stale lost event', () => {
    const f = fixture()
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, buttons:1 }))
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1 }))
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'lostpointercapture', pointerId:1 }))
    f.VLINE.input(JSON.stringify({ id:f.button.__id, type:'gotpointercapture', pointerId:1 }))
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'lostpointercapture', pointerId:1 }))
    assert.equal(f.input.hasPointerCapture(1), false)
    assert.equal(f.button.hasPointerCapture(1), true)
  })

  test('missing-target cancellation still clears the active mouse pointer', () => {
    const f = fixture()
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, buttons:1 }))
    f.VLINE.input(JSON.stringify({ id:999999, type:'pointercancel', pointerId:1, buttons:0 }))
    assert.throws(() => f.input.setPointerCapture(1), error => error.name === 'NotFoundError')
  })

  test('capture state is updated before got/lost listeners and cleared by unmount', () => {
    const f = fixture(), seen = []
    for (const type of ['gotpointercapture', 'lostpointercapture']) f.input.addEventListener(type, e => {
      seen.push([type, e.target.hasPointerCapture(e.pointerId), e.cancelable, e.target === e.currentTarget])
      e.preventDefault()
    })
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
    assert.equal(f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1 })), '0')
    assert.equal(f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'lostpointercapture', pointerId:1 })), '0')
    assert.deepEqual(seen, [['gotpointercapture',true,false,true], ['lostpointercapture',false,false,true]])
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1 }))
    f.input.setPointerCapture(1)
    const input = f.input
    f.VLINE.unmount()
    assert.equal(input.hasPointerCapture(1), false)
    assert.equal(f.__vlineActivePointers.size, 0)
    assert.equal(f.__vlinePendingPointerCapture.size, 0)
  })

  test('releasePointerCapture rejects unknown pointers just like setPointerCapture', () => {
    const f = fixture()
    assert.throws(() => f.input.releasePointerCapture(1), error => error.name === 'NotFoundError')
    assert.throws(() => f.input.releasePointerCapture(2), error => error.name === 'NotFoundError')
  })

  test('pointerup with another mouse button held retains capture eligibility until final release', () => {
    const f = fixture()
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:3 }))
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerup', pointerId:1, pointerType:'mouse', buttons:2 }))
    assert.doesNotThrow(() => f.input.setPointerCapture(1))
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerup', pointerId:1, pointerType:'mouse', buttons:0 }))
    assert.throws(() => f.input.setPointerCapture(1), error => error.name === 'NotFoundError')
  })

  test('pointer review: captured pointerup can release before handler cleanup without a fatal diagnostic', () => {
    const f = fixture(), phases = []
    let reachedCleanup = false
    f.input.addEventListener('pointerdown', event => f.input.setPointerCapture(event.pointerId))
    f.input.addEventListener('pointerup', event => {
      phases.push([event.type, f.input.hasPointerCapture(event.pointerId)])
      if (f.input.hasPointerCapture(event.pointerId)) f.input.releasePointerCapture(event.pointerId)
      reachedCleanup = true
    })
    f.input.addEventListener('lostpointercapture', event => phases.push([event.type, f.input.hasPointerCapture(event.pointerId)]))
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
    f.VLINE.take()
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1, pointerType:'mouse', buttons:1 }))
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerup', pointerId:1, pointerType:'mouse', buttons:0 }))
    assert.equal(reachedCleanup, true, `pointerup cleanup was interrupted: ${f.VLINE.diag()}`)
    assert.equal(JSON.parse(f.VLINE.diag()).error, '')
    assert.match(f.VLINE.take(), /__pointerCaptureRequest\x1f\{"pointerId":1,"capture":false,/)
    assert.equal(f.input.hasPointerCapture(1), true, 'release remains host-confirmed until lostpointercapture')
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'lostpointercapture', pointerId:1, pointerType:'mouse', buttons:0 }))
    assert.deepEqual(phases, [['pointerup',true], ['lostpointercapture',false]])
    assert.equal(f.__vlineActivePointers.size, 0)
    assert.equal(f.__vlinePendingPointerCapture.size, 0)
    assert.throws(() => f.input.setPointerCapture(1), error => error.name === 'NotFoundError')
  })

  test('pointer review: pending transfer cancellation requests a null override despite another confirmed owner', () => {
    const f = fixture()
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
    f.input.setPointerCapture(1)
    f.VLINE.take()
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1, buttons:1 }))
    f.button.addEventListener('pointermove', event => {
      f.button.setPointerCapture(event.pointerId)
      f.button.releasePointerCapture(event.pointerId)
    })
    f.VLINE.input(JSON.stringify({ id:f.button.__id, type:'pointermove', pointerId:1, buttons:1 }))
    const requests = f.VLINE.take().split('\x1e').filter(op => op.includes('__pointerCaptureRequest'))
      .map(op => ({ id:Number(op.split('\x1f')[1]), ...JSON.parse(op.split('\x1f')[3]) }))
    assert.deepEqual(requests.map(request => [request.id, request.capture]), [[f.button.__id,true],[f.button.__id,false]])
    assert.ok(requests[1].sequence > requests[0].sequence)
    assert.equal(f.__vlinePendingPointerCapture.get(1), null, 'null is the desired override, not release of the old node id')
    assert.equal(f.input.hasPointerCapture(1), true, 'old owner remains readable until host lost confirmation')
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'lostpointercapture', pointerId:1, buttons:1 }))
    assert.equal(f.input.hasPointerCapture(1), false)
  })

  test('pointer review: old confirmed owner cannot cancel a newer pending capture owner', () => {
    const f = fixture()
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
    f.input.setPointerCapture(1)
    f.VLINE.take()
    f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1, buttons:1 }))
    f.button.setPointerCapture(1)
    f.input.releasePointerCapture(1)
    const requests = f.VLINE.take().split('\x1e').filter(op => op.includes('__pointerCaptureRequest'))
      .map(op => ({ id:Number(op.split('\x1f')[1]), ...JSON.parse(op.split('\x1f')[3]) }))
    assert.deepEqual(requests.map(request => [request.id, request.capture]), [[f.button.__id,true]],
      'release checks the effective pending owner, not the stale confirmed owner')
    assert.equal(f.__vlinePendingPointerCapture.get(1), f.button)
  })

  test('programmatic focus accepts button and tabindex targets but waits for Rust confirmation', () => {
    const f = fixture()
    f.button.focus()
    assert.match(f.VLINE.take(), new RegExp(`q\\x1f${f.button.__id}(?:\\x1e|$)`))
    assert.equal(f.document.activeElement, null, 'JS must not take focus ownership before the host accepts it')
  })

  test('static selection echo exposes read-only text and UTF16 offsets without editing the element value', () => {
    const f = fixture(), notifications = []
    f.document.addEventListener('selectionchange', event => notifications.push([event.cancelable, String(f.document.getSelection())]))
    const previous = f.button.value
    f.VLINE.input(JSON.stringify({ id:f.button.__id, type:'documentselection', text:'😀', selectionStart:1, selectionEnd:3, selectionDirection:'backward' }))
    const selection = f.document.getSelection()
    assert.equal(String(selection), '😀')
    assert.equal(selection.anchorNode, f.button)
    assert.equal(selection.focusNode, f.button)
    assert.equal(selection.anchorOffset, 3)
    assert.equal(selection.focusOffset, 1)
    assert.equal(selection.isCollapsed, false)
    assert.equal(selection.rangeCount, 1)
    assert.equal(f.button.value, previous, 'static selection is not a form input echo')
    assert.deepEqual(notifications, [[false,'😀']])
    assert.doesNotMatch(f.VLINE.take(), /__selectionRequest|__inputValue/, 'readback does not become an edit request')
    selection.removeAllRanges()
    assert.match(f.VLINE.take(), /__clearDocumentSelectionRequest/)
    assert.equal(String(f.document.getSelection()), '😀', 'clearing also requires host confirmation')
    f.VLINE.input(JSON.stringify({ id:1, type:'documentselection', text:'', selectionStart:0, selectionEnd:0, selectionDirection:'none' }))
    assert.equal(String(f.document.getSelection()), '')
    assert.equal(f.document.getSelection().rangeCount, 0)
  })

  test('static selection is cleared on unmount and missing targets cannot leave a stale selection', () => {
    const f = fixture()
    f.VLINE.input(JSON.stringify({ id:f.button.__id, type:'documentselection', text:'Next', selectionStart:0, selectionEnd:4, selectionDirection:'forward' }))
    f.VLINE.input(JSON.stringify({ id:999999, type:'documentselection', text:'stale', selectionStart:0, selectionEnd:5, selectionDirection:'forward' }))
    assert.equal(String(f.document.getSelection()), '')
    f.VLINE.input(JSON.stringify({ id:f.button.__id, type:'documentselection', text:'Next', selectionStart:0, selectionEnd:4, selectionDirection:'forward' }))
    f.VLINE.unmount()
    assert.equal(String(f.document.getSelection()), '')
  })
})
