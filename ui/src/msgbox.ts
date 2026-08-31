/** 全局消息弹窗（P4.1）：替换 WebView2 原生 alert/confirm 的统一现代化对话框。
 * 模块级响应式状态 + App.vue 挂载的唯一 <MessageBox/> 消费；Promise API：
 * - alertBox()   单按钮通知（kind 区分 error/warn/info/success 图标与配色）
 * - confirmBox() 双按钮确认（danger = 破坏性主按钮红色，默认焦点移到取消防回车误触）
 * 重入语义：新请求直接顶替未决弹窗（旧的按「取消」结算）；
 * 标题缺省文案经 defaultTitle() 在组件侧求值，保持语言切换即时生效。 */

import { reactive } from 'vue'
import { t } from './i18n'

export type MsgBoxKind = 'info' | 'success' | 'warn' | 'error'

export interface MsgBoxOptions {
  /** 标题（缺省按 kind 取「错误/警告/提示/完成」） */
  title?: string
  kind?: MsgBoxKind
  /** 主按钮文案（缺省「确定」） */
  confirmLabel?: string
  /** 取消按钮文案（仅 confirm；缺省「取消」） */
  cancelLabel?: string
  /** 破坏性操作：主按钮红色 + 默认焦点落在取消按钮 */
  danger?: boolean
}

export interface MsgBoxRequest {
  /** 递增序号：MessageBox 模板 :key，顶替场景强制走过渡 */
  id: number
  message: string
  isConfirm: boolean
  kind: MsgBoxKind
  title: string | null
  confirmLabel: string | null
  cancelLabel: string | null
  danger: boolean
}

/** 当前弹窗（null = 关闭）；MessageBox.vue 唯一消费 */
export const msgState = reactive<{ current: MsgBoxRequest | null }>({ current: null })

/** 未决 Promise 的结算函数（按钮/Esc/遮罩/顶替时调用） */
let resolver: ((ok: boolean) => void) | null = null
let seq = 0

function open(message: string, isConfirm: boolean, opts: MsgBoxOptions): Promise<boolean> {
  resolver?.(false) // 顶替未决弹窗（按取消结算；current 随即被覆盖，渲染只见一次替换）
  return new Promise<boolean>((resolve) => {
    resolver = resolve
    msgState.current = {
      id: ++seq,
      message,
      isConfirm,
      kind: opts.kind ?? (isConfirm ? 'warn' : 'info'),
      title: opts.title ?? null,
      confirmLabel: opts.confirmLabel ?? null,
      cancelLabel: opts.cancelLabel ?? null,
      danger: opts.danger === true,
    }
  })
}

/** 通知弹窗（单按钮） */
export async function alertBox(message: string, opts: MsgBoxOptions = {}): Promise<void> {
  await open(message, false, opts)
}

/** 确认弹窗（双按钮；resolve true = 主按钮） */
export function confirmBox(message: string, opts: MsgBoxOptions = {}): Promise<boolean> {
  return open(message, true, opts)
}

/** 结算当前弹窗（MessageBox 内部调用；ok = 主按钮语义） */
export function settleMsgBox(ok: boolean): void {
  if (resolver === null) return
  const settle = resolver
  resolver = null
  msgState.current = null
  settle(ok)
}

/** 标题缺省文案（组件侧调用以保持语言切换响应式） */
export function defaultTitle(kind: MsgBoxKind): string {
  const keys: Record<MsgBoxKind, string> = {
    info: 'msg.info',
    success: 'msg.success',
    warn: 'msg.warn',
    error: 'msg.error',
  }
  return t(keys[kind])
}
