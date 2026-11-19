import test from 'node:test'
import assert from 'node:assert/strict'
import { createRenderer, h, nextTick, ref } from '@vue/runtime-core'
import { createShell, SEP_F } from '../native/components/ops-core.js'

// Exercise the actual shell/DOM and its emitted protocol, never source-text locks.
function takeOps(shell) {
  return shell.take().split('\x1e').filter(Boolean).map((op) => op.split(SEP_F))
}

function propOp(node, key, value) {
  return ['p', String(node.__id), key, value]
}

function styleOp(node, key, value) {
  return ['y', String(node.__id), key, value]
}

test('createShell attribute mutation uses the shared formatter and emits matching operations', () => {
  const shell = createShell()
  const el = shell.nodeOps.createElement('div')
  takeOps(shell)

  assert.doesNotThrow(() => el.setAttribute('v-placement', 'bottom-start'))
  assert.equal(el.getAttribute('v-placement'), 'bottom-start')
  assert.equal(el.hasAttribute('v-placement'), true)
  assert.deepEqual(takeOps(shell), [propOp(el, 'v-placement', 'bottom-start')])
  el.setAttribute('v-placement', 'bottom-start')
  assert.deepEqual(takeOps(shell), [], 'same-value writes must converge without another op')

  const value = 'A&B <中文> "quoted" \'single\' \\path\nnext\tline'
  el.setAttribute('title', value)
  assert.equal(el.getAttribute('title'), value)
  const attributeOps = takeOps(shell)
  assert.deepEqual(attributeOps, [propOp(el, 'title', value)])
  shell.patchProp(el, 'title', null, value)
  assert.deepEqual(takeOps(shell), attributeOps, 'imperative and Vue formatting must agree')

  el.setAttribute('v-overlap', '')
  assert.equal(el.hasAttribute('v-overlap'), true)
  assert.equal(el.getAttribute('v-overlap'), '')
  assert.deepEqual(takeOps(shell), [propOp(el, 'v-overlap', '')], 'empty value is not removal')

  el.removeAttribute('v-placement')
  el.removeAttribute('title')
  el.removeAttribute('v-overlap')
  assert.equal(el.getAttribute('v-placement'), null)
  assert.equal(el.hasAttribute('v-placement'), false)
  assert.equal(el.getAttribute('title'), null)
  assert.equal(el.hasAttribute('v-overlap'), false)
  assert.deepEqual(takeOps(shell), [
    propOp(el, 'v-placement', '-'), propOp(el, 'title', '-'), propOp(el, 'v-overlap', '-'),
  ])
  el.removeAttribute('v-placement')
  assert.deepEqual(takeOps(shell), [], 'removing an absent attribute does not emit again')
})

test('event props distinguish callable handlers from absent or removed icon listeners', () => {
  const shell = createShell()
  const el = shell.nodeOps.createElement('i')
  takeOps(shell)
  for (const value of [undefined, null, [], [null, false], false]) {
    shell.patchProp(el, 'onClick', null, value)
    assert.deepEqual(takeOps(shell), [propOp(el, 'onClick', '0')], 'missing handlers must not claim a click target')
  }
  const fn = () => {}
  shell.patchProp(el, 'onClick', null, [fn])
  assert.deepEqual(takeOps(shell), [propOp(el, 'onClick', '-')], 'legacy callable marker remains compatible')
  shell.patchProp(el, 'onClick', fn, null)
  assert.deepEqual(takeOps(shell), [propOp(el, 'onClick', '0')], 'removal must clear the native event bit')
})

for (const next of [{}, null]) {
  test(`style patch removes every old declaration when replaced with ${JSON.stringify(next)}`, () => {
    const shell = createShell()
    const el = shell.nodeOps.createElement('div')
    const previous = { width: '10px', pointerEvents: 'none' }
    takeOps(shell)
    shell.patchProp(el, 'style', null, previous)
    assert.deepEqual(takeOps(shell), [styleOp(el, 'width', '10px'), styleOp(el, 'pointer-events', 'none')])

    shell.patchProp(el, 'style', previous, next)
    assert.deepEqual(takeOps(shell), [styleOp(el, 'width', '-'), styleOp(el, 'pointer-events', '-')])
    assert.equal(el.style.width, '')
    assert.equal(el.style.pointerEvents, '')
    assert.equal(el.style.cssText, '')
    assert.deepEqual({ ...el.__styleStore }, {})
    shell.patchProp(el, 'style', next, next)
    assert.deepEqual(takeOps(shell), [], 'already-empty styles must converge')
  })
}

test('style patch readback retains wire normalization, CSS variables, and stable store identity', () => {
  const shell = createShell()
  const el = shell.nodeOps.createElement('div')
  const store = el.__styleStore
  const value = { width: 10, zIndex: 3, opacity: 0, '--AccentTone': 'red\x1fgreen\x1eblue' }
  takeOps(shell)
  shell.patchProp(el, 'style', null, value)
  assert.deepEqual({ ...store }, {
    width: '10px', 'z-index': '3', opacity: '0', '--AccentTone': 'red green blue',
  })
  assert.equal(el.__styleStore, store, 'the existing Proxy must keep observing the same store')
  assert.equal(el.style.width, '10px')
  assert.equal(el.style.zIndex, '3')
  assert.equal(el.style.getPropertyValue('--AccentTone'), 'red green blue')
  assert.deepEqual(takeOps(shell), [
    styleOp(el, 'width', '10px'), styleOp(el, 'z-index', '3'),
    styleOp(el, 'opacity', '0'), styleOp(el, '--AccentTone', 'red green blue'),
  ])
  shell.patchProp(el, 'style', value, { ...value })
  assert.deepEqual(takeOps(shell), [], 'an identical Vue patch emits no duplicate changes')
})

test('style patch handles string/object/array transitions and empty individual values', () => {
  const shell = createShell()
  const el = shell.nodeOps.createElement('div')
  const text = 'width:10px;pointer-events:none;--AccentTone:red'
  const object = { width: '20px', '--AccentTone': 'blue' }
  takeOps(shell)
  shell.patchProp(el, 'style', null, text)
  takeOps(shell)
  shell.patchProp(el, 'style', text, object)
  assert.deepEqual(takeOps(shell), [
    styleOp(el, 'pointer-events', '-'), styleOp(el, 'width', '20px'), styleOp(el, '--AccentTone', 'blue'),
  ])
  assert.equal(el.style.pointerEvents, '')
  assert.equal(el.style.width, '20px')

  const string = 'opacity:0.5;--AccentTone:blue'
  shell.patchProp(el, 'style', object, string)
  assert.deepEqual(takeOps(shell), [styleOp(el, 'width', '-'), styleOp(el, 'opacity', '0.5')])
  assert.equal(el.style.cssText, '--AccentTone:blue;opacity:0.5')

  const array = [null, { height: 4 }, 'opacity:0.5;pointer-events:auto', { height: 8, '--AccentTone': 'green' }]
  shell.patchProp(el, 'style', string, array)
  assert.deepEqual(takeOps(shell), [
    styleOp(el, 'height', '8px'), styleOp(el, 'pointer-events', 'auto'), styleOp(el, '--AccentTone', 'green'),
  ])
  assert.equal(el.style.height, '8px', 'last declaration in an array wins')
  shell.patchProp(el, 'style', array, { height: '', opacity: null, pointerEvents: undefined, '--AccentTone': '' })
  assert.deepEqual(takeOps(shell).sort(), [
    styleOp(el, 'height', '-'), styleOp(el, 'opacity', '-'),
    styleOp(el, 'pointer-events', '-'), styleOp(el, '--AccentTone', '-'),
  ].sort())
  assert.equal(el.style.cssText, '')
})

test('object style patches preserve directive-owned z-index and geometry while removing retired vnode keys', () => {
  const shell = createShell()
  const el = shell.nodeOps.createElement('div')
  const previous = { color: '#111111', width: '10px' }
  shell.patchProp(el, 'style', null, previous)
  takeOps(shell)
  el.style.zIndex = '2000'
  el.style.transform = 'translateX(24px)'
  takeOps(shell)
  shell.patchProp(el, 'style', previous, { color: '#222222' })
  assert.equal(el.style.zIndex, '2000', 'a Vue css-vars update must not erase the modal directive layer')
  assert.equal(el.style.transform, 'translateX(24px)', 'a reactive style object must not erase follower geometry')
  assert.equal(el.style.width, '', 'retired vnode-owned properties must still be removed')
  assert.deepEqual(takeOps(shell), [styleOp(el, 'width', '-'), styleOp(el, 'color', '#222222')])
  shell.patchProp(el, 'style', { color: '#222222' }, { color: '#222222' })
  assert.deepEqual(takeOps(shell), [], 'directive state does not prevent same-value convergence')
  shell.patchProp(el, 'style', { color: '#222222' }, null)
  assert.equal(el.style.cssText, '', 'removing the style attribute still clears every owner')
})

test('imperative style writes/removals and later Vue patches share one current-state diff', () => {
  const shell = createShell()
  const el = shell.nodeOps.createElement('div')
  const previous = { width: '10px', pointerEvents: 'none' }
  shell.patchProp(el, 'style', null, previous)
  takeOps(shell)
  el.style.width = '10px'
  assert.deepEqual(takeOps(shell), [], 'imperative write sees the previous Vue value')
  el.style.width = '25px'
  el.style.setProperty('--offset', '4px')
  assert.equal(el.style.removeProperty('pointer-events'), 'none')
  assert.deepEqual(takeOps(shell), [
    styleOp(el, 'width', '25px'), styleOp(el, '--offset', '4px'), styleOp(el, 'pointer-events', '-'),
  ])

  shell.patchProp(el, 'style', previous, previous)
  assert.deepEqual(takeOps(shell), [
    styleOp(el, 'width', '10px'), styleOp(el, 'pointer-events', 'none'),
  ], 'vnode-owned keys compare against live values; unrelated directive keys survive')
  assert.equal(el.style.width, '10px')
  assert.equal(el.style.pointerEvents, 'none')
  assert.equal(el.style.getPropertyValue('--offset'), '4px')
  delete el.style.width
  assert.equal(el.style.width, '')
  assert.deepEqual(takeOps(shell), [styleOp(el, 'width', '-')])
  shell.patchProp(el, 'style', previous, null)
  assert.deepEqual(takeOps(shell), [styleOp(el, '--offset', '-'), styleOp(el, 'pointer-events', '-')])
  assert.equal(el.style.cssText, '')
})

test('style cssText replacement uses declarations, removes old values, and stays readable', () => {
  const shell = createShell()
  const el = shell.nodeOps.createElement('div')
  el.style.width = '10px'
  el.style.pointerEvents = 'none'
  takeOps(shell)
  el.style.cssText = 'height:20px;--AccentTone:blue'
  assert.deepEqual(takeOps(shell), [
    styleOp(el, 'width', '-'), styleOp(el, 'pointer-events', '-'),
    styleOp(el, 'height', '20px'), styleOp(el, '--AccentTone', 'blue'),
  ], 'cssText must never be emitted as a bogus css-text declaration')
  assert.equal(el.style.cssText, 'height:20px;--AccentTone:blue')
  assert.equal(el.getAttribute('style'), el.style.cssText)
  el.style.cssText = 'height:20px;--AccentTone:blue'
  assert.deepEqual(takeOps(shell), [])
  el.style.cssText = ''
  assert.deepEqual(takeOps(shell), [styleOp(el, 'height', '-'), styleOp(el, '--AccentTone', '-')])
  assert.equal(el.style.cssText, '')
})

test('style attribute mutation and Vue style patches share removals and property readback', () => {
  const shell = createShell()
  const el = shell.nodeOps.createElement('div')
  const first = { width: '10px', pointerEvents: 'none' }
  shell.patchProp(el, 'style', null, first)
  takeOps(shell)
  el.removeAttribute('style')
  assert.deepEqual(takeOps(shell), [styleOp(el, 'width', '-'), styleOp(el, 'pointer-events', '-')])
  assert.equal(el.getAttribute('style'), null)
  assert.equal(el.style.cssText, '')
  el.removeAttribute('style')
  assert.deepEqual(takeOps(shell), [])

  el.setAttribute('style', 'height:20px;--AccentTone:red')
  assert.deepEqual(takeOps(shell), [styleOp(el, 'height', '20px'), styleOp(el, '--AccentTone', 'red')])
  assert.equal(el.getAttribute('style'), el.style.cssText)
  assert.equal(el.style.height, '20px')
  shell.patchProp(el, 'style', first, { width: '30px' })
  assert.deepEqual(takeOps(shell), [styleOp(el, 'width', '30px')], 'object patches preserve external attribute-owned keys absent from the previous vnode')
  assert.equal(el.getAttribute('style'), 'height:20px;--AccentTone:red;width:30px')
  shell.patchProp(el, 'style', { width: '30px' }, null)
  assert.deepEqual(takeOps(shell), [styleOp(el, 'height', '-'), styleOp(el, '--AccentTone', '-'), styleOp(el, 'width', '-')])
  assert.equal(el.hasAttribute('style'), false)
})

test('static style declarations remain visible to later Vue and imperative removals', () => {
  const shell = createShell()
  const root = shell.makeRoot('body')
  const [el] = shell.nodeOps.insertStaticContent(
    '<div class="initial" style="width:10px;pointer-events:none"></div>', root, null,
  )
  takeOps(shell)
  assert.equal(el.style.width, '10px')
  assert.equal(el.classList.contains('initial'), true)
  shell.patchProp(el, 'style', null, {})
  assert.deepEqual(takeOps(shell), [], 'an empty object does not own static styles it never declared')
  assert.equal(el.style.cssText, 'width:10px;pointer-events:none')
  shell.patchProp(el, 'style', {}, '')
  assert.deepEqual(takeOps(shell), [styleOp(el, 'width', '-'), styleOp(el, 'pointer-events', '-')], 'explicit cssText replacement clears static styles')
  assert.equal(el.style.cssText, '')
})

test('property and class mutations remain consistent across Vue, attributes and classList', () => {
  const shell = createShell()
  const el = shell.nodeOps.createElement('div')
  takeOps(shell)
  shell.patchProp(el, 'title', null, 'first')
  assert.equal(el.getAttribute('title'), 'first')
  assert.deepEqual(takeOps(shell), [propOp(el, 'title', 'first')])
  el.removeAttribute('title')
  assert.equal(el.getAttribute('title'), null)
  assert.deepEqual(takeOps(shell), [propOp(el, 'title', '-')])
  el.setAttribute('title', 'second')
  takeOps(shell)
  shell.patchProp(el, 'title', 'second', null)
  assert.equal(el.hasAttribute('title'), false)
  assert.deepEqual(takeOps(shell), [propOp(el, 'title', '-')])

  shell.patchProp(el, 'class', null, 'first stable')
  assert.equal(el.getAttribute('class'), 'first stable')
  assert.equal(el.__className, 'first stable')
  assert.equal(el.classList.contains('first'), true)
  takeOps(shell)
  el.removeAttribute('class')
  assert.equal(el.__className, '')
  assert.equal(el.classList.contains('first'), false)
  assert.deepEqual(takeOps(shell), [propOp(el, 'class', '-')])
  el.setAttribute('class', 'base')
  takeOps(shell)
  el.classList.add('highlight')
  assert.equal(el.__className, 'base highlight')
  assert.equal(el.getAttribute('class'), 'base highlight')
  assert.deepEqual(takeOps(shell), [propOp(el, 'class', 'base highlight')])
  el.classList.add('highlight')
  assert.deepEqual(takeOps(shell), [], 'same class token does not emit again')
  assert.equal(el.classList.toggle('base', false), false)
  assert.equal(el.__className, 'highlight')
  assert.deepEqual(takeOps(shell), [propOp(el, 'class', 'highlight')])
  shell.patchProp(el, 'class', 'first stable', null)
  assert.equal(el.hasAttribute('class'), false)
  assert.equal(el.__className, '')
  assert.equal(el.classList.contains('highlight'), false)
  assert.deepEqual(takeOps(shell), [propOp(el, 'class', '-')])
})

function assertChildren(shell, parent, expected) {
  assert.deepEqual(parent.__children.map((child) => child.__id), expected.map((child) => child.__id))
  assert.equal(new Set(parent.__children).size, expected.length, 'no child may occur twice')
  for (let i = 0; i < expected.length; i++) {
    const child = expected[i]
    assert.equal(child.parentNode, parent)
    assert.equal(shell.nodeOps.parentNode(child), parent)
    assert.equal(child.nextSibling, expected[i + 1] || null)
    assert.equal(shell.nodeOps.nextSibling(child), expected[i + 1] || null)
    assert.equal(child.nextElementSibling, expected.slice(i + 1).find((node) => node.nodeType === 1) || null)
  }
}

function moveOps(child, parent, anchor = null) {
  // Tree::apply(Insert) does not detach. A move must emit remove then insert in
  // the same batch so native replay/sweep and the fake DOM retain the same tree.
  return [
    ['r', String(child.__id)],
    ['i', String(child.__id), String(parent.__id), anchor ? String(anchor.__id) : '-'],
  ]
}

test('real Vue runtime-core keyed reorder moves existing nodes instead of duplicating them', async () => {
  const shell = createShell()
  const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })
  const keys = ref(['a', 'b'])
  const app = renderer.createApp({
    setup: () => () => h('ul', keys.value.map((key) => h('li', { key }, key))),
  })
  app.config.errorHandler = shell.onError
  app.config.warnHandler = shell.onWarn
  const root = shell.makeRoot('body')
  app.mount(root)
  const list = root.__children[0]
  const [a, b] = list.__children
  assertChildren(shell, list, [a, b])
  takeOps(shell)
  try {
    keys.value = ['b', 'a']
    await nextTick()
    assert.deepEqual(list.__children.map((child) => child.textContent), ['b', 'a'])
    assertChildren(shell, list, [b, a])
    assert.deepEqual(takeOps(shell), moveOps(b, list, a))
    assert.deepEqual(shell.errs, { error: '', warn: '' })

    keys.value = ['a', 'b']
    await nextTick()
    assertChildren(shell, list, [a, b])
    assert.deepEqual(takeOps(shell), moveOps(a, list, b))
    keys.value = ['b', 'a', 'c']
    await nextTick()
    const c = list.__children[2]
    assert.equal(c.textContent, 'c')
    assertChildren(shell, list, [b, a, c])
    keys.value = ['c', 'b']
    await nextTick()
    assertChildren(shell, list, [c, b])
    assert.equal(a.parentNode, null)
    assert.deepEqual(shell.errs, { error: '', warn: '' })
  } finally {
    app.unmount()
  }
  assertChildren(shell, root, [])
})

test('nodeOps move detaches before calculating same-parent anchors and cross-parent order', () => {
  const shell = createShell()
  const { nodeOps } = shell
  const root = shell.makeRoot('body')
  const left = nodeOps.createElement('div')
  const right = nodeOps.createElement('div')
  nodeOps.insert(left, root)
  nodeOps.insert(right, root)
  const a = nodeOps.createElement('a')
  const text = nodeOps.createText('anchor')
  const b = nodeOps.createElement('b')
  const comment = nodeOps.createComment('anchor')
  const c = nodeOps.createElement('c')
  for (const node of [a, text, b, comment, c]) nodeOps.insert(node, left)
  takeOps(shell)

  nodeOps.insert(a, left, c)
  assertChildren(shell, left, [text, b, comment, a, c])
  assert.deepEqual(takeOps(shell), moveOps(a, left, c))
  nodeOps.insert(c, left, text)
  assertChildren(shell, left, [c, text, b, comment, a])
  assert.deepEqual(takeOps(shell), moveOps(c, left, text))
  nodeOps.insert(c, left)
  assertChildren(shell, left, [text, b, comment, a, c])
  assert.deepEqual(takeOps(shell), moveOps(c, left))
  nodeOps.insert(b, right)
  assertChildren(shell, left, [text, comment, a, c])
  assertChildren(shell, right, [b])
  assert.deepEqual(takeOps(shell), moveOps(b, right))
  assert.equal(left.contains(b), false)
  assert.equal(right.contains(b), true)
  assert.equal(shell.byId.get(b.__id), b, 'moving a node must not remove its registry entry')
})

test('inserting a node before itself is a no-op for element, text and comment anchors', () => {
  const shell = createShell()
  const root = shell.makeRoot('body')
  const nodes = [
    shell.nodeOps.createElement('span'), shell.nodeOps.createText('text'), shell.nodeOps.createComment('comment'),
  ]
  for (const node of nodes) shell.nodeOps.insert(node, root)
  takeOps(shell)
  for (const node of nodes) {
    shell.nodeOps.insert(node, root, node)
    assertChildren(shell, root, nodes)
    assert.deepEqual(takeOps(shell), [], 'insertBefore(node, node) emits neither remove nor insert')
  }
})

test('option moves keep select child and options collections free of duplicates', () => {
  const shell = createShell()
  const select = shell.nodeOps.createElement('select')
  const other = shell.nodeOps.createElement('select')
  const a = shell.nodeOps.createElement('option')
  const b = shell.nodeOps.createElement('option')
  shell.nodeOps.insert(a, select)
  shell.nodeOps.insert(b, select)
  takeOps(shell)
  shell.nodeOps.insert(b, select, a)
  assertChildren(shell, select, [b, a])
  assert.deepEqual(select.options, [b, a])
  assert.deepEqual(takeOps(shell), moveOps(b, select, a))
  shell.nodeOps.insert(a, other)
  assertChildren(shell, select, [b])
  assertChildren(shell, other, [a])
  assert.deepEqual(select.options, [b])
  assert.deepEqual(other.options, [a])
  assert.deepEqual(takeOps(shell), moveOps(a, other))
})

test('static SVG promotion preserves top-level anchors and detaches children from its wrapper', () => {
  const shell = createShell()
  const root = shell.makeRoot('body')
  const anchor = shell.nodeOps.createElement('span')
  shell.nodeOps.insert(anchor, root)
  takeOps(shell)
  const [first, last] = shell.nodeOps.insertStaticContent(
    '<path d="M0 0"></path><g><path d="M1 1"></path></g>', root, anchor, 'svg',
  )
  assert.equal(first.__tag, 'path')
  assert.equal(last.__tag, 'g', 'end anchor is the last top-level node, not its nested leaf')
  assertChildren(shell, root, [first, last, anchor])
  assertChildren(shell, last, [last.__children[0]])
  const wrapper = [...shell.byId.values()].find((node) => node.__tag === 'svg')
  assertChildren(shell, wrapper, [])
  assert.equal(wrapper.parentNode, null)
  const ops = takeOps(shell)
  for (const child of [first, last]) {
    const index = ops.findIndex((op) => op[0] === 'i' && op[1] === String(child.__id) && op[2] === String(root.__id))
    assert.ok(index > 0)
    assert.deepEqual(ops.slice(index - 1, index + 1), moveOps(child, root, anchor))
  }
})

test('static HTML fragment returns direct first and last siblings when the last root contains children', () => {
  const shell = createShell()
  const root = shell.makeRoot('body')
  const anchor = shell.nodeOps.createElement('span')
  shell.nodeOps.insert(anchor, root)
  const [first, last] = shell.nodeOps.insertStaticContent(
    '<i></i><div><b>nested</b></div>', root, anchor,
  )
  assert.equal(first.__tag, 'i')
  assert.equal(last.__tag, 'div')
  assertChildren(shell, root, [first, last, anchor])
})
