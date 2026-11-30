import { test, describe } from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'
import { createShell, createTap } from '../../vue-native/runtime/ops-core.js'

const requireUi = createRequire(new URL('../../../../ui/package.json', import.meta.url))
const { build } = requireUi('esbuild')

await describe("Author controls", async () => {
  const require = createRequire(import.meta.url)
  const plugins = require('../helpers/native-ui-compiler.cjs')
  const root = join(dirname(fileURLToPath(import.meta.url)), '../../../..')
  const built = await build({
    absWorkingDir: root,
    stdin: { resolveDir: root, contents: `
    import { createRenderer, h, nextTick } from 'vue'
    import { createShell, createTap } from './packages/crabpad-sdk/vue-native/runtime/ops-core.js'
    import { installPreviewTimers } from './packages/crabpad-sdk/vue-native/runtime/host-shims.js'
    import Author from './packages/crabpad-sdk/tests/fixtures/controls.vue'
    export function mount(dark) {
      const shell = createShell(), timers = installPreviewTimers(shell.onError)
      const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })
      const app = renderer.createApp({ render: () => h(Author, { dark }) })
      app.config.errorHandler = shell.onError
      const root = shell.makeRoot('ROOT')
      app.mount(root)
      return { shell, root, tap: createTap(shell), nextTick, app, timers }
    }
  ` },
    bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020',
    conditions: ['require', 'default'], mainFields: ['module', 'main'], minify: true, metafile: true,
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    alias: { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE },
    nodePaths: [join(root, 'ui/node_modules')],
    plugins: [plugins.nativeVuePlugin, plugins.naiveEsmPlugin, plugins.createVueSfcPlugin()], logLevel: 'silent',
  })
  assert.equal(Object.keys(built.metafile.inputs).some(file => /@vue[\\/]runtime-dom|editor-shim|stores[\\/]documents/.test(file)), false)

  function fixture(dark = false) {
    const module = { exports: {} }, sandbox = { module, exports: module.exports }
    runInNewContext(built.outputFiles[0].text, sandbox, { timeout: 10000 })
    const f = module.exports.mount(dark)
    f.dispose = () => { f.app.unmount(); f.timers.dispose() }
    return f
  }
  function nodes(root) { return [root, ...(root.__children || []).flatMap(nodes)] }
  function probe(f, name) {
    const node = nodes(f.root).find(node => node.getAttribute?.('data-probe') === name)
    assert.ok(node, `missing author probe ${name}`)
    return node
  }
  const classes = node => String(node.__className || '').split(/\s+/)
  const text = node => (node.nodeType === 3 ? node.__text || '' : node.textContent || '') + (node.__children || []).map(text).join('')
  async function click(f, node) {
    f.tap(node.__id, JSON.stringify({ type: 'click', x: 10, y: 10 }))
    await f.nextTick()
    assert.equal(f.shell.errs.error, '')
  }

  test('controls author injects actual Naive light and dark tokens, not only a page class', () => {
    for (const dark of [false, true]) {
      const f = fixture(dark)
      try {
        const card = nodes(f.root).find(node => classes(node).includes('n-card'))
        assert.equal(card.style.getPropertyValue('--n-color'), dark ? 'rgb(24, 24, 28)' : '#fff')
        assert.equal(probe(f, 'check').style.getPropertyValue('--n-color-checked'), dark ? '#63e2b7' : '#18a058')
      } finally { f.dispose() }
    }
  })

  test('same author button handler increments on plain and primary but not disabled or loading', async () => {
    const f = fixture()
    try {
      await click(f, probe(f, 'counter'))
      assert.equal(text(probe(f, 'counter')), 'plain 1')
      await click(f, probe(f, 'primary'))
      assert.equal(text(probe(f, 'counter')), 'plain 2')
      for (const name of ['disabled', 'loading']) {
        await click(f, probe(f, name))
        assert.equal(text(probe(f, 'counter')), 'plain 2', `${name} must not invoke the shared author handler`)
      }
      await click(f, probe(f, 'stop-loading'))
      assert.equal(classes(probe(f, 'loading')).includes('n-button--loading'), false)
    } finally { f.dispose() }
  })

  test('real radio caption uses label activation to update the group without author click handlers', async () => {
    const f = fixture()
    try {
      const alpha = probe(f, 'radio-alpha'), beta = probe(f, 'radio-beta')
      assert.equal((beta.__listeners.click || []).length, 0, 'no author label click workaround')
      const caption = nodes(beta).find(node => classes(node).includes('n-radio__label'))
      await click(f, caption)
      assert.equal(classes(alpha).includes('n-radio--checked'), false)
      assert.equal(classes(beta).includes('n-radio--checked'), true)
      const input = nodes(beta).find(node => node.__tag === 'input')
      assert.equal(input.checked, true)
      const dot = nodes(beta).find(node => classes(node).includes('n-radio__dot'))
      const decoration = nodes(dot).find(node => classes(node).includes('n-radio__dot-inner'))
      assert.ok(decoration, 'native builds materialize the upstream before decoration, not a render-time class hack')
      assert.equal(decoration.getAttribute('aria-hidden'), 'true')
      assert.equal((decoration.__listeners.click || []).length, 0, 'decorative dot adds no activation handler')
    } finally { f.dispose() }
  })

  test('tag close removes only its keyed owner and checkbox and switch retain disabled states', async () => {
    const f = fixture()
    try {
      const one = probe(f, 'tag-One'), two = probe(f, 'tag-Two')
      const close = nodes(one).find(node => classes(node).includes('n-tag__close'))
      await click(f, close)
      assert.equal(nodes(f.root).includes(one), false)
      assert.equal(probe(f, 'tag-Two'), two, 'the remaining keyed tag keeps identity')
      await click(f, probe(f, 'check'))
      assert.equal(classes(probe(f, 'check')).includes('n-checkbox--checked'), true)
      await click(f, probe(f, 'check-disabled'))
      assert.equal(classes(probe(f, 'check-disabled')).includes('n-checkbox--checked'), true)
      await click(f, probe(f, 'switch'))
      assert.equal(classes(probe(f, 'switch')).includes('n-switch--active'), true)
      await click(f, probe(f, 'switch-disabled'))
      assert.equal(classes(probe(f, 'switch-disabled')).includes('n-switch--active'), true)
    } finally { f.dispose() }
  })
})

await describe("Activation", () => {
  function fixture() {
    const shell = createShell()
    const root = shell.makeRoot('ROOT')
    const element = (tag, parent = root, props = {}) => {
      const node = shell.nodeOps.createElement(tag)
      for (const [key, value] of Object.entries(props)) shell.patchProp(node, key, null, value)
      shell.nodeOps.insert(node, parent)
      return node
    }
    const label = element('label')
    const input = element('input', label, { type: 'radio', name: 'choice', value: 'beta' })
    const caption = element('span', label)
    const alpha = element('input', root, { type: 'radio', name: 'choice', checked: true })
    const other = element('input', root, { type: 'radio', name: 'other', checked: true })
    shell.take()
    return { shell, root, element, label, input, caption, alpha, other, tap: createTap(shell) }
  }

  const click = { type: 'click', bubbles: true, cancelable: true, button: 0, clientX: 37, clientY: 41 }

  test('checkable and range inputs have no text selection while text types retain it', () => {
    const f = fixture()
    for (const type of ['radio', 'checkbox', 'range', 'button', 'file', 'hidden']) {
      f.shell.patchProp(f.input, 'type', null, type)
      if (type === 'file') {
        assert.throws(() => { f.input.value = 'control value' }, { name: 'InvalidStateError' }, 'file values cannot be assigned a path')
        f.input.value = ''
        assert.equal(f.input.value, '')
      } else f.input.value = 'control value'
      f.shell.take()
      assert.equal(f.input.selectionStart, null, `${type} is not a text-selection input`)
      assert.equal(f.input.selectionEnd, null, `${type} is not a text-selection input`)
      f.input.setSelectionRange(1, 3)
      assert.doesNotMatch(f.shell.take(), /__selectionRequest/, `${type} must not request text selection`)
    }
    for (const type of ['text', 'search', 'password', 'tel', 'url']) {
      f.shell.patchProp(f.input, 'type', null, type)
      f.input.setSelectionRange(1, 3, 'backward')
      assert.equal(f.input.selectionStart, 1)
      assert.equal(f.input.selectionEnd, 3)
      assert.equal(f.input.selectionDirection, 'backward')
      assert.match(f.shell.take(), /__selectionRequest/, `${type} retains its selection request`)
    }
  })

  test('label caption click forwards one input click and change with radio-group exclusivity', () => {
    const f = fixture(), seen = []
    f.label.addEventListener('click', event => seen.push(`label:${event.target === f.input ? 'input' : 'caption'}`))
    f.input.addEventListener('click', event => {
      assert.equal(event.target, f.input)
      assert.equal(event.clientX, 37)
      assert.equal(event.clientY, 41)
      assert.equal(f.input.checked, true, 'click listeners see legacy pre-activation state')
      assert.equal(f.alpha.checked, false)
      seen.push('input-click')
    })
    for (const type of ['input', 'change']) f.input.addEventListener(type, event => {
      assert.equal(event.bubbles, true)
      assert.equal(event.cancelable, false)
      assert.equal(event.target, f.input)
      seen.push(type)
    })
    f.caption.dispatchEvent({ ...click })
    assert.deepEqual(seen, ['label:caption', 'input-click', 'label:input', 'input', 'change'])
    assert.equal(f.input.checked, true)
    assert.equal(f.alpha.checked, false)
    assert.equal(f.other.checked, true, 'a different name is not part of the group')
    seen.length = 0
    f.input.dispatchEvent({ ...click })
    assert.deepEqual(seen, ['input-click', 'label:input'], 'already checked radios do not emit a second change')
  })

  test('label preventDefault vetoes forwarding but stopPropagation does not', () => {
    for (const cancel of [true, false]) {
      const f = fixture()
      f.caption.addEventListener('click', event => cancel ? event.preventDefault() : event.stopPropagation())
      let changed = 0
      f.input.addEventListener('change', () => changed++)
      const event = { ...click }
      f.caption.dispatchEvent(event)
      assert.equal(changed, cancel ? 0 : 1)
      assert.equal(f.input.checked, !cancel)
      assert.equal(f.alpha.checked, cancel)
    }
  })

  test('canceled input click restores both radio and peer state without input or change', () => {
    const f = fixture(), seen = []
    f.input.addEventListener('click', event => { seen.push(f.input.checked); event.preventDefault() })
    f.input.addEventListener('input', () => assert.fail('canceled activation cannot emit input'))
    f.input.addEventListener('change', () => assert.fail('canceled activation cannot emit change'))
    f.caption.dispatchEvent({ ...click })
    assert.deepEqual(seen, [true])
    assert.equal(f.input.checked, false)
    assert.equal(f.alpha.checked, true)
  })

  test('checkbox pre-activation clears indeterminate and canceled activation restores it', () => {
    const f = fixture()
    f.shell.patchProp(f.input, 'type', 'radio', 'checkbox')
    f.input.indeterminate = true
    let changed = 0
    f.input.addEventListener('change', () => changed++)
    f.input.addEventListener('click', event => {
      assert.equal(f.input.checked, true)
      assert.equal(f.input.indeterminate, false)
      event.preventDefault()
    }, { once: true })
    f.caption.dispatchEvent({ ...click })
    assert.equal(f.input.checked, false)
    assert.equal(f.input.indeterminate, true)
    assert.equal(changed, 0)
    f.caption.dispatchEvent({ ...click })
    assert.equal(f.input.checked, true)
    assert.equal(f.input.indeterminate, false)
    assert.equal(changed, 1)
    f.caption.dispatchEvent({ ...click })
    assert.equal(f.input.checked, false)
    assert.equal(changed, 2)
  })

  test('label for resolves its first associated control and interactive descendants do not forward', () => {
    const f = fixture()
    const target = f.element('input', f.root, { id: 'external', type: 'checkbox' })
    f.shell.patchProp(f.label, 'for', null, 'external')
    f.caption.dispatchEvent({ ...click })
    assert.equal(target.checked, true)
    assert.equal(f.input.checked, false, 'explicit for wins over an implicit child')
    const button = f.element('button', f.label)
    const inside = f.element('span', button)
    inside.dispatchEvent({ ...click })
    assert.equal(target.checked, true, 'nested interactive content cannot activate the label control')
    f.shell.patchProp(f.label, 'for', 'external', 'missing')
    f.caption.dispatchEvent({ ...click })
    assert.equal(f.input.checked, false, 'invalid explicit for cannot fall back to an implicit control')
  })

  test('disabled and nonprimary clicks cannot activate checkable controls', () => {
    const f = fixture()
    f.shell.patchProp(f.input, 'disabled', null, true)
    let changed = 0
    f.input.addEventListener('change', () => changed++)
    f.caption.dispatchEvent({ ...click })
    assert.equal(f.input.checked, false)
    f.shell.patchProp(f.input, 'disabled', true, false)
    f.caption.dispatchEvent({ ...click, button: 2 })
    f.caption.dispatchEvent({ type: 'mousedown', bubbles: true, cancelable: true, button: 0 })
    assert.equal(changed, 0)
    assert.equal(f.input.checked, false)
  })

  test('radio group is bounded by root and form owner, not just matching name', () => {
    const f = fixture()
    const form = f.element('form', f.root, { id: 'form-one' })
    const separate = f.element('input', form, { type: 'radio', name: 'choice', checked: true })
    const external = f.element('input', f.root, { type: 'radio', name: 'choice', form: 'form-one', checked: true })
    f.caption.dispatchEvent({ ...click })
    assert.equal(f.alpha.checked, false)
    assert.equal(separate.checked, true)
    assert.equal(external.checked, true)
    separate.dispatchEvent({ ...click })
    assert.equal(external.checked, true, 'already checked radio is not a fresh activation')
    f.shell.patchProp(separate, 'checked', true, false)
    separate.dispatchEvent({ ...click })
    assert.equal(external.checked, false, 'external form attribute joins the matching form group')
    assert.equal(f.input.checked, true, 'another form owner remains untouched')
  })

  test('tap follows the same default activation path and direct control clicks never recurse through label', () => {
    const f = fixture(), calls = []
    f.input.addEventListener('click', () => calls.push('click'))
    f.input.addEventListener('change', () => calls.push('change'))
    f.tap(f.caption.__id, JSON.stringify({ type: 'click', x: 37, y: 41 }))
    assert.deepEqual(calls, ['click', 'change'])
    f.tap(f.input.__id, JSON.stringify({ type: 'click', x: 37, y: 41 }))
    assert.deepEqual(calls, ['click', 'change', 'click'])
  })
})

await describe("Modal focus", async () => {
  const require=createRequire(import.meta.url)
  const plugins=require('../helpers/native-ui-compiler.cjs')
  const uiRoot=join(dirname(fileURLToPath(import.meta.url)),'../../../../ui')
  const result=await build({
    stdin:{resolveDir:uiRoot,contents:`
    import { mountNative } from '../packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
    import { h,ref } from 'vue'
    import { NModal } from 'naive-ui/es/modal'
    const show=ref(false)
    const nodes={}
    globalThis.nodes=nodes
    globalThis.show=show
    mountNative({render:()=>h('main',null,[
      h('button',{ref:el=>nodes.open=el,onClick:()=>show.value=true},[h('span','Open')]),
      h(NModal,{show:show.value,'onUpdate:show':value=>show.value=value,preset:'card',title:'Focus'},
        {default:()=>[h('button',{ref:el=>nodes.first=el,tabindex:0},'First'),h('button',{ref:el=>nodes.last=el,tabindex:0},'Last')]})
    ])})
    VLINE.mount(null,'{}')
  `},bundle:true,write:false,format:'cjs',platform:'neutral',target:'es2020',conditions:['require','default'],mainFields:['module','main'],
    define:{'process.env.NODE_ENV':'"production"',__VUE_OPTIONS_API__:'true',__VUE_PROD_DEVTOOLS__:'false'},
    alias:{vue:plugins.NATIVE_VUE,'@css-render/vue3-ssr':plugins.CSSR_NATIVE},nodePaths:[join(uiRoot,'node_modules')],
    plugins:[plugins.nativeVuePlugin,plugins.naiveEsmPlugin],logLevel:'silent',
  })
  function fixture() {
    const module={exports:{}},sandbox={module,exports:module.exports}
    runInNewContext(result.outputFiles[0].text,sandbox,{timeout:10000})
    sandbox.VLINE.take()
    return sandbox
  }
  function focus(f,el) {
    const previous=f.document.activeElement
    if(previous===el)return
    if(previous)for(const type of ['blur','focusout'])f.VLINE.input(JSON.stringify({id:previous.__id,type,relatedTargetId:el?.__id}))
    if(el)for(const type of ['focus','focusin'])f.VLINE.input(JSON.stringify({id:el.__id,type,relatedTargetId:previous?.__id}))
  }
  function requested(f) {
    return f.VLINE.take().split('\x1e').filter(op=>op.startsWith('q\x1f')).map(op=>Number(op.split('\x1f')[1]))
  }
  function key(f,el,code) {f.VLINE.input(JSON.stringify({id:el.__id,type:'keydown',key:code,code}))}

  test('native HTML element identity and childNodes support real focus traversal without turning text into elements',()=>{
    const f=fixture(),el=f.nodes.open
    assert.equal(el instanceof f.HTMLElement,true)
    assert.equal(el instanceof f.Element,true)
    assert.equal(el.nodeName,'BUTTON')
    assert.equal(el.childNodes.length,1)
    assert.equal(el.childNodes[0].tagName,'SPAN')
    assert.equal(el.childNodes[0] instanceof f.Element,true)
    assert.equal(el.tabIndex,0)
    assert.equal(el.parentNode.tabIndex,-1,'a plain container is not in tab order by default')
  })

  test('real Modal requests its first focusable descendant once and returns focus to the opener on Escape',async()=>{
    const f=fixture()
    focus(f,f.nodes.open)
    f.VLINE.input(JSON.stringify({id:f.nodes.open.__id,type:'click'}))
    await Promise.resolve()
    const requests=requested(f)
    assert.deepEqual(requests,[f.nodes.first.__id],'native traversal stops at an accepted focus request while activeElement remains host-confirmed')
    assert.equal(f.document.activeElement,f.nodes.open)
    focus(f,f.nodes.first)
    assert.deepEqual(requested(f),[],'host confirmation inside the modal must not restart focus traversal')
    key(f,f.nodes.first,'Escape')
    await Promise.resolve()
    assert.equal(f.show.value,false)
    assert.deepEqual(requested(f),[f.nodes.open.__id],'deactivation uses the real prior HTMLElement')
  })

  test('Modal focus trap redirects confirmed outside focus back inside instead of accepting the background',async()=>{
    const f=fixture()
    focus(f,f.nodes.open)
    f.VLINE.input(JSON.stringify({id:f.nodes.open.__id,type:'click'}))
    await Promise.resolve()
    requested(f)
    focus(f,f.nodes.first)
    requested(f)
    focus(f,f.nodes.open)
    assert.deepEqual(requested(f),[f.nodes.first.__id])
    focus(f,f.nodes.first)
    assert.deepEqual(requested(f),[])
  })
})
await describe("Native input binding", async () => {
  const require = createRequire(import.meta.url)
  const { NATIVE_VUE, nativeVuePlugin } = require('../helpers/native-ui-compiler.cjs')
  const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '../../../../ui')
  const built = await build({
    stdin: { contents: `
    import '../packages/crabpad-sdk/vue-native/runtime/host-shims.js'
    export { vModelText, withKeys } from 'vue'
    export { createShell } from '../packages/crabpad-sdk/vue-native/runtime/ops-core.js'
  `, resolveDir: uiRoot },
    bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020',
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
    alias: { vue: NATIVE_VUE }, nodePaths: [join(uiRoot, 'node_modules')], plugins: [nativeVuePlugin], logLevel: 'silent',
  })
  function api() {
    const module = { exports: {} }
    runInNewContext(built.outputFiles[0].text, { module, exports: module.exports }, { timeout: 10000 })
    return module.exports
  }

  test('v-model replaces its model assigner when a reused input changes bindings', () => {
    const { createShell, vModelText } = api()
    const shell = createShell()
    const el = shell.nodeOps.createElement('input')
    const first = [], second = []
    const binding = { value: 'first', modifiers: {} }
    vModelText.created(el, binding, { props: { 'onUpdate:modelValue': value => first.push(value) } })
    vModelText.mounted(el, binding)
    vModelText.beforeUpdate(el, { value: 'second', modifiers: {} }, { props: { 'onUpdate:modelValue': value => second.push(value) } })
    el.value = 'typed'
    el.dispatchEvent({ type: 'input' })
    assert.deepEqual(first, [])
    assert.deepEqual(second, ['typed'])
    vModelText.beforeUnmount(el)
  })

  test('v-model does not overwrite the DOM value during a composition', () => {
    const { createShell, vModelText } = api()
    const shell = createShell()
    const el = shell.nodeOps.createElement('input')
    const values = []
    const vnode = { props: { 'onUpdate:modelValue': value => values.push(value) } }
    vModelText.created(el, { modifiers: {} }, vnode)
    vModelText.mounted(el, { value: 'initial' })
    el.composing = true
    el.value = 'pending'
    vModelText.beforeUpdate(el, { value: 'parent update', modifiers: {} }, vnode)
    assert.equal(el.value, 'pending', 'composition remains native-owned until it ends')
    el.dispatchEvent({ type: 'input' })
    assert.deepEqual(values, [])
    el.composing = false
    el.value = 'confirmed'
    el.dispatchEvent({ type: 'input' })
    assert.deepEqual(values, ['confirmed'])
    vModelText.beforeUnmount(el)
  })

  test('v-model handles an array of update callbacks in declaration order', () => {
    const { createShell, vModelText } = api()
    const shell = createShell()
    const el = shell.nodeOps.createElement('textarea')
    const seen = []
    vModelText.created(el, { modifiers: {} }, { props: { 'onUpdate:modelValue': [value => seen.push(`a:${value}`), value => seen.push(`b:${value}`)] } })
    vModelText.mounted(el, { value: '' })
    el.value = 'changed'
    el.dispatchEvent({ type: 'input' })
    assert.deepEqual(seen, ['a:changed', 'b:changed'])
    assert.equal(shell.errs.error, '')
  })

  test('v-model lazy trim number still emits only on change and cleans up', () => {
    const { createShell, vModelText } = api()
    const shell = createShell()
    const el = shell.nodeOps.createElement('input')
    const seen = []
    const vnode = { props: { 'onUpdate:modelValue': value => seen.push(value) } }
    vModelText.created(el, { modifiers: { lazy: true, trim: true, number: true } }, vnode)
    vModelText.mounted(el, { value: '' })
    el.value = ' 42 '
    el.dispatchEvent({ type: 'input' })
    assert.deepEqual(seen, [])
    el.dispatchEvent({ type: 'change' })
    assert.deepEqual(seen, [42])
    vModelText.beforeUnmount(el)
    el.value = ' 43 '
    el.dispatchEvent({ type: 'change' })
    assert.deepEqual(seen, [42])
  })

  test('Vue key aliases match actual DOM key spellings', () => {
    const { withKeys } = api()
    for (const [modifier, key] of [['up', 'ArrowUp'], ['down', 'ArrowDown'], ['left', 'ArrowLeft'], ['right', 'ArrowRight'], ['esc', 'Escape'], ['space', ' '], ['delete', 'Delete'], ['delete', 'Backspace']]) {
      let called = 0
      const listener = withKeys(() => called++, [modifier])
      listener({ key })
      listener({ key: 'Unidentified' })
      assert.equal(called, 1, `${modifier} must match ${JSON.stringify(key)} exactly once`)
    }
  })
})
