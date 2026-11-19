import test from 'node:test'
import assert from 'node:assert/strict'
import { createShell } from '../native/components/ops-core.js'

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
