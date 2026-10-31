// 编译期 Vue 适配层：把 `vue` 的解析目标从 runtime-dom 换成 runtime-core。
//
// runtime-dom 是浏览器宿主：它自带 document/window 探测、v-model/v-show 指令和
// Transition 组件，全部按真实 DOM 实现。QuickJS 没有 DOM，过去靠 host-shims +
// monaco-shim 在运行时伪造全局对象才能让它跑起来。本模块在 **构建期** 用 esbuild
// alias 顶替 `vue`，只保留 runtime-core（纯 vnode/响应式/渲染器调度），再把模板
// 编译器会从 `vue` 导入的浏览器侧符号用原生渲染器的语义补齐：
//
//   vModelText / vShow   —— 指令挂在假 DOM 元素面（el.value / el.style）上
//   withModifiers / withKeys —— 事件修饰符纯函数
//   Transition           —— 原生壳不做动画，只透传默认插槽
//
// 由此 runtime-dom 不再进入 bundle；构建脚本里还有一道 onResolve 闸门，任何包
// 直接 import '@vue/runtime-dom' 都会让构建失败，防止依赖悄悄把浏览器宿主拖回来。

export * from '@vue/runtime-core'

const isArray = Array.isArray

function getModelAssigner(vnode) {
  const props = vnode && vnode.props
  if (!props) return null
  return props['onUpdate:modelValue'] || props.onUpdateModelValue || null
}

function looseToNumber(value) {
  const n = parseFloat(value)
  return Number.isNaN(n) ? value : n
}

function setModelValue(el, value) {
  el._value = value
  el.value = value == null ? '' : String(value)
}

/** input / textarea 的 v-model：宿主经 inputSet 合成 input 事件，这里直接读 el.value。
 *  不走 document.activeElement（QuickJS 无 DOM，焦点权威在 Rust FormState）。 */
export const vModelText = {
  created(el, { modifiers }, vnode) {
    const state = {
      assign: getModelAssigner(vnode),
      number: !!modifiers.number,
      trim: !!modifiers.trim,
      lazy: !!modifiers.lazy,
    }
    state.listener = () => {
      if (!state.assign) return
      let value = el.value
      if (state.trim) value = value.trim()
      if (state.number) value = looseToNumber(value)
      // 不按 _value 早退：宿主 inputSet 先写 _value 再派发 input，早退会让 v-model 永不更新。
      el._value = value
      state.assign(value)
    }
    el.__vModelText = state
    el.addEventListener(state.lazy ? 'change' : 'input', state.listener)
  },
  mounted(el, { value }) {
    setModelValue(el, value)
  },
  beforeUpdate(el, { value }) {
    if (value !== el._value) setModelValue(el, value)
  },
  beforeUnmount(el) {
    const state = el.__vModelText
    if (!state) return
    el.removeEventListener(state.lazy ? 'change' : 'input', state.listener)
    delete el.__vModelText
  },
}

/** <select> 的 v-model：选项真相在 renderer-ops 维护的 el.options / selectedIndex。 */
export const vModelSelect = {
  created(el, _, vnode) {
    const state = { assign: getModelAssigner(vnode) }
    state.listener = () => {
      if (!state.assign) return
      if (el.multiple) {
        const picked = []
        for (let i = 0; i < el.options.length; i++) {
          if (el.options[i].selected) picked.push(optionValue(el.options[i]))
        }
        state.assign(picked)
      } else {
        state.assign(el.value)
      }
    }
    el.__vModelSelect = state
    el.addEventListener('change', state.listener)
  },
  mounted(el, { value, modifiers }, vnode) {
    applySelectValue(el, value, !!(modifiers && modifiers.number), vnode)
  },
  updated(el, { value, modifiers }, vnode) {
    applySelectValue(el, value, !!(modifiers && modifiers.number), vnode)
  },
  beforeUnmount(el) {
    const state = el.__vModelSelect
    if (!state) return
    el.removeEventListener('change', state.listener)
    delete el.__vModelSelect
  },
}

function optionValue(o) {
  return o && '_value' in o ? o._value : o ? o.value : ''
}

function applySelectValue(el, value, number, vnode) {
  const opts = el.options || []
  const want = number && typeof value === 'string' ? looseToNumber(value) : value
  if (el.multiple) {
    const list = isArray(want) ? want : [want]
    for (const o of opts) o.selected = list.some((v) => String(optionValue(o)) === String(v))
    return
  }
  const index = opts.findIndex((o) => String(optionValue(o)) === String(want))
  if (index >= 0) {
    el.selectedIndex = index
    el.value = String(optionValue(opts[index]))
  } else if (vnode && vnode.props && vnode.props.value != null) {
    el.value = String(vnode.props.value)
  }
}

/** v-show：native 壳无 CSS display 切换，直接改元素 style 面（renderer-ops 的
 *  style Proxy 会把它翻译成 y op，布局在 Rust 侧生效）。 */
export const vShow = {
  beforeMount(el, { value }) {
    el.__vShowOld = el.style.display
    el.style.display = value ? el.__vShowOld || '' : 'none'
  },
  updated(el, { value, oldValue }) {
    if (!!value !== !!oldValue) el.style.display = value ? el.__vShowOld || '' : 'none'
  },
  beforeUnmount(el) {
    el.style.display = el.__vShowOld || ''
  },
}

const modifierGuards = {
  stop: (e) => e.stopPropagation(),
  prevent: (e) => e.preventDefault(),
  self: (e) => e.target !== e.currentTarget,
  ctrl: (e) => !e.ctrlKey,
  shift: (e) => !e.shiftKey,
  alt: (e) => !e.altKey,
  meta: (e) => !e.metaKey,
  left: (e) => 'button' in e && e.button !== 0,
  middle: (e) => 'button' in e && e.button !== 1,
  right: (e) => 'button' in e && e.button !== 2,
  exact: (e, modifiers) => {
    const systems = ['ctrl', 'shift', 'alt', 'meta']
    return systems.some((m) => e[m + 'Key'] && !modifiers.includes(m))
  },
}

export const withModifiers = (fn, modifiers) => (event, ...args) => {
  for (const modifier of modifiers) {
    const guard = modifierGuards[modifier]
    if (guard && guard(event, modifiers)) return undefined
  }
  return fn(event, ...args)
}

const keyAliases = {
  esc: 'escape',
  space: ' ',
  up: 'arrow-up',
  left: 'arrow-left',
  right: 'arrow-right',
  down: 'arrow-down',
  delete: 'backspace',
}

export const withKeys = (fn, modifiers) => (event) => {
  if (!('key' in event)) return undefined
  const eventKey = String(event.key).toLowerCase()
  if (modifiers.some((k) => k === eventKey || keyAliases[k] === eventKey)) {
    return fn(event)
  }
  return undefined
}

const NoopTransition = {
  props: ['name', 'mode', 'appear'],
  setup(_, { slots }) {
    return () => (slots.default ? slots.default() : null)
  },
}

export const Transition = NoopTransition
export const TransitionGroup = NoopTransition
