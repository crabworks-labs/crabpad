import test from 'node:test'
import assert from 'node:assert/strict'
import { createShell } from '../native/components/ops-core.js'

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
