/**
 * 桥协议类型定义：与 src/bridge.rs 严格镜像（【镜像契约】）。
 * 方向：ClientMessage 经 window.chrome.webview.postMessage 发往宿主；
 *       HostMessage 经 message 事件从宿主到达。
 * 语义：未知 t / 非法载荷一律忽略（与 Rust 白名单一致），见 parseHostMessage。
 */

/** 可自定义快捷键的动作（键位表 keyFor 消费；与 App.vue 全局分发表对应） */
export type KeyAction =
  | 'save' | 'saveAs' | 'open' | 'find'
  | 'formatJson' | 'formatSql' | 'formatMd'
  | 'settings' | 'preview'

/** 快捷键绑定表（值如 "Ctrl+Alt+J"，规范形见 ui/src/keys.ts；空串 = 无快捷键） */
export type KeyBindings = Record<KeyAction, string>

/** editor 设置子树（键值由前端定义；settingsPut 时宿主整体替换，须全量发送）：
 * fontFamily 字体、fontSize 字号、lineHeight 行高倍率（1.0/1.5/2.0 三档）、theme 深浅主题
 * （P3，'light' | 'dark'）、autosave 自动保存、keys 快捷键表（P2 Task 5）、
 * autoLoadRemoteImages 预览远程图片直载（P3） */
export interface EditorSettings {
  fontFamily?: string
  fontSize?: number
  lineHeight?: number
  theme?: 'light' | 'dark'
  autosave?: AutosaveSettings
  keys?: KeyBindings
  autoLoadRemoteImages?: boolean
}

/** 自动保存配置（P2 Task 3）：间隔秒内 = 会话快照落盘 + 脏文件写回 */
export interface AutosaveSettings {
  enabled: boolean
  intervalSec: number
}

/** 会话快照单标签（path=null 表示未保存的临时标签，内容只存在于快照中） */
export interface SessionTabPayload {
  path: string | null
  text: string
  encoding: string
  format: string
  dirty: boolean
}

/** 会话快照（sessionSave 上行 / sessionRestore 下行同形） */
export interface SessionPayload {
  tabs: SessionTabPayload[]
  active: number
}

/** 格式化目标格式（formatText 上行 / formatted 下行同枚举；与 src/bridge.rs 白名单一致） */
export type FormatKind = 'json' | 'sql' | 'markdown'

/** 格式化动作（minify 仅对 json 合法） */
export type FormatAction = 'format' | 'minify'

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
/** 会话快照落盘（定时 tick + 退出前；宿主写 session.json，无需回包） */
export interface SessionSaveMessage { t: 'sessionSave'; tabs: SessionTabPayload[]; active: number }
/** 格式化当前文本（宿主 lang.rs 执行，回包 formatted） */
export interface FormatTextMessage { t: 'formatText'; format: FormatKind; action: FormatAction; text: string }
/** 读取本地图片（P3 预览；宿主校验扩展名白名单 + 8MB 上限，回包 imageData） */
export interface ReadImageMessage { t: 'readImage'; path: string }
/** 粘贴截图落盘（P3）：dataBase64 = 纯 base64（无 data: 前缀）；mdPath = 目标 md 文件路径
 * （null = 未保存标签，宿主回 imagePasteFailed 提示先保存） */
export interface ImagePasteMessage { t: 'imagePaste'; dataBase64: string; mdPath: string | null }
/** 定时备份（P3 Task 5）：自动保存 tick 附带，仅脏且有路径的标签；宿主不回包 */
export interface BackupSaveMessage { t: 'backupSave'; tabs: { path: string; text: string }[] }
/** 读取某文件的备份文本（P3 Task 5 恢复流程；宿主回 backupContent） */
export interface ReadBackupMessage { t: 'readBackup'; path: string }
/** 清空全部备份（P3 Task 5 横幅「忽略并清除」）；宿主不回包 */
export interface ClearBackupsMessage { t: 'clearBackups' }

export type ClientMessage =
  | ReadyMessage | WindowMinMessage | WindowMaxMessage | WindowCloseMessage | WindowDragMessage
  | ShellOpenMessage | EchoMessage
  | FileOpenMessage | FileSaveMessage | FileSaveAsMessage
  | SettingsGetMessage | SettingsPutMessage | RecentFilesMessage
  | SessionSaveMessage
  | FormatTextMessage
  | ReadImageMessage
  | ImagePasteMessage
  | BackupSaveMessage | ReadBackupMessage | ClearBackupsMessage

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
/** 启动期会话下发（init 后紧随；null = 无可恢复会话） */
export interface SessionRestoreMessage { t: 'sessionRestore'; session: SessionPayload | null }
/** 格式化结果：成功无 error 字段；失败 error 为错误信息且 text 为空串 */
export interface FormattedMessage {
  t: 'formatted'
  format: FormatKind
  action: FormatAction
  text: string
  error?: string
}
/** 图片读取结果（P3 预览）：成功无 error 字段、dataUrl = data:<mime>;base64,…；失败 dataUrl 为空串 */
export interface ImageDataMessage {
  t: 'imageData'
  path: string
  dataUrl: string
  error?: string
}
/** 截图粘贴成功（P3）：path = 相对 md 目录的引用路径（'/' 分隔，可直接入 Markdown） */
export interface ImagePastedMessage { t: 'imagePasted'; path: string }
/** 截图粘贴失败（P3）：error 为用户可读提示（未保存标签 / 无法识别格式 / IO 失败等） */
export interface ImagePasteFailedMessage { t: 'imagePasteFailed'; error: string }
/** 崩溃恢复候选（P3 Task 5）：启动期紧随 sessionRestore 下发（无候选不下发）；
 * bak = 备份文件名（诊断用），恢复流程只消费 path */
export interface RecoveryCandidatesMessage {
  t: 'recoveryCandidates'
  files: { path: string; bak: string }[]
}
/** 备份文本回包（P3 Task 5）：成功无 error 字段；失败 text 为空串 */
export interface BackupContentMessage {
  t: 'backupContent'
  path: string
  text: string
  error?: string
}

export type HostMessage =
  | InitMessage | EchoReplyMessage
  | FileOpenedMessage | FileOpenCancelledMessage | FileSavedMessage | FileIOErrorMessage
  | SettingsLoadedMessage | RecentFilesListMessage
  | SessionRestoreMessage
  | FormattedMessage
  | ImageDataMessage
  | ImagePastedMessage | ImagePasteFailedMessage
  | RecoveryCandidatesMessage | BackupContentMessage

/* ---------- 类型守卫 / 解析 ---------- */

const HOST_TYPES: ReadonlySet<string> = new Set([
  'init', 'echoReply',
  'fileOpened', 'fileOpenCancelled', 'fileSaved', 'fileIOError',
  'settingsLoaded', 'recentFiles',
  'sessionRestore',
  'formatted',
  'imageData',
  'imagePasted', 'imagePasteFailed',
  'recoveryCandidates', 'backupContent',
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
    case 'sessionRestore': {
      // null = 无会话（合法）；非 null 且形状非法 → 整条消息忽略
      if (o.session === null) return { t: 'sessionRestore', session: null }
      const session = parseSessionPayload(o.session)
      return session === null ? null : { t: 'sessionRestore', session }
    }
    case 'formatted':
      return typeof o.format === 'string' && typeof o.action === 'string' && typeof o.text === 'string'
        && (o.error === undefined || typeof o.error === 'string')
        ? {
            t: 'formatted',
            format: o.format as FormatKind,
            action: o.action as FormatAction,
            text: o.text,
            error: o.error,
          }
        : null
    case 'imageData':
      return typeof o.path === 'string' && typeof o.dataUrl === 'string'
        && (o.error === undefined || typeof o.error === 'string')
        ? { t: 'imageData', path: o.path, dataUrl: o.dataUrl, error: o.error }
        : null
    case 'imagePasted':
      return typeof o.path === 'string' ? { t: 'imagePasted', path: o.path } : null
    case 'imagePasteFailed':
      return typeof o.error === 'string' ? { t: 'imagePasteFailed', error: o.error } : null
    case 'recoveryCandidates':
      return Array.isArray(o.files)
        && o.files.every((f) => typeof f === 'object' && f !== null
          && typeof (f as Record<string, unknown>).path === 'string'
          && typeof (f as Record<string, unknown>).bak === 'string')
        ? {
            t: 'recoveryCandidates',
            files: o.files as { path: string; bak: string }[],
          }
        : null
    case 'backupContent':
      return typeof o.path === 'string' && typeof o.text === 'string'
        && (o.error === undefined || typeof o.error === 'string')
        ? { t: 'backupContent', path: o.path, text: o.text, error: o.error }
        : null
  }
}

/** 会话载荷校验：逐标签校验形状（path 可为 null），非法返回 null */
function parseSessionPayload(v: unknown): SessionPayload | null {
  if (v === null) return null
  if (!isObject(v) || !Array.isArray(v.tabs) || typeof v.active !== 'number') return null
  const tabs: SessionTabPayload[] = []
  for (const tab of v.tabs) {
    if (
      !isObject(tab) || (tab.path !== null && typeof tab.path !== 'string')
      || typeof tab.text !== 'string' || typeof tab.encoding !== 'string'
      || typeof tab.format !== 'string' || typeof tab.dirty !== 'boolean'
    ) {
      return null
    }
    tabs.push({
      path: tab.path as string | null,
      text: tab.text,
      encoding: tab.encoding,
      format: tab.format,
      dirty: tab.dirty,
    })
  }
  return { tabs, active: v.active }
}
