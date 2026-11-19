import test from 'node:test'
import assert from 'node:assert/strict'
import { createRenderer, h, nextTick, ref, isProxy } from '@vue/runtime-core'
import { createShell, createTap } from '../native/components/ops-core.js'
import { dispatchDomEvent } from '../native/components/renderer-ops.js'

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
