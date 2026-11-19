import test from 'node:test'
import assert from 'node:assert/strict'
import { setImmediate as nextTurn } from 'node:timers/promises'
import { createShell, createTransport, createTap } from '../native/components/ops-core.js'
import { dispatchDomEvent } from '../native/components/renderer-ops.js'

// Exercise the real diagnostic entry points, not a source-text lock or an exported formatter.
const paths = [
  {
    name: 'createShell.onError',
    suffix: '',
    invoke(shell, value) {
      shell.onError(value)
    },
  },
  {
    name: 'createTransport.pushHost catch',
    suffix: '',
    invoke(shell, value) {
      const previous = Object.getOwnPropertyDescriptor(globalThis, '__vlineInHandlers')
      let delivered
      try {
        globalThis.__vlineInHandlers = [
          () => { throw value },
          ({ data }) => { delivered = data },
        ]
        assert.equal(createTransport(shell).pushHost('{"kind":"probe"}'), 1)
        assert.deepEqual(delivered, { kind: 'probe' }, 'dispatch continues after the throwing listener')
      } finally {
        if (previous) Object.defineProperty(globalThis, '__vlineInHandlers', previous)
        else delete globalThis.__vlineInHandlers
      }
    },
  },
  {
    name: 'createTap missing-node fallback catch',
    suffix: ' | in-tap#901 click',
    invoke(shell, value) {
      assert.equal(shell.byId.has(901), false, 'exercise the fallback, not renderer-ops dispatch')
      let calls = 0
      shell.HANDLERS.set(901, {
        onClick: [() => { throw value }, () => { calls++ }],
      })
      assert.equal(createTap(shell)(901, '{"type":"click"}'), 1)
      assert.equal(calls, 1, 'dispatch continues after the throwing handler')
    },
  },
  ...['addEventListener', 'patchProp'].map((channel) => ({
    name: `createTap real-node ${channel} catch`,
    suffix: ' | in-tap#2 mousedown',
    invoke(shell, value) {
      const root = shell.makeRoot('body')
      const el = shell.nodeOps.createElement('button')
      shell.nodeOps.insert(el, root)
      assert.equal(el.__id, 2)
      assert.equal(shell.byId.get(2), el, 'exercise the real-node dispatch path')
      const calls = []
      let event
      const fail = (e) => { event = e; assert.equal(e.currentTarget, el); throw value }
      if (channel === 'addEventListener') el.addEventListener('mousedown', fail)
      el.addEventListener('mousedown', () => calls.push('listener'))
      shell.patchProp(el, 'onMousedown', null, channel === 'patchProp'
        ? [fail, () => calls.push('prop')]
        : () => calls.push('prop'))
      assert.equal(createTap(shell)(el.__id, '{"type":"mousedown","x":12,"y":34}'), 2)
      assert.deepEqual(calls, ['listener', 'prop'], 'both handler channels continue after the failure')
      assert.equal(event.target, el)
      assert.equal(event.currentTarget, null, 'dispatch restores currentTarget after invoking handlers')
      assert.equal(event.clientX, 12)
      assert.equal(event.clientY, 34)
    },
  })),
]

const message = 'Unknown layout case: invalid-case'
const stack = '    at mount (layout-test.js:4:2)\n    at run (layout-test.js:8:1)'
const unreadable = () => { throw new Error('diagnostic getter must not escape') }
const unprintable = () => ({ [Symbol.toPrimitive]: unreadable })
const cases = [
  ['retains the message alongside a QuickJS frames-only stack', () => ({
    value: { message, stack }, expected: `${message}\n${stack}`,
  })],
  ['does not duplicate the message already present in a normal Error stack', () => {
    const value = new Error(message)
    return { value, expected: value.stack }
  }],
  ['preserves a thrown string', () => ({ value: message, expected: message })],
  ['keeps an empty thrown string observable', () => ({ value: '', expected: '[empty error]' })],
  ['keeps an empty stringified object observable', () => ({
    value: { message: '', stack: '', toString: () => '' }, expected: '[empty error]',
  })],
  ['preserves null', () => ({ value: null, expected: 'null' })],
  ['preserves undefined', () => ({ value: undefined, expected: 'undefined' })],
  ['preserves a falsy primitive', () => ({ value: 0, expected: '0' })],
  ['retains a message without a stack', () => ({ value: { message }, expected: message })],
  ['retains the message when the stack getter throws', () => ({
    value: Object.defineProperty({ message }, 'stack', { get: unreadable }), expected: message,
  })],
  ['retains the stack when the message getter throws', () => ({
    value: Object.defineProperty({ stack }, 'message', { get: unreadable }), expected: stack,
  })],
  ['retains the message when the stack cannot be stringified', () => ({
    value: { message, stack: unprintable() }, expected: message,
  })],
  ['retains the stack when the message cannot be stringified', () => ({
    value: { message: unprintable(), stack }, expected: stack,
  })],
  ['falls back to the thrown value when both getters throw', () => ({
    value: Object.defineProperties({ toString: () => 'opaque error' }, {
      message: { get: unreadable }, stack: { get: unreadable },
    }),
    expected: 'opaque error',
  })],
  ['uses a safe placeholder when no diagnostic part can be stringified', () => ({
    value: { message: unprintable(), stack: unprintable(), [Symbol.toPrimitive]: unreadable },
    expected: '[unprintable error]',
  })],
  ['uses a safe placeholder for a revoked proxy', () => {
    const { proxy, revoke } = Proxy.revocable({}, {})
    revoke()
    return { value: proxy, expected: '[unprintable error]' }
  }],
]

for (const path of paths) {
  for (const [name, makeCase] of cases) {
    test(`${path.name} ${name}`, () => {
      const shell = createShell()
      shell.errs.warn = 'keep warning'
      const { value, expected } = makeCase()
      assert.doesNotThrow(() => path.invoke(shell, value), 'error reporting must not throw again')
      assert.equal(shell.errs.error, expected + path.suffix)
      assert.equal(shell.errs.warn, 'keep warning')
    })
  }
}

function eventHarness(channel, callbacks) {
  const shell = createShell()
  let el = null
  let id = 901
  if (channel === 'fallback') {
    shell.HANDLERS.set(id, { onClick: callbacks })
  } else {
    const root = shell.makeRoot('body')
    el = shell.nodeOps.createElement('button')
    shell.nodeOps.insert(el, root)
    id = el.__id
    if (channel === 'listener') {
      for (const callback of callbacks) el.addEventListener('click', callback)
    } else {
      shell.patchProp(el, 'onClick', null, callbacks)
    }
  }
  return {
    shell, el,
    suffix: ` | in-tap#${id} click`,
    tap: () => createTap(shell)(id, '{"type":"click","x":12,"y":34}'),
  }
}

for (const channel of ['listener', 'props', 'fallback']) {
  test(`createTap ${channel} observes a delayed async rejection after returning without reinvoking handlers`, async () => {
    let reject
    const pending = new Promise((resolve, fail) => { reject = fail })
    const calls = []
    let event
    const harness = eventHarness(channel, [
      async (e) => {
        event = e
        assert.equal(e.currentTarget, harness.el)
        calls.push('async')
        await pending
      },
      () => { calls.push('sync') },
    ])
    harness.shell.errs.warn = 'keep warning'
    const unhandled = []
    const observe = (reason) => unhandled.push(reason)
    process.on('unhandledRejection', observe)
    try {
      assert.equal(harness.tap(), 2, 'tap returns the synchronous invocation count')
      assert.deepEqual(calls, ['async', 'sync'])
      assert.equal(harness.shell.errs.error, '', 'unsettled work is not an error')
      assert.equal(event.target, harness.el)
      assert.equal(event.currentTarget, null, 'currentTarget is only set during dispatch')
      assert.equal(event.clientX, 12)
      assert.equal(event.clientY, 34)
      reject({ message, stack })
      // Observe before Node emits unhandledRejection so the original RED records
      // the missing shell diagnostic; finally also waits one host event-loop turn.
      await Promise.resolve()
      await Promise.resolve()
      await Promise.resolve()
      assert.equal(harness.shell.errs.error, `${message}\n${stack}${harness.suffix}`)
      assert.equal(harness.shell.errs.warn, 'keep warning')
      assert.deepEqual(calls, ['async', 'sync'], 'settlement must not call handlers again')
    } finally {
      await nextTurn()
      process.removeListener('unhandledRejection', observe)
    }
    assert.deepEqual(unhandled, [], 'the dispatcher owns the returned rejection')
  })

  test(`createTap ${channel} async success leaves diagnostics and invocation counts unchanged`, async () => {
    const calls = []
    const harness = eventHarness(channel, [
      async () => { calls.push('async'); await Promise.resolve(); calls.push('settled') },
      () => { calls.push('sync') },
    ])
    harness.shell.errs.error = 'keep prior error'
    harness.shell.errs.warn = 'keep warning'
    assert.equal(harness.tap(), 2)
    assert.deepEqual(calls, ['async', 'sync'])
    await nextTurn()
    assert.deepEqual(calls, ['async', 'sync', 'settled'])
    assert.deepEqual(harness.shell.errs, { error: 'keep prior error', warn: 'keep warning' })
  })

  for (const value of ['', null, undefined, 0]) {
    test(`createTap ${channel} async rejection preserves ${value === '' ? 'empty string' : String(value)}`, async () => {
      const harness = eventHarness(channel, [async () => { throw value }])
      assert.equal(harness.tap(), 1)
      await Promise.resolve()
      await Promise.resolve()
      assert.equal(harness.shell.errs.error, (value === '' ? '[empty error]' : String(value)) + harness.suffix)
      await nextTurn()
    })
  }
}

test('element dispatchEvent reports delayed listener failures to the owning shell', async () => {
  const shell = createShell()
  const el = shell.nodeOps.createElement('input')
  let resolve
  const wait = new Promise(done => { resolve = done })
  let completed = 0
  el.addEventListener('input', async () => { await wait; throw Error('late input listener') })
  el.addEventListener('input', () => { completed++ })
  el.dispatchEvent({ type: 'input', bubbles: true })
  assert.equal(completed, 1)
  assert.equal(shell.errs.error, '')
  resolve()
  await nextTurn()
  assert.match(shell.errs.error, /late input listener/, 'the short-lived event cannot be the only owner of the error')
})

test('dispatchDomEvent preserves propagation hooks and handler arrays while recording async errors', async () => {
  const shell = createShell()
  const el = shell.nodeOps.createElement('button')
  const calls = []
  const event = {
    type: 'click',
    cancelable: true,
    target: el,
    stopPropagation() { calls.push('stop') },
    stopImmediatePropagation() { calls.push('immediate') },
  }
  const stop = event.stopPropagation
  const immediate = event.stopImmediatePropagation
  el.addEventListener('click', async (e) => {
    calls.push('listener')
    e.preventDefault()
    e.stopPropagation()
    await Promise.resolve()
    throw 'async listener failure'
  })
  shell.patchProp(el, 'onClick', null, [
    null,
    (e) => { calls.push('prop'); e.stopImmediatePropagation(); throw 'sync prop failure' },
    false,
    () => { calls.push('after') },
  ])
  assert.equal(dispatchDomEvent(el, event, shell.HANDLERS), 1)
  assert.equal(event.stopPropagation, stop)
  assert.equal(event.stopImmediatePropagation, immediate)
  assert.equal(event.defaultPrevented, true)
  assert.deepEqual(calls, ['listener', 'stop', 'prop', 'immediate'])
  assert.deepEqual(event.__vlineErrors, ['sync prop failure'])
  await Promise.resolve()
  await Promise.resolve()
  await Promise.resolve()
  assert.deepEqual(event.__vlineErrors, ['sync prop failure', 'async listener failure'])
  await nextTurn()
})
