/**
 * 格式化 RPC 多路复用（内置格式插件化）：formatTextReq 发号 + formatTextResp 按 reqId
 * 兑现。ctx.host.format 的实现体。错误回包 resolve { text:'', error }（对齐旧 formatted
 * 语义——上层弹窗展示宿主错误文本）；无宿主（裸浏览器 dev）reject，由调用方降级。
 */

import { onHostMessage, sendFormatTextReq } from './client'
import type { FormatAction, FormatKind } from './protocol'

type Pending = { resolve: (r: { text: string; error?: string }) => void }

let nextReqId = 1
const pending = new Map<number, Pending>()
let listening = false

function ensureListening(): void {
  if (listening || !window.chrome?.webview) return
  listening = true
  onHostMessage((msg) => {
    if (msg.t !== 'formatTextResp') return
    const p = pending.get(msg.reqId)
    if (p === undefined) return // 迟到/重复回包忽略
    pending.delete(msg.reqId)
    p.resolve({ text: msg.text, error: msg.error })
  })
}

/** 宿主格式化请求（Promise 化；无宿主 reject） */
export function hostFormat(format: FormatKind, action: FormatAction, text: string): Promise<{ text: string; error?: string }> {
  if (!window.chrome?.webview) return Promise.reject(new Error('宿主不可用'))
  ensureListening()
  const reqId = nextReqId++
  return new Promise((resolve) => {
    pending.set(reqId, { resolve })
    sendFormatTextReq(reqId, format, action, text)
  })
}
