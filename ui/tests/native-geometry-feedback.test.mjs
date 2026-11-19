import test from 'node:test'
import assert from 'node:assert/strict'
import '../native/components/host-shims.js'
import { createShell } from '../native/components/ops-core.js'

function fixture() {
  const shell = createShell()
  const root = shell.makeRoot('ROOT')
  const target = shell.nodeOps.createElement('div')
  const container = shell.nodeOps.createElement('div')
  shell.nodeOps.insert(target, root)
  shell.nodeOps.insert(container, root)
  shell.take()
  globalThis.__vlineViewport = undefined
  return { shell, root, target, container }
}

function frame(target, container, x = 10, containerX = 100) {
  return { w: 640, h: 480,
    rects: { [target.__id]: [x, 20, 100, 40], [container.__id]: [containerX, 0, 640, 0] },
    sizes: { [target.__id]: [100, 40, 96, 36, 4, 2, 88, 32] },
    frames: { [target.__id]: { transitions: [], animations: [], box: [0, 0, 100, 40] } } }
}

function removeAll({ shell, root }) {
  for (const child of [...root.__children]) shell.nodeOps.remove(child)
}

test('geometry callbacks see a complete presented frame and coalesce the same callback across targets', () => {
  const f = fixture(), { shell, target, container } = f
  try {
    assert.equal(typeof shell.setRects, 'function')
    const calls = []
    const callback = () => calls.push([target.getBoundingClientRect().x,
      container.getBoundingClientRect().x, target.offsetWidth, target.__nativeFrame.box[0]])
    const stopTarget = target.__observeNativeGeometry(callback)
    const stopContainer = container.__observeNativeGeometry(callback)
    shell.setRects(frame(target, container))
    assert.deepEqual(calls, [[10, 100, 100, 0]], 'all rects, layout sizes and frames precede one callback')
    const previous = target.__rect
    shell.setRects(frame(target, container))
    assert.equal(target.__rect, previous, 'unchanged presented rect retains its identity')
    assert.equal(calls.length, 1)
    shell.setRects(frame(target, container, 30, 200))
    assert.deepEqual(calls.at(-1), [30, 200, 100, 0])
    assert.equal(calls.length, 2, 'two changed source elements still require only one sync')
    stopTarget(); stopContainer()
    shell.setRects(frame(target, container, 50, 300))
    assert.equal(calls.length, 2)
  } finally { removeAll(f) }
})

test('each geometry subscription receives its first confirmed frame and independently owns cancellation', () => {
  const f = fixture(), { shell, target, container } = f
  try {
    assert.equal(typeof shell.setRects, 'function')
    shell.setRects(frame(target, container))
    const calls = []
    const callback = () => calls.push(target.getBoundingClientRect().x)
    const stopA = target.__observeNativeGeometry(callback)
    const stopB = target.__observeNativeGeometry(callback)
    assert.deepEqual(calls, [], 'registration must not read a partly published frame')
    shell.setRects(frame(target, container))
    assert.deepEqual(calls, [10], 'initial observation is delivered even if the frame was already stable')
    stopA(); stopA()
    shell.setRects(frame(target, container, 30))
    assert.deepEqual(calls, [10, 30], 'cancelling one registration does not cancel another')
    stopB()
    shell.setRects(frame(target, container, 50))
    assert.deepEqual(calls, [10, 30])
    assert.throws(() => target.__observeNativeGeometry(null), /callback.*function/i)
  } finally { removeAll(f) }
})

test('geometry notifications respect cancellation during dispatch and isolate synchronous and async errors', async () => {
  const f = fixture(), { shell, target, container } = f
  try {
    assert.equal(typeof shell.setRects, 'function')
    const calls = []
    let stopCancelled
    target.__observeNativeGeometry(() => { calls.push('first'); stopCancelled() })
    stopCancelled = target.__observeNativeGeometry(() => calls.push('cancelled'))
    target.__observeNativeGeometry(() => { throw new Error('geometry sync failure') })
    target.__observeNativeGeometry(() => calls.push('last'))
    shell.setRects(frame(target, container))
    assert.deepEqual(calls, ['first', 'last'])
    assert.match(shell.errs.error, /geometry sync failure/)
    target.__observeNativeGeometry(() => Promise.reject(new Error('geometry async failure')))
    shell.setRects(frame(target, container, 30))
    await Promise.resolve(); await Promise.resolve()
    assert.match(shell.errs.error, /geometry async failure/)
  } finally { removeAll(f) }
})

test('keyed moves retain geometry subscriptions but actual removal clears them permanently', () => {
  const f = fixture(), { shell, root, target, container } = f
  try {
    assert.equal(typeof shell.setRects, 'function')
    const calls = []
    target.__observeNativeGeometry(() => calls.push(target.getBoundingClientRect().x))
    shell.setRects(frame(target, container))
    shell.nodeOps.insert(target, container)
    shell.setRects(frame(target, container, 30))
    assert.deepEqual(calls, [10, 30], 'a keyed insertion is a move, not an unmount')
    shell.nodeOps.remove(target)
    assert.equal(target.__nativeGeometryObservers.size, 0, 'unmounted subscriptions cannot retain component closures')
    shell.setRects(frame(target, container, 50))
    shell.nodeOps.insert(target, root)
    shell.setRects(frame(target, container, 70))
    assert.deepEqual(calls, [10, 30], 'late frames and reinsertion do not revive a cancelled subscription')
  } finally { removeAll(f) }
})

test('text replacement clears descendant geometry subscriptions without affecting surviving siblings', () => {
  const f = fixture(), { shell, target, container } = f
  try {
    assert.equal(typeof shell.setRects, 'function')
    const child = shell.nodeOps.createElement('span')
    shell.nodeOps.insert(child, container)
    child.__observeNativeGeometry(() => {})
    target.__observeNativeGeometry(() => {})
    shell.nodeOps.setElementText(container, 'replacement')
    assert.equal(child.__nativeGeometryObservers.size, 0)
    assert.equal(target.__nativeGeometryObservers.size, 1)
  } finally { removeAll(f) }
})

test('layout sizing changes remain visible to ResizeObserver without masquerading as a position update', () => {
  const f = fixture(), { shell, target, container } = f
  let observer
  try {
    assert.equal(typeof shell.setRects, 'function')
    const calls = [], positions = []
    observer = new ResizeObserver(entries => calls.push(entries[0].contentRect.width))
    observer.observe(target)
    target.__observeNativeGeometry(() => positions.push(target.getBoundingClientRect().x))
    shell.setRects(frame(target, container))
    const next = frame(target, container)
    next.sizes[target.__id] = [120, 40, 116, 36, 4, 2, 108, 32]
    shell.setRects(next)
    assert.deepEqual(calls, [88, 108])
    assert.deepEqual(positions, [10], 'unchanged world bounds are not a new position frame')
    assert.equal(target.offsetWidth, 120)
  } finally { observer?.disconnect(); removeAll(f) }
})

test('all entries can share normalized geometry feedback while window resize follows only viewport changes', () => {
  const f = fixture(), { shell, target, container } = f
  let listener
  try {
    assert.equal(typeof shell.setRects, 'function')
    const calls = []
    listener = () => calls.push([globalThis.__vlineViewport.w, target.getBoundingClientRect().x,
      container.getBoundingClientRect().x])
    addEventListener('resize', listener)
    const first = frame(target, container)
    first.w = '640'; first.h = '480'; first.rects[target.__id] = ['10', 20, 100, '40']
    shell.setRects(first)
    const stable = target.__rect
    shell.setRects(frame(target, container))
    shell.setRects(frame(target, container, 30))
    assert.deepEqual(calls, [[640, 10, 100]])
    shell.setRects({ w: 640, h: 480, rects: { [target.__id]: [1, 2, 3] } })
    assert.deepEqual(target.__rect, [30, 20, 100, 40], 'malformed optional rectangles cannot overwrite valid geometry')
    shell.setRects({ w: 800, h: 480, rects: { [target.__id]: ['bad', null, 100, 40] } })
    assert.deepEqual(calls.at(-1), [800, 0, 100])
    assert.notEqual(target.__rect, stable)
  } finally { if (listener) removeEventListener('resize', listener); removeAll(f) }
})
