/**
 * 桥协议类型定义：与 src/bridge.rs 严格镜像（【镜像契约】）。
 * 方向：ClientMessage 经 window.chrome.webview.postMessage 发往宿主；
 *       HostMessage 经 message 事件从宿主到达。
 * 语义：未知 t / 非法载荷一律忽略（与 Rust 白名单一致），见 parseHostMessage。
 * 结构（2026-09-14 域拆分）：本文件仅作组合层——消息接口/域解析器按域分文件于
 * ./protocol/{shared,chrome,editor,plugins,meeting}.ts，此处 re-export 全集 +
 * 组合 ClientMessage/HostMessage 联合、HOST_TYPES 与 parseHostMessage。
 * 新增消息一律进对应域文件（AGENTS.md 硬性约定 9）。
 */

export * from './protocol/shared'
export * from './protocol/chrome'
export * from './protocol/editor'
export * from './protocol/plugins'
export * from './protocol/meeting'

import {
  CHROME_HOST_TYPES,
  parseChromeHostMessage,
  type ChromeClientMessage,
  type ChromeHostMessage,
} from './protocol/chrome'
import {
  EDITOR_HOST_TYPES,
  parseEditorHostMessage,
  type EditorClientMessage,
  type EditorHostMessage,
} from './protocol/editor'
import {
  PLUGINS_HOST_TYPES,
  parsePluginsHostMessage,
  type PluginsClientMessage,
  type PluginsHostMessage,
} from './protocol/plugins'
import {
  MEETING_HOST_TYPES,
  parseMeetingHostMessage,
  type MeetingClientMessage,
  type MeetingHostMessage,
} from './protocol/meeting'
import { isObject } from './protocol/shared'

export type ClientMessage =
  | ChromeClientMessage
  | EditorClientMessage
  | PluginsClientMessage
  | MeetingClientMessage

export type HostMessage =
  | ChromeHostMessage
  | EditorHostMessage
  | PluginsHostMessage
  | MeetingHostMessage

/* ---------- 类型守卫 / 解析 ---------- */

const HOST_TYPES: ReadonlySet<string> = new Set([
  ...CHROME_HOST_TYPES,
  ...EDITOR_HOST_TYPES,
  ...PLUGINS_HOST_TYPES,
  ...MEETING_HOST_TYPES,
])

/** t 白名单粗校验（不校验字段；字段级校验见 parseHostMessage） */
export function isHostMessage(v: unknown): v is HostMessage {
  return isObject(v) && typeof v.t === 'string' && HOST_TYPES.has(v.t)
}

/**
 * 宿主消息完整解析：t 白名单 + 必填字段校验。
 * 非法载荷返回 null（镜像 Rust「未知 t / 非法载荷一律忽略」语义）。
 * 每个 t 恰属一域，域解析器链式分派；首个命中域字段校验失败即 null（不继续下探）。
 */
export function parseHostMessage(v: unknown): HostMessage | null {
  // 保持 v 为 Record<string, unknown>（isObject 收窄）交域解析器；
  // 不能用 isHostMessage 收窄到 HostMessage——接口无索引签名，回传不兼容
  if (!isObject(v) || typeof v.t !== 'string' || !HOST_TYPES.has(v.t)) return null
  return (
    parseChromeHostMessage(v)
    ?? parseEditorHostMessage(v)
    ?? parsePluginsHostMessage(v)
    ?? parseMeetingHostMessage(v)
  )
}
