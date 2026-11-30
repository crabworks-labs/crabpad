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
//   Transition / Group   —— 核心生命周期 + CSS 类；真实插值与完成反馈由 Rust 提供
//
// 由此 runtime-dom 不再进入 bundle；构建脚本里还有一道 onResolve 闸门，任何包
// 直接 import '@vue/runtime-dom' 都会让构建失败，防止依赖悄悄把浏览器宿主拖回来。

export * from '@vue/runtime-core'
import {
  BaseTransition, BaseTransitionPropsValidators, h, Fragment, Text, createVNode,
  onBeforeUnmount, onUpdated, getCurrentInstance, callWithAsyncErrorHandling, ErrorCodes,
  getTransitionRawChildren, useTransitionState, resolveTransitionHooks, setTransitionHooks, warn,
} from '@vue/runtime-core'

const isArray = Array.isArray

function getModelAssigner(vnode) {
  const props = vnode && vnode.props
  if (!props) return null
  const assign = props['onUpdate:modelValue'] || props.onUpdateModelValue || null
  return isArray(assign) ? value => { for (const callback of assign) callback(value) } : assign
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
      if (!state.assign || el.composing) return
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
  beforeUpdate(el, { value }, vnode) {
    const state = el.__vModelText
    if (state) state.assign = getModelAssigner(vnode)
    if (el.composing) return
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

/** v-show 保留元素；有过渡时等 leave 完成才隐藏，重入走核心取消回调。 */
export const vShow = {
  name: 'show',
  beforeMount(el, { value }, { transition }) {
    el.__vShowOld = el.style.display === 'none' ? '' : el.style.display
    if (transition) transition.persisted = true
    if (transition && value) transition.beforeEnter(el)
    else setShowDisplay(el, value)
  },
  mounted(el, { value }, { transition }) {
    if (transition && value) transition.enter(el)
  },
  updated(el, { value, oldValue }, { transition }) {
    if (!!value === !!oldValue) return
    if (transition) {
      transition.persisted = true
      if (value) {
        transition.beforeEnter(el)
        setShowDisplay(el, true)
        transition.enter(el)
      } else transition.leave(el, () => setShowDisplay(el, false))
    } else setShowDisplay(el, value)
  },
  beforeUnmount(el, { value }) { setShowDisplay(el, value) },
}
function setShowDisplay(el, value) {
  el.style.display = value ? el.__vShowOld || '' : 'none'
  el.__vShowHidden = !value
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
  const eventKey = String(event.key).replace(/\B([A-Z])/g, '-$1').toLowerCase()
  if (modifiers.some((k) => k === eventKey || keyAliases[k] === eventKey)) {
    return fn(event)
  }
  return undefined
}

// CSS 类只编排目标，插值和截止仍由 Rust 时间轴消费；不引入 runtime-dom。
const TransitionProps = {
  ...BaseTransitionPropsValidators,
  name: String, type: String, css: { type: Boolean, default: true }, duration: [Number, Object],
  enterFromClass: String, enterActiveClass: String, enterToClass: String,
  appearFromClass: String, appearActiveClass: String, appearToClass: String,
  leaveFromClass: String, leaveActiveClass: String, leaveToClass: String,
}

function addTransitionClass(el, value) {
  const classes = el.__transitionClasses || (el.__transitionClasses = new Set())
  for (const name of value.split(/\s+/).filter(Boolean)) { classes.add(name); el.classList.add(name) }
}
function removeTransitionClass(el, value) {
  for (const name of value.split(/\s+/).filter(Boolean)) {
    el.__transitionClasses?.delete(name)
    el.classList.remove(name)
  }
  if (!el.__transitionClasses?.size) delete el.__transitionClasses
}
function nextFrame(fn) {
  let second
  const first = requestAnimationFrame(() => { second = requestAnimationFrame(fn) })
  return () => { cancelAnimationFrame(first); if (second != null) cancelAnimationFrame(second) }
}
const explicitCallback = hook => isArray(hook) ? hook.some(explicitCallback) : typeof hook === 'function' && hook.length > 1

function transitionClassHooks(instance) {
  const pending = new Map()
  const call = (hook, args) => {
    if (hook) callWithAsyncErrorHandling(hook, instance, ErrorCodes.TRANSITION_HOOK, args)
  }
  const clear = (el, state) => {
    if (state.closed) return
    state.closed = true
    for (const cancel of state.cleanup) cancel()
    for (const name of state.classes) removeTransitionClass(el, name)
    if (pending.get(el) === state) {
      el.removeAttribute('__nativeTransitionPhase')
      pending.delete(el)
    }
  }
  const dispose = () => { for (const [el, state] of pending) clear(el, state) }
  onBeforeUnmount(dispose)
  return props => {
    const base = {}
    for (const name of Object.keys(BaseTransitionPropsValidators)) if (name in props) base[name] = props[name]
    if (props.css === false) return base
    const prefix = props.name || 'v'
    const classes = kind => {
      const fallback = kind === 'appear' ? 'enter' : kind
      return ['From', 'Active', 'To'].map(phase => props[`${kind}${phase}Class`]
        || props[`${fallback}${phase}Class`] || `${prefix}-${fallback}-${phase.toLowerCase()}`)
    }
    const hook = (kind, prefix = '') => {
      const name = prefix + kind.charAt(0).toUpperCase() + kind.slice(1)
      return props['on' + name] ?? (kind.startsWith('appear')
        ? props['on' + prefix + 'Enter' + kind.slice('appear'.length)] : undefined)
    }
    const begin = (el, kind) => {
      const previous = pending.get(el)
      if (previous) clear(el, previous)
      const state = { closed: false, cleanup: [], classes: classes(kind) }
      pending.set(el, state)
      el.setAttribute('__nativeTransitionPhase', kind)
      addTransitionClass(el, state.classes[0])
      addTransitionClass(el, state.classes[1])
      return state
    }
    const durationOf = kind => {
      const raw = props.duration
      if (raw == null) return null
      const value = typeof raw === 'object' ? raw[kind === 'leave' ? 'leave' : 'enter'] : raw
      if (value == null) return null
      const duration = Number(value)
      if (!Number.isFinite(duration) || duration < 0 || duration > 86_400_000) throw new TypeError('invalid Transition duration')
      return duration
    }
    const during = kind => (el, done) => {
      const state = pending.get(el) || begin(el, kind)
      const user = hook(kind)
      const finish = () => { if (!state.closed) { clear(el, state); done() } }
      const timer = (callback, delay) => {
        const id = setTimeout(callback, delay)
        state.cleanup.push(() => clearTimeout(id))
      }
      if (!explicitCallback(user)) {
        const duration = durationOf(kind)
        if (duration == null) {
          const nativeFrame = frame => {
            if (!state.toPhase || state.closed || el.hasAttribute('__nativeLayoutPending')) return
            const motion = props.type === 'transition' ? frame.transitions
              : props.type === 'animation' ? frame.animations : [...frame.transitions, ...frame.animations]
            if (!motion.length) finish()
          }
          state.cleanup.push(el.__observeNativeFrame(nativeFrame))
        }
        state.duration = duration
      }
      state.cleanup.push(nextFrame(() => {
        if (state.closed) return
        removeTransitionClass(el, state.classes[0])
        addTransitionClass(el, state.classes[2])
        state.toPhase = true
        if (!explicitCallback(user) && state.duration != null) timer(finish, state.duration)
      }))
      call(user, [el, finish])
    }
    const before = kind => el => { call(hook(kind, 'Before'), [el]); begin(el, kind) }
    const cancelled = kind => el => {
      const state = pending.get(el)
      if (state) clear(el, state)
      call(hook(kind + 'Cancelled'), [el])
    }
    return { ...base,
      onBeforeEnter: before('enter'), onEnter: during('enter'), onEnterCancelled: cancelled('enter'),
      onBeforeAppear: before('appear'), onAppear: during('appear'), onAppearCancelled: cancelled('appear'),
      onLeave: during('leave'), onLeaveCancelled: cancelled('leave'),
    }
  }
}

export const Transition = {
  name: 'NativeTransition', inheritAttrs: false, props: TransitionProps,
  setup(props, { slots }) {
    const resolve = transitionClassHooks(getCurrentInstance())
    return () => h(BaseTransition, resolve(props), slots)
  },
}

// runtime-core 负责 keyed 增删与离场保留；FLIP 只消费宿主的新布局帧。
const GroupProps = { ...TransitionProps, tag: String, moveClass: String }
delete GroupProps.mode
export const TransitionGroup = {
  name: 'NativeTransitionGroup', props: GroupProps,
  setup(props, { slots }) {
    const instance = getCurrentInstance()
    const state = useTransitionState()
    const resolve = transitionClassHooks(instance)
    const moves = new Map()
    const positions = new Map()
    const observers = new Map()
    const owners = new Map()
    let children = []
    let previous = []
    const stopMoves = () => { for (const finish of [...moves.values()]) finish() }
    const stopObservers = () => { for (const remove of observers.values()) remove(); observers.clear() }
    onBeforeUnmount(() => {
      stopObservers(); stopMoves(); positions.clear()
      for (const remove of owners.values()) remove()
      owners.clear()
    })
    const startMove = (el, before, frame) => {
      const after = frame.box
      if (!before || !Array.isArray(after) || after.length !== 4 || !after.every(Number.isFinite)) return
      const dx = before[0] - after[0]
      const dy = before[1] - after[1]
      if (!dx && !dy || props.css === false) return
      const moveClass = props.moveClass || `${props.name || 'v'}-move`
      const transform = el.style.transform
      const duration = el.style.transitionDuration
      let playback
      let playing = false
      let closed = false
      let removeFrame
      const inverse = `translate(${dx}px, ${dy}px)${transform ? ' ' + transform : ''}`
      const finish = event => {
        if (event && (event.target !== el || event.propertyName !== 'transform')) return
        if (closed) return
        closed = true
        if (playback != null) cancelAnimationFrame(playback)
        removeFrame?.()
        el.removeEventListener('transitionend', finish)
        el.removeEventListener('transitioncancel', finish)
        if (el.style.transform === inverse) el.style.transform = transform
        if (el.style.transitionDuration === '0s') el.style.transitionDuration = duration
        removeTransitionClass(el, moveClass)
        moves.delete(el)
      }
      moves.set(el, finish)
      addTransitionClass(el, moveClass)
      el.style.transitionDuration = '0s'
      el.style.transform = inverse
      el.addEventListener('transitionend', finish)
      el.addEventListener('transitioncancel', finish)
      removeFrame = el.__observeNativeFrame(frame => {
        if (playing && !frame.transitions.some(motion => motion.name === 'transform')) finish()
      })
      playback = requestAnimationFrame(() => {
        playback = null
        if (closed) return
        el.style.transform = transform
        el.style.transitionDuration = duration
        playing = true
      })
    }
    onUpdated(() => {
      const retained = new Set(children.filter(child => child.key != null).map(child => child.key))
      for (const child of previous) {
        const el = child.el
        const before = positions.get(child.key)
        if (!retained.has(child.key) || !before || !el?.__observeNativeFrame) continue
        const remove = el.__observeNativeFrame(frame => {
          if (observers.get(el) !== remove) return
          observers.delete(el)
          remove()
          startMove(el, before, frame)
        })
        observers.set(el, remove)
      }
      previous = []
      positions.clear()
    })
    return () => {
      stopObservers()
      stopMoves()
      previous = children
      const hooks = resolve(props)
      positions.clear()
      for (const child of previous) {
        if (child.key == null || !child.el) continue
        const box = child.el.__nativeFrame?.box
        if (box) positions.set(child.key, box.slice())
        setTransitionHooks(child, resolveTransitionHooks(child, hooks, state, instance))
      }
      children = slots.default ? getTransitionRawChildren(slots.default()) : []
      for (const child of children) {
        if (child.key != null) {
          setTransitionHooks(child, resolveTransitionHooks(child, hooks, state, instance))
          const mark = () => {
            const el = child.el
            if (el?.__observeNativeFrame && !owners.has(el)) owners.set(el, el.__observeNativeFrame(() => {}))
          }
          const unmark = () => { owners.get(child.el)?.(); owners.delete(child.el) }
          const mounted = child.props?.onVnodeMounted
          const unmounted = child.props?.onVnodeUnmounted
          child.props = { ...child.props,
            onVnodeMounted: mounted ? [mounted, mark] : mark,
            onVnodeUnmounted: unmounted ? [unmounted, unmark] : unmark,
          }
        } else if (child.type !== Text) warn('<TransitionGroup> children must be keyed.')
      }
      return createVNode(props.tag || Fragment, null, children)
    }
  },
}
