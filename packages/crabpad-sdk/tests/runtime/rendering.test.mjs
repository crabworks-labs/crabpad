import { test, describe } from 'node:test'
import assert from 'node:assert/strict'
import { createShell, SEP_F, createTransport, createTap } from '../../vue-native/runtime/ops-core.js'
import { createDomOps, createPatchProp, dispatchDomEvent } from '../../vue-native/runtime/renderer-ops.js'
import { setImmediate as nextTurn } from 'node:timers/promises'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'
import "../../vue-native/runtime/host-shims.js"

const requireUi = createRequire(new URL('../../../../ui/package.json', import.meta.url))
const { build } = requireUi('esbuild')
const { createRenderer, h, nextTick, ref } = requireUi('@vue/runtime-core')

await describe("Renderer contract", async () => {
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
})

await describe("Renderer dispatch", () => {
  /**
   * 假 DOM 事件派发契约（回归锁）：合成事件必须同时叫醒两套监听登记——
   * ① `el.addEventListener`（v-model 的 vModelText 用它注册）
   * ② `patchProp` 的 `onXxx`（模板 `@input`/`@change` 编译成 props，存在 HANDLERS）
   *
   * 回归理由（实测）：只叫醒 ① 时，AppInput 内层 `<input @input="onInput">` 的
   * 模板监听器永远不跑 ⇒ `emit('update:modelValue')` 断链。表现是「能打字、输入框
   * 里有字、但父组件 model 不变」（添加按钮恒灰、保存拿不到值）——字只是宿主
   * FormState 画出来的，不在 v-model 里。
   */

  const SEP_F = '\x1f'
  const fmt = (v) => (typeof v === 'function' || v == null ? '-' : String(v))

  function shell() {
    const ops = []
    const handlers = new Map()
    const dom = createDomOps({ SEP_F, pushOp: (s) => ops.push(s), handlers })
    const patchProp = createPatchProp({ SEP_F, pushOp: (s) => ops.push(s), handlers, fmt })
    return { dom, patchProp }
  }

  test('合成 input 事件同时触发 v-model 监听器与模板 @input', () => {
    const { dom, patchProp } = shell()
    const el = dom.nodeOps.createElement('input')
    const calls = []
    el.addEventListener('input', (e) => calls.push(['listener', e.target === el, e.target.value]))
    patchProp(el, 'onInput', null, (e) => calls.push(['prop', e.target === el, e.target.value]))
    el.value = 'abc'
    el.dispatchEvent({ type: 'input' })
    assert.deepEqual(calls, [
      ['listener', true, 'abc'],
      ['prop', true, 'abc'],
    ])
  })

  test('只有模板 @change 时（无 addEventListener）仍能收到合成 change', () => {
    const { dom, patchProp } = shell()
    const el = dom.nodeOps.createElement('input')
    let seen = ''
    patchProp(el, 'onChange', null, (e) => {
      seen = e.target.value
    })
    el.value = 'x1'
    el.dispatchEvent({ type: 'change' })
    assert.equal(seen, 'x1')
  })

  test('无监听器的元素派发不抛错（textarea 等未被监听的事件）', () => {
    const { dom } = shell()
    const el = dom.nodeOps.createElement('textarea')
    el.dispatchEvent({ type: 'blur' })
    assert.equal(el.defaultPrevented, undefined)
  })
})

await describe("Transport failures", async () => {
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
})

await describe("Affine geometry", async () => {
  const require = createRequire(import.meta.url)
  const { NATIVE_VUE, nativeVuePlugin } = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const result = await build({
    stdin: { contents: `
    import { h, ref, onMounted } from 'vue'
    import { mountNative } from '../packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
    mountNative({ setup() {
      const element=ref()
      onMounted(()=>globalThis.testElement=element.value)
      return ()=>h('div',{ref:element})
    } })
  `, resolveDir: uiRoot },
    bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020',
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
    alias: { vue: NATIVE_VUE }, nodePaths: [join(uiRoot, 'node_modules')], plugins: [nativeVuePlugin], logLevel: 'silent',
  })

  test('ResizeObserver fires for first layout and changed content size, not translation or unchanged frames', () => {
    const context = { console }
    runInNewContext(result.outputFiles[0].text, context, { timeout: 10000 })
    context.VLINE.mount('', '{}')
    try {
      const el = context.testElement, calls = []
      const observer = new context.ResizeObserver(entries => calls.push(entries))
      observer.observe(el)
      const send = (rect, size) => context.VLINE.setRects(JSON.stringify({ w: 640, h: 480,
        rects: { [el.__id]: rect }, sizes: { [el.__id]: size } }))
      const size = [100, 20, 96, 16, 4, 2, 88, 12]
      send([30, 40, 100, 20], size)
      assert.equal(calls.length, 1)
      send([50, 60, 100, 20], size)
      send([50, 60, 100, 20], size)
      assert.equal(calls.length, 1, 'position-only and identical native frames must not reschedule follower sizing')
      send([50, 60, 120, 20], [120, 20, 116, 16, 4, 2, 108, 12])
      assert.equal(calls.length, 2)
      observer.unobserve(el)
      observer.observe(el)
      send([50, 60, 120, 20], [120, 20, 116, 16, 4, 2, 108, 12])
      assert.equal(calls.length, 3, 'a newly observed target receives its initial measurement')
      observer.disconnect()
      send([50, 60, 120, 20], [120, 20, 116, 16, 4, 2, 108, 12])
      assert.equal(calls.length, 3)
    } finally { context.VLINE.unmount() }
  })

  test('unchanged viewport frames do not emit window resize while real viewport changes do', () => {
    const context = { console }
    runInNewContext(result.outputFiles[0].text, context, { timeout: 10000 })
    context.VLINE.mount('', '{}')
    try {
      const calls = []
      context.addEventListener('resize', () => calls.push([context.__vlineViewport.w, context.__vlineViewport.h]))
      for (const [w, h] of [[640, 480], [640, 480], [640, 480], [800, 480], [800, 600]]) {
        context.VLINE.setRects(JSON.stringify({ w, h, rects: {} }))
      }
      assert.deepEqual(calls, [[640, 480], [800, 480], [800, 600]], 'CSS animation frames are not window resize events')
    } finally { context.VLINE.unmount() }
  })

  test('logical window dimensions are published before native geometry and resize callbacks', () => {
    const context = { console }
    runInNewContext(result.outputFiles[0].text, context, { timeout: 10000 })
    context.VLINE.mount('', '{}')
    try {
      const el = context.testElement, calls = []
      const read = () => calls.push([context.window.innerWidth, context.window.innerHeight, el.getBoundingClientRect().width])
      context.addEventListener('resize', read)
      const stop = el.__observeNativeGeometry(read)
      const observer = new context.ResizeObserver(read)
      observer.observe(el)
      context.VLINE.setRects(JSON.stringify({ w: 960, h: 600, rects: { [el.__id]: [30, 40, 100, 20] } }))
      assert.ok(calls.length >= 3, 'geometry, viewport and size observers must all run')
      for (const call of calls) assert.deepEqual(call, [960, 600, 100])
      calls.length = 0
      context.VLINE.setRects(JSON.stringify({ w: 640, h: 360, rects: { [el.__id]: [30, 40, 100, 20] } }))
      assert.deepEqual(calls, [[640, 360, 100]])
      stop()
      observer.disconnect()
    } finally { context.VLINE.unmount() }
  })

  test('native geometry subscriptions use presented position without turning movement into ResizeObserver', () => {
    const context = { console }
    runInNewContext(result.outputFiles[0].text, context, { timeout: 10000 })
    context.VLINE.mount('', '{}')
    try {
      const el = context.testElement, calls = []
      assert.equal(typeof el.__observeNativeGeometry, 'function')
      const stop = el.__observeNativeGeometry(() => calls.push(el.getBoundingClientRect().x))
      const send = x => context.VLINE.setRects(JSON.stringify({ w: 640, h: 480,
        rects: { [el.__id]: [x, 20, 100, 40] }, frames: { [el.__id]: { transitions: [], animations: [], box: [0, 0, 100, 40] } } }))
      send(10); send(10); send(30); send(30)
      assert.deepEqual(calls, [10, 30], 'presented rect, not unchanged flow-box data, drives follower geometry')
      stop()
      send(50)
      assert.deepEqual(calls, [10, 30])
    } finally { context.VLINE.unmount() }
  })

  test('starter geometry keeps transformed DOMRect separate from layout dimensions and ResizeObserver', () => {
    const context = { console }
    runInNewContext(result.outputFiles[0].text, context, { timeout: 10000 })
    context.VLINE.mount('', '{}')
    try {
      const el = context.testElement
      assert.ok(el)
      const entries = []
      const observer = new context.ResizeObserver(values => entries.push(values[0]))
      observer.observe(el)
      const send = (rect, sizes) => context.VLINE.setRects(JSON.stringify({ w: 640, h: 480,
        rects: { [el.__id]: rect }, sizes: { [el.__id]: sizes } }))
      send([30, 40, 20, 100], [100, 20, 96, 16, 4, 2, 88, 12])
      assert.equal(el.getBoundingClientRect().width, 20)
      assert.equal(el.getBoundingClientRect().height, 100)
      assert.deepEqual([el.offsetWidth, el.offsetHeight, el.clientWidth, el.clientHeight], [100, 20, 96, 16])
      const observed = entries.at(-1).contentRect
      assert.deepEqual([observed.x, observed.y, observed.width, observed.height], [4, 2, 88, 12])
      send([30, 40, 20, 100], [120, 25, 116, 21, 4, 2, 108, 17])
      assert.equal(el.offsetWidth, 120, 'changed layout must publish even when world bounds are unchanged')
      assert.equal(entries.at(-1).contentRect.width, 108)
      send([30, 40, 20, 100], ['bad'])
      assert.equal(el.offsetWidth, 20, 'malformed optional dimensions fall back rather than leave stale data')
      observer.disconnect()
    } finally { context.VLINE.unmount() }
  })
})

await describe("Follower geometry", async () => {
  const require = createRequire(import.meta.url)
  const { NATIVE_VUE, CSSR_NATIVE, nativeVuePlugin } = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const result = await build({
    stdin: { contents: `
    import '../packages/crabpad-sdk/vue-native/runtime/host-shims.js'
    import { h, ref, nextTick } from 'vue'
    import { VBinder, VTarget, VFollower } from 'vueuc'
    import { mountNative } from '../packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
    mountNative({ setup() {
      const shown = ref(true), generation = ref(0)
      globalThis.testControls = {
        flush: () => nextTick(),
        show: value => { shown.value = value; return nextTick() },
        replace: () => { generation.value++; return nextTick() },
      }
      return () => h(VBinder, null, { default: () => [
        h(VTarget, null, { default: () => h('button', {
          key: generation.value, ref: el => { if (el) globalThis.testTarget = el }
        }, 'Anchor') }),
        h(VFollower, { ref: instance => { if (instance) globalThis.testFollower = instance },
          show: shown.value, placement: 'bottom-start', teleportDisabled: true, flip: false, zindexable: false },
          { default: () => h('div', null, 'Popup') }),
      ] })
    } })
  `, resolveDir: uiRoot },
    bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020',
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
    alias: { vue: NATIVE_VUE, '@css-render/vue3-ssr': CSSR_NATIVE },
    nodePaths: [join(uiRoot, 'node_modules')], plugins: [nativeVuePlugin], logLevel: 'silent',
  })

  async function context() {
    const errors = []
    const vm = { console: { log() {}, warn(...values) { errors.push(values.join(' ')) },
      error(...values) { errors.push(values.join(' ')) } } }
    runInNewContext(result.outputFiles[0].text, vm, { timeout: 10000 })
    vm.VLINE.mount('', '{}')
    await vm.testControls.flush()
    assert.equal(JSON.parse(vm.VLINE.diag()).error, '')
    assert.deepEqual(errors, [])
    return vm
  }

  function send(vm, x = 50, offsetX = 0) {
    const target = vm.testTarget, follower = vm.testFollower.followerRef, offset = vm.testFollower.offsetContainerRef
    assert.ok(target && follower && offset, 'real VBinder/VTarget/VFollower DOM must be mounted')
    vm.VLINE.setRects(JSON.stringify({ w: 640, h: 480, rects: {
      1: [0, 0, 640, 480], [target.__id]: [x, 60, 100, 20],
      [offset.__id]: [offsetX, 0, 640, 0], [follower.__id]: [0, 0, 40, 20],
    } }))
    return follower
  }

  function translation(el) {
    const match = /^translateX\(([-\d.]+)px\) translateY\(([-\d.]+)px\)/.exec(el.style.transform)
    assert.ok(match, `expected an actual Follower transform, got ${el.style.transform}`)
    return match.slice(1).map(Number)
  }

  test('real vueuc Follower tracks target and offset-container movement without repeated window resize or RO', async () => {
    const vm = await context()
    let observer
    try {
      const resizes = [], sizes = []
      vm.addEventListener('resize', () => resizes.push(1))
      observer = new vm.ResizeObserver(entries => sizes.push(entries[0].contentRect.width))
      observer.observe(vm.testTarget)
      const follower = send(vm)
      const initial = translation(follower)
      vm.VLINE.take()
      send(vm, 90)
      assert.deepEqual(translation(follower), [initial[0] + 40, initial[1]], 'presented target displacement must reach the real component')
      vm.VLINE.take()
      send(vm, 90, 20)
      assert.deepEqual(translation(follower), [initial[0] + 20, initial[1]], 'offset-container displacement must also reach the real component')
      vm.VLINE.take()
      for (let i = 0; i < 8; i++) {
        send(vm, 90, 20)
        assert.equal(vm.VLINE.take(), '', `stable presented frame ${i} must not manufacture new layout ops`)
      }
      assert.equal(resizes.length, 1)
      assert.deepEqual(sizes, [100])
      assert.equal(JSON.parse(vm.VLINE.diag()).error, '')
    } finally { observer?.disconnect(); vm.VLINE.unmount() }
  })

  test('real Follower releases subscriptions when hidden, changes target ownership and cleans up on unmount', async () => {
    const vm = await context()
    try {
      send(vm)
      const old = vm.testTarget
      assert.ok(old.__nativeGeometryObservers?.size > 0, 'active follower owns target geometry')
      await vm.testControls.show(false)
      assert.equal(old.__nativeGeometryObservers.size, 0)
      await vm.testControls.show(true)
      send(vm)
      assert.ok(old.__nativeGeometryObservers.size > 0)
      await vm.testControls.replace()
      const next = vm.testTarget
      assert.notEqual(next, old)
      assert.equal(old.__nativeGeometryObservers.size, 0, 'changed ref releases old target')
      send(vm, 110)
      assert.ok(next.__nativeGeometryObservers.size > 0)
      const offset = vm.testFollower.offsetContainerRef
      assert.ok(offset.__nativeGeometryObservers.size > 0)
      vm.VLINE.unmount()
      assert.equal(next.__nativeGeometryObservers.size, 0)
      assert.equal(offset.__nativeGeometryObservers.size, 0)
      assert.equal(vm.VLINE.timerWaitMs(), '-1')
    } finally { vm.VLINE.unmount() }
  })
})

await describe("Geometry feedback", async () => {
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
})

await describe("Scroll feedback", async () => {
  const require = createRequire(import.meta.url)
  const plugins = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const built = await build({
    stdin: { contents: `
    import { h } from 'vue'
    import { mountNative } from '../packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
    globalThis.seen = []
    mountNative({ render: () => h('section', { onScroll: () => seen.push('bubbled') }, [
      h('div', { ref: el => { globalThis.scroller = el }, onScroll: e => {
        seen.push({ left:e.target.scrollLeft, top:e.target.scrollTop, width:e.target.scrollWidth,
          height:e.target.scrollHeight, bubbles:e.bubbles, cancelable:e.cancelable }); e.preventDefault()
      } }, [h('span', 'Long content')]),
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
  function feedback(f, scroll) {
    return f.VLINE.setRects(JSON.stringify({ w:400, h:300, rects:{ [f.scroller.__id]:[20,30,120,80] },
      sizes:{ [f.scroller.__id]:[120,80,120,80,0,0,120,80] }, scrolls:{ [f.scroller.__id]:scroll } }))
  }
  function requests(f) {
    return f.VLINE.take().split('\x1e').filter(op => op.includes('__scrollRequest'))
      .map(op => JSON.parse(op.split('\x1f')[3]))
  }

  test('scroll feedback uses host content extents and updates offsets before one non-bubbling notification', () => {
    const f = fixture()
    feedback(f, [0,40,280,500])
    assert.equal(f.scroller.scrollTop, 40)
    assert.equal(f.scroller.scrollHeight, 500)
    assert.equal(f.scroller.scrollWidth, 280)
    assert.deepEqual(Array.from(f.seen, value => ({ ...value })), [{ left:0, top:40, width:280, height:500, bubbles:false, cancelable:false }])
    feedback(f, [0,40,280,500])
    assert.equal(f.seen.length, 1, 'an unchanged frame must not emit another scroll event')
    assert.equal(requests(f).length, 0, 'host feedback cannot become a scroll request loop')
  })

  test('scroll setters merge pending axes but readable offsets remain host-confirmed', () => {
    const f = fixture()
    feedback(f, [10,20,280,500])
    f.VLINE.take()
    f.scroller.scrollTop = 100
    f.scroller.scrollLeft = 30
    assert.equal(f.scroller.scrollTop, 20, 'JS cannot claim the host already scrolled')
    assert.deepEqual(requests(f), [{ top:100 }, { top:100, left:30 }])
    feedback(f, [30,100,280,500])
    assert.equal(f.scroller.scrollTop, 100)
    assert.equal(f.scroller.scrollLeft, 30)
    assert.equal(requests(f).length, 0)
  })

  test('scrollTo and scrollBy compose pending requests without fabricating geometry or dropping an omitted axis', () => {
    const f = fixture()
    feedback(f, [10,20,280,500])
    f.VLINE.take()
    f.scroller.scrollTo({ top:100, behavior:'auto' })
    f.scroller.scrollBy({ top:25 })
    f.scroller.scrollBy(5, -10)
    assert.deepEqual(requests(f), [{ top:100 }, { top:125 }, { top:115, left:15 }])
    assert.equal(f.scroller.scrollTop, 20)
    assert.throws(() => f.scroller.scrollTo({ top:0, behavior:'smooth' }), /smooth scrolling is not supported/)
    assert.throws(() => f.scroller.scrollTo({ top:Infinity }), /finite scroll offset/)
  })

  test('scroll sizes remain read-only and invalid host payload cannot partially change offsets', () => {
    const f = fixture()
    feedback(f, [10,20,280,500])
    assert.throws(() => { f.scroller.scrollHeight = 1 }, TypeError)
    assert.throws(() => feedback(f, [30,-1,280,500]), /Invalid scroll-state payload/)
    assert.equal(f.scroller.scrollLeft, 10)
    assert.equal(f.scroller.scrollTop, 20)
  })

  test('detached scroll nodes ignore late frame callbacks and cannot retain scrolling requests', () => {
    const f = fixture(), el = f.scroller
    f.VLINE.unmount()
    f.VLINE.take()
    f.VLINE.setRects(JSON.stringify({ w:400, h:300, scrolls:{ [el.__id]:[0,80,280,500] } }))
    assert.equal(f.seen.length, 0)
    el.scrollTop = 30
    assert.equal(requests(f).length, 0)
  })
})

await describe("Native subtree and control state", async () => {
  test('replacing Vue innerHTML and unmounting releases only the discarded subtrees at batch end', async () => {
    const shell = createShell(), root = shell.makeRoot('ROOT'), value = ref('A')
    const vue = createRenderer({ ...shell.nodeOps, patchProp: shell.patchProp })
    const app = vue.createApp({ render: () => h('div', { innerHTML: `<p><strong>${value.value}</strong></p>` }) })
    app.mount(root)
    shell.take()
    const box = root.__children[0], tap = createTap(shell)
    for (let i = 0; i < 32; i++) {
      const old = box.__children[0].__children[0]
      shell.patchProp(old, 'onClick', null, () => assert.fail('retired listener was called'))
      value.value = i % 2 ? 'A' : 'B'
      await nextTick()
      shell.take()
      assert.equal(shell.byId.size, 4, `round ${i + 1}: host scans root/box/p/strong, not past previews`)
      assert.equal(shell.byId.has(old.__id), false)
      assert.equal(shell.HANDLERS.has(old.__id), false)
      assert.equal(tap(old.__id, '{"type":"click"}'), 0)
    }
    app.unmount()
    shell.take()
    assert.deepEqual([...shell.byId.keys()], [root.__id])
  })

  test('a subtree moved before take keeps its id, children and original handlers', () => {
    const shell = createShell(), root = shell.makeRoot('ROOT'), ops = shell.nodeOps
    const subtree = ops.createElement('div'), child = ops.createElement('b')
    ops.insert(child, subtree); ops.insert(subtree, root)
    let hits = 0
    shell.patchProp(child, 'onClick', null, () => hits++)
    shell.take()
    ops.remove(subtree); ops.insert(subtree, root)
    shell.take()
    assert.equal(shell.byId.get(child.__id), child)
    assert.equal(createTap(shell)(child.__id, '{"type":"click"}'), 1)
    assert.equal(hits, 1)
  })

  test('control click publishes live checked values, including peers and rollback, not new checked attributes', () => {
    const shell = createShell(), root = shell.makeRoot('ROOT')
    shell.nodeOps.insertStaticContent('<input type="radio" name="a" checked><input type="radio" name="a"><input type="checkbox">', root)
    const [first, second, box] = root.__children
    const current = new Map(), counts = []
    const frame = () => {
      for (const op of shell.take().split('\x1e')) {
        const [kind, id, key, value] = op.split(SEP_F)
        if (kind === 'p' && key === '__checked') current.set(Number(id), value)
      }
      return root.__children.map(n => current.get(n.__id))
    }
    for (const input of root.__children) input.addEventListener('change', () => counts.push(input.__id))
    const click = input => createTap(shell)(input.__id, '{"type":"click","button":0}')
    assert.equal(first.checked, true, 'bare checked in an ordinary static input sets its initial state')
    frame()
    click(second)
    assert.deepEqual(frame().slice(0, 2), ['false', 'true'])
    assert.equal(first.hasAttribute('checked'), true)
    assert.equal(second.hasAttribute('checked'), false)
    first.addEventListener('click', e => e.preventDefault(), { once: true })
    click(first)
    assert.deepEqual(frame().slice(0, 2), ['false', 'true'], 'a canceled click restores both live states')
    click(box)
    assert.equal(frame()[2], 'true')
    click(box)
    assert.equal(frame()[2], 'false')
    assert.deepEqual(counts, [second.__id, box.__id, box.__id])
  })
})
