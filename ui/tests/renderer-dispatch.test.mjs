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
import test from 'node:test'
import assert from 'node:assert/strict'
import { createDomOps, createPatchProp } from '../native/components/renderer-ops.js'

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
