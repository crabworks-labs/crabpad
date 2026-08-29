/**
 * 桥协议类型定义：与 src/bridge.rs 严格镜像（【镜像契约】）。
 * 方向：ClientMessage 经 window.chrome.webview.postMessage 发往宿主；
 *       HostMessage 经 message 事件从宿主到达。
 * 语义：未知 t / 非法载荷一律忽略（与 Rust 白名单一致），见 parseHostMessage。
 */

/** editor 设置子树（键值由前端定义；当前：fontSize 字号、lineHeight 行高倍率 1/1.5/2） */
export interface EditorSettings {
  fontSize?: number
  lineHeight?: number
}

/* ---------- Client → Host ---------- */

export interface ReadyMessage { t: 'ready' }
export interface WindowMinMessage { t: 'windowMin' }
export interface WindowMaxMessage { t: 'windowMax' }
export interface WindowCloseMessage { t: 'windowClose' }
export interface WindowDragMessage { t: 'windowDrag' }
/** 仅 http/https（宿主侧同样校验） */
export interface ShellOpenMessage { t: 'shellOpen'; url: string }
export interface EchoMessage { t: 'echo'; text: string }
/** 无 path = 宿主弹系统打开对话框 */
export interface FileOpenMessage { t: 'fileOpen'; path?: string }
/** encoding 省略 = UTF-8 无 BOM */
export interface FileSaveMessage { t: 'fileSave'; path: string; text: string; encoding?: string }
/** 另存为（宿主弹保存对话框），回包 fileSaved 携带新路径 */
export interface FileSaveAsMessage { t: 'fileSaveAs'; text: string; encoding?: string }
export interface SettingsGetMessage { t: 'settingsGet' }
export interface SettingsPutMessage { t: 'settingsPut'; editor: EditorSettings }
export interface RecentFilesMessage { t: 'recentFiles' }

export type ClientMessage =
  | ReadyMessage | WindowMinMessage | WindowMaxMessage | WindowCloseMessage | WindowDragMessage
  | ShellOpenMessage | EchoMessage
  | FileOpenMessage | FileSaveMessage | FileSaveAsMessage
  | SettingsGetMessage | SettingsPutMessage | RecentFilesMessage

/* ---------- Host → Client ---------- */

export interface InitMessage { t: 'init'; ok: boolean }
export interface EchoReplyMessage { t: 'echoReply'; text: string }
/** 文件打开成功（format 为宿主识别名，如 "JSON"/"Markdown"/"纯文本"） */
export interface FileOpenedMessage { t: 'fileOpened'; path: string; text: string; encoding: string; format: string }
/** 打开对话框被取消 */
export interface FileOpenCancelledMessage { t: 'fileOpenCancelled' }
export interface FileSavedMessage { t: 'fileSaved'; path: string }
/** op: "open" | "save" | "saveAs" */
export interface FileIOErrorMessage { t: 'fileIOError'; op: string; error: string }
export interface SettingsLoadedMessage { t: 'settingsLoaded'; editor: EditorSettings }
export interface RecentFilesListMessage { t: 'recentFiles'; files: string[] }

export type HostMessage =
  | InitMessage | EchoReplyMessage
  | FileOpenedMessage | FileOpenCancelledMessage | FileSavedMessage | FileIOErrorMessage
  | SettingsLoadedMessage | RecentFilesListMessage

/* ---------- 类型守卫 / 解析 ---------- */

const HOST_TYPES: ReadonlySet<string> = new Set([
  'init', 'echoReply',
  'fileOpened', 'fileOpenCancelled', 'fileSaved', 'fileIOError',
  'settingsLoaded', 'recentFiles',
])

function isObject(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null
}

/** t 白名单粗校验（不校验字段；字段级校验见 parseHostMessage） */
export function isHostMessage(v: unknown): v is HostMessage {
  return isObject(v) && typeof v.t === 'string' && HOST_TYPES.has(v.t)
}

/**
 * 宿主消息完整解析：t 白名单 + 必填字段校验。
 * 非法载荷返回 null（镜像 Rust「未知 t / 非法载荷一律忽略」语义）。
 */
export function parseHostMessage(v: unknown): HostMessage | null {
  if (!isHostMessage(v)) return null
  const o = v
  switch (o.t) {
    case 'init':
      return typeof o.ok === 'boolean' ? { t: 'init', ok: o.ok } : null
    case 'echoReply':
      return typeof o.text === 'string' ? { t: 'echoReply', text: o.text } : null
    case 'fileOpened':
      return typeof o.path === 'string' && typeof o.text === 'string'
        && typeof o.encoding === 'string' && typeof o.format === 'string'
        ? { t: 'fileOpened', path: o.path, text: o.text, encoding: o.encoding, format: o.format }
        : null
    case 'fileOpenCancelled':
      return { t: 'fileOpenCancelled' }
    case 'fileSaved':
      return typeof o.path === 'string' ? { t: 'fileSaved', path: o.path } : null
    case 'fileIOError':
      return typeof o.op === 'string' && typeof o.error === 'string'
        ? { t: 'fileIOError', op: o.op, error: o.error }
        : null
    case 'settingsLoaded':
      return isObject(o.editor) ? { t: 'settingsLoaded', editor: o.editor as EditorSettings } : null
    case 'recentFiles':
      return Array.isArray(o.files) && o.files.every((f) => typeof f === 'string')
        ? { t: 'recentFiles', files: o.files as string[] }
        : null
  }
}
