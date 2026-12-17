/* 编辑器域：文件 IO/设置/会话/格式化/备份/图片/缓存/便携/工作区/跨文件查找替换/运行命令/文件对比 */

import type { Connector, Rule } from '../../find/engine'
import type { MeetingSettings } from './meeting'
import { isObject } from './shared'

/** 可自定义快捷键的动作（键位表 keyFor 消费；与 App.vue 全局分发表对应）。
 * 行操作/列模式/注释/大小写/行变换走 IDEA 键位（Ctrl+D/Ctrl+Y/Alt+Shift+↑↓/
 * Alt+Shift+Insert/Ctrl+⇧U/L/T/Alt+Shift+S/D/R/E/T），捕获期分发见 App.vue。
 * columnSelect 为滚轮组合绑定（默认 Alt+滚轮，主键 Wheel；键盘事件不可达，
 * 仅 EditorHost 滚轮捕获与设置面板滚轮录制消费） */
export type KeyAction =
  | 'save' | 'saveAs' | 'open' | 'newFile' | 'find' | 'searchFiles'
  | 'formatDocument'
  | 'settings' | 'preview'
  | 'columnMode' | 'wordWrap'
  | 'columnSelect'
  | 'copyLine' | 'deleteLine' | 'moveLineUp' | 'moveLineDown'
  | 'lineComment' | 'blockComment'
  | 'upper' | 'lower' | 'titlecase'
  | 'sortAsc' | 'sortDesc' | 'dedup' | 'rmEmpty' | 'transpose'

/** 快捷键绑定表（值如 "Ctrl+Alt+J"，规范形见 ui/src/keys.ts；空串 = 无快捷键） */
export type KeyBindings = Record<KeyAction, string>

/** 主题三值（护眼 green 为浅色系第三底座；P4 后迭代） */
export type ThemeName = 'light' | 'dark' | 'green'

/** editor 设置子树（键值由前端定义；settingsPut 时宿主整体替换，须全量发送）：
 * fontFamily 字体、fontSize 字号、lineHeight 行高倍率（1.0/1.2/1.5/2.0 四档）、theme 主题
 * （P3，ThemeName 三值：'light' | 'dark' | 'green'）、autosave 自动保存、keys 快捷键表（P2 Task 5）、
 * autoLoadRemoteImages 预览远程图片直载（P3）、largeFileMB 大文件阈值（P3 Task 6，MB）、
 * locale 界面语言（P4，'zh' | 'en'）、cjkFontFamily 中文字体（P4，栈中 CJK 字形回退源）、
 * uiFontFamily / uiFontSize 界面字体（P4，chrome 层：菜单/标签/状态栏/对话框，CSS 变量驱动）、
 * diagLog 诊断日志（宿主 diag.log 写盘门控，保存即生效；env CRABPAD_DIAG=1 优先强制开）、
 * crosshair 鼠标悬停十字阴影（P4 后迭代，默认开；阴影严格落在鼠标所在行/列） */
export interface EditorSettings {
  /** 部分合并语义：applyEditor 逐字段校验合并，缺省保持现值 */
  meeting?: Partial<MeetingSettings>
  fontFamily?: string
  /** 中文字体（编辑区 CJK 字形回退源；ASCII 恒走等宽 fontFamily 保步进一致） */
  cjkFontFamily?: string
  /** 界面字体家族（chrome 层；默认微软雅黑） */
  uiFontFamily?: string
  /** 界面字号（chrome 层，12-16 钳位；默认 13） */
  uiFontSize?: number
  fontSize?: number
  lineHeight?: number
  theme?: ThemeName
  autosave?: AutosaveSettings
  keys?: KeyBindings
  autoLoadRemoteImages?: boolean
  largeFileMB?: number
  /** JS 堆上限 MB（webhost 启动参数注入 --max-old-space-size；0 = 不限。重启生效） */
  jsHeapMB?: number
  locale?: 'zh' | 'en'
  /** 列模式（P4：编辑器 columnSelection，全局编辑器状态，非 per-tab） */
  columnMode?: boolean
  /** 自动换行（P4：列模式期间被强制 off，退出恢复） */
  wordWrap?: boolean
  /** 彩虹括号（编辑器 bracketPairColorization；仅对有括号文法的语言生效——
   * json/css/html/js/xml 等，sql/markdown/plaintext 无括号文法不显示） */
  rainbowBrackets?: boolean
  /** 诊断日志（宿主 diag.log 写盘门控；默认关，env CRABPAD_DIAG=1 优先强制开） */
  diagLog?: boolean
  /** 低内存模式（宿主启动追加 --disable-gpu 禁 GPU 合成，空闲省 ~60MB；滚动改软件光栅。重启生效） */
  lowMemory?: boolean
  /** 鼠标悬停十字阴影（P4 后迭代：横向整行 + 纵向鼠标所在列字符格底色） */
  crosshair?: boolean
  /** 插件主题 id（P-C：'' = 无插件主题；插件 themes 声明，View 菜单「插件主题」选择） */
  pluginTheme?: string
  /** 会议存储目录（M1 会议纪要：会议记录落盘根目录；空 = 数据根\meetings。
   * 宿主每次建会读取，改后即建会生效，无需重启） */
  meetingStorageDir?: string
}

/** 自动保存配置（P2 Task 3）：间隔秒内 = 会话快照落盘 + 脏文件写回 */
export interface AutosaveSettings {
  enabled: boolean
  intervalSec: number
}

/** 会话快照单标签（path=null 表示未保存的临时标签，内容只存在于快照中；
 * bom = 内存 BOM 标志，随保存落盘语义往返） */
export interface SessionTabPayload {
  path: string | null
  text: string
  encoding: string
  format: string
  dirty: boolean
  bom: boolean
}

/** 会话快照（sessionSave 上行 / sessionRestore 下行同形） */
export interface SessionPayload {
  tabs: SessionTabPayload[]
  active: number
}

/** 格式化目标格式（formatText 上行 / formatted 下行同枚举；与 src/bridge.rs 白名单一致） */
export type FormatKind = 'json' | 'sql' | 'markdown' | 'xml'

/** 格式化动作（minify/escape/unescape 仅对 json 合法：escape 压缩并转 JSON 字符串字面量，unescape 为其逆） */
export type FormatAction = 'format' | 'minify' | 'escape' | 'unescape'

/* ---------- Client → Host ---------- */

/** 无 path = 宿主弹系统打开对话框 */
export interface FileOpenMessage { t: 'fileOpen'; path?: string; log?: Pick<LogViewRequest, 'viewId' | 'requestId'> }
/** encoding 省略 = UTF-8 无 BOM；force = 原路径文件丢失确认后重建（宿主对未带 force
 * 且文件不存在的保存回 fileSaveMissing，不写盘）；bom 显式决定是否写 BOM
 * （省略 = 旧语义：显式编码视为保留打开时 BOM 现状） */
export interface FileSaveMessage { t: 'fileSave'; path: string; text: string; encoding?: string; force?: true; bom?: boolean }
/** 另存为（宿主弹保存对话框），回包 fileSaved 携带新路径；bom 语义同 fileSave */
export interface FileSaveAsMessage { t: 'fileSaveAs'; text: string; encoding?: string; bom?: boolean }
/** 按指定编码重读文件（编码转换「以…重读」；不做自动检测），回包 fileReopened
 * （text 已按目标编码解码；encoding = 目标编码名；bom = 目标编码下的 BOM 判定） */
export interface FileReinterpretMessage { t: 'fileReinterpret'; path: string; encoding: string }
export interface SettingsGetMessage { t: 'settingsGet' }
export interface SettingsPutMessage { t: 'settingsPut'; editor: EditorSettings }
export interface RecentFilesMessage { t: 'recentFiles' }
/** 会话快照落盘（定时 tick + 退出前；宿主写 session.json，无需回包） */
export interface SessionSaveMessage { t: 'sessionSave'; tabs: SessionTabPayload[]; active: number }
/** 格式化请求（宿主 lang.rs 执行，回包 formatTextResp；reqId 前端生成正整数，多路复用关联） */
export interface FormatTextReqMessage { t: 'formatTextReq'; reqId: number; format: FormatKind; action: FormatAction; text: string }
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
/** 大文件行窗口读取（P3 Task 6）：encoding 来自 fileLarge 嗅探；宿主回 linesRead */
export interface ReadLinesMessage {
  t: 'readLines'
  path: string
  encoding: string
  startLine: number
  count: number
  log?: LogViewRequest
}
/** 大文件切片写回（P3 Task 6）：替换原文件 [startLine, endLine]（1-based 闭区间）；
 * 宿主回 sliceSaved / fileIOError(op="slice") */
export interface WriteSliceMessage {
  t: 'writeSlice'
  path: string
  encoding: string
  startLine: number
  endLine: number
  totalLinesBefore: number
  text: string
}
/** 大文件流式全文查找（P3 Task 6，P4 后台化）：条件语义与 find/engine.ts 一致；
 * seq = 本次查询序号（递增，使宿主侧在途旧查询失效）；
 * 宿主后台线程回 searchProgress（进度）/ searchResult（增量批次 + 终包） */
export interface SearchFileMessage {
  t: 'searchFile'
  seq: number
  path: string
  encoding: string
  conditions: { connector: Connector | null; rule: Rule; text: string; caseSensitive: boolean }[]
}
/** 取消在途查找；省略 scope 时取消大文件查找，inFiles 时按 previewId 取消跨文件扫描。 */
export interface SearchCancelMessage { t: 'searchCancel'; scope?: 'inFiles' | 'logs'; previewId?: number }
/** 命中行提取（查找面板「导出命中行」）：条件语义同 searchFile；宿主后台流式复扫，
 * 收集命中行全文（行数 10000 + 字符 800 万双上限截断）→ searchExtractResult 回包 */
export interface SearchFileExtractMessage {
  t: 'searchFileExtract'
  path: string
  encoding: string
  conditions: { connector: Connector | null; rule: Rule; text: string; caseSensitive: boolean }[]
}
/** 缓存信息查询（P3 Task 7；宿主回 cacheInfoResult） */
export interface CacheInfoMessage { t: 'cacheInfo' }
/** 设置缓存位置（P3 Task 7，绝对路径；宿主回 cacheSetDone，重启生效） */
export interface CacheSetUdfMessage { t: 'cacheSetUdf'; path: string }
/** 浏览缓存目录（P3 Task 7，弹系统对话框；宿主回 cachePicked，path=null = 取消） */
export interface CacheBrowseMessage { t: 'cacheBrowse' }
/** 计划下次启动清理缓存（P3 Task 7；宿主回 cacheCleanScheduled） */
export interface CacheCleanMessage { t: 'cacheClean' }
/** 便携模式切换（P3 Task 7；宿主回 portableSetDone，重启生效） */
export interface PortableSetMessage { t: 'portableSet'; enabled: boolean }
/** 打开工作区（P4：宿主弹目录选择对话框，回 workspaceRoot；null = 取消） */
export interface WorkspaceOpenMessage { t: 'workspaceOpen' }
/** 查询最近工作区列表（P4 后迭代；宿主回 recentWorkspacesList） */
export interface RecentWorkspacesMessage { t: 'recentWorkspaces' }
/** 打开指定最近工作区（P4 后迭代；宿主校验目录后回 workspaceRoot，null = 目录不存在） */
export interface WorkspaceOpenPathMessage { t: 'workspaceOpenPath'; path: string }
/** 从最近工作区列表移除记录（P4 后迭代；仅删记录，宿主回 recentWorkspacesList） */
export interface WorkspaceRemoveMessage { t: 'workspaceRemove'; path: string }
/** 设置/清除工作区别名（P4 后迭代）：alias trim 后空串 = 清除别名、超 64 字符宿主拒绝
 * （静默仍回列表）；路径须在最近工作区列表内；宿主回 recentWorkspacesList */
export interface WorkspaceAliasSetMessage { t: 'workspaceAliasSet'; path: string; alias: string }
/** 列目录一层（P4 工作区懒加载展开；宿主回 workspaceEntries） */
export interface WorkspaceListMessage { t: 'workspaceList'; path: string }
/** 通用目录选择（P4 查找面板浏览按钮；宿主回 folderPicked，null = 取消） */
export interface PickFolderMessage { t: 'pickFolder' }
/** 跨文件查找（P4；filters = 通配模式列表（空 = 全部）；宿主回 searchInFilesResult） */
export interface SearchInFilesMessage {
  t: 'searchInFiles'
  previewId?: number
  root: string
  pattern: string
  caseSensitive: boolean
  wholeWord: boolean
  filters: string[]
  log?: LogViewRequest
}
/** 跨文件替换（P4；载荷语义同 searchInFiles + replacement；宿主回 replaceInFilesResult） */
export interface ReplaceInFilesMessage {
  t: 'replaceInFiles'
  previewId: number
  root: string
  pattern: string
  replacement: string
  caseSensitive: boolean
  wholeWord: boolean
  filters: string[]
}
/** 运行外部命令（P4 运行菜单；宏替换由前端完成；宿主回 runCommandResult） */
export interface RunCommandMessage { t: 'runCommand'; command: string }
/** 选择对比目标文件（P4 文件对比；宿主弹文件对话框，回 diffLoaded / diffCancelled） */
export interface DiffPickMessage { t: 'diffPick' }

export type EditorClientMessage =
  | FileOpenMessage | FileSaveMessage | FileSaveAsMessage | FileReinterpretMessage
  | SettingsGetMessage | SettingsPutMessage | RecentFilesMessage
  | SessionSaveMessage
  | FormatTextReqMessage
  | ReadImageMessage
  | ImagePasteMessage
  | BackupSaveMessage | ReadBackupMessage | ClearBackupsMessage
  | ReadLinesMessage | WriteSliceMessage | SearchFileMessage | SearchCancelMessage | SearchFileExtractMessage
  | CacheInfoMessage | CacheSetUdfMessage | CacheBrowseMessage | CacheCleanMessage | PortableSetMessage
  | WorkspaceOpenMessage | WorkspaceListMessage | PickFolderMessage
  | RecentWorkspacesMessage | WorkspaceOpenPathMessage | WorkspaceRemoveMessage
  | WorkspaceAliasSetMessage
  | SearchInFilesMessage | ReplaceInFilesMessage | RunCommandMessage | DiffPickMessage

/* ---------- Host → Client ---------- */

/** 文件打开成功（format 为宿主识别名，如 "JSON"/"Markdown"/"纯文本"；bom = 头部检出 BOM，
 * 旧宿主缺省归 false） */
export interface FileOpenedMessage { t: 'fileOpened'; path: string; text: string; encoding: string; format: string; bom: boolean }
/** 按指定编码重读完成（编码转换「以…重读」）：形状同 fileOpened，但 encoding = 目标编码名、
 * bom = 目标编码下的 BOM 判定（宿主按目标编码查 BOM 头，GBK 恒 false）；旧宿主缺省归 false */
export interface FileReopenedMessage { t: 'fileReopened'; path: string; text: string; encoding: string; format: string; bom: boolean }
/** 打开对话框被取消 */
export interface FileOpenCancelledMessage { t: 'fileOpenCancelled' }
export interface FileSavedMessage { t: 'fileSaved'; path: string }
/** 保存守卫（P3 后迭代）：原路径文件不存在（被移动/删除）且未带 force——前端确认
 * 是否仍保存到原路径（确认后 force 重建）；自动保存场景静默跳过保持 dirty */
export interface FileSaveMissingMessage { t: 'fileSaveMissing'; path: string }
/** op: "open" | "save" | "saveAs" */
export interface FileIOErrorMessage { t: 'fileIOError'; op: string; error: string }
export interface SettingsLoadedMessage { t: 'settingsLoaded'; editor: EditorSettings }
export interface RecentFilesListMessage { t: 'recentFiles'; files: string[] }
/** 最近工作区列表（P4 后迭代；paths 置顶最新；aliases = path→别名映射，仅含已设项，
 * 空映射时宿主省略键 → 前端缺省 undefined） */
export interface RecentWorkspacesListMessage { t: 'recentWorkspacesList'; paths: string[]; aliases?: Record<string, string> }
/** 启动期会话下发（init 后紧随；null = 无可恢复会话） */
export interface SessionRestoreMessage { t: 'sessionRestore'; session: SessionPayload | null }
/** 格式化结果回包（reqId 关联）：成功无 error 字段；失败 text 为空串、error 为错误信息 */
export interface FormatTextRespMessage {
  t: 'formatTextResp'
  reqId: number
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
/** 大文件通知（P3 Task 6）：fileOpen 遇超阈值文件以此代替 fileOpened——
 * 前端进入只读窗口模式（tab.large），按需 readLines 分窗加载 */
export interface FileLargeMessage {
  t: 'fileLarge'
  path: string
  sizeBytes: number
  encoding: string
  format: string
  bom: boolean
}
/** 独立日志视图复用现有命令；坐标属于虚拟拼接，不得写入编辑器 model。 */
export interface LogSourceInfo {
  path: string
  encoding: string
  totalLines: number
  startLine: number
  modifiedMs: number
  version?: number
  error?: string
}
export interface LogRow {
  path: string
  line: number
  globalLine: number
  text: string
  truncated: boolean
}
export interface LogViewReply {
  viewId: number
  requestId: number
  sources: LogSourceInfo[]
  rows: LogRow[]
  done: boolean
  error?: string
  truncated?: boolean
  resetPaths?: string[]
  anchorLine?: number
}
export interface LogViewRequest {
  viewId: number
  requestId: number
  paths: string[]
  action?: 'window' | 'tail' | 'discover' | 'close'
  order?: 'selected' | 'name' | 'modified'
  anchor?: { path: string; line: number; offset?: number }
  regularExpression?: boolean
  after?: { path: string; totalLines: number; version?: number }[]
}

function isLogViewReply(raw: unknown): raw is LogViewReply {
  if (typeof raw !== 'object' || raw === null) return false
  const o = raw as Record<string, unknown>
  const positive = (v: unknown): boolean => typeof v === 'number' && Number.isSafeInteger(v) && v > 0
  const nonnegative = (v: unknown): boolean => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0
  const textError = (v: unknown): boolean => v === undefined || typeof v === 'string'
  return positive(o.viewId) && positive(o.requestId) && typeof o.done === 'boolean' && textError(o.error)
    && (o.truncated === undefined || typeof o.truncated === 'boolean')
    && (o.anchorLine === undefined || positive(o.anchorLine))
    && (o.resetPaths === undefined || Array.isArray(o.resetPaths) && o.resetPaths.length <= 128
      && o.resetPaths.every((path: unknown) => typeof path === 'string' && path !== ''))
    && Array.isArray(o.sources) && o.sources.length <= 128 && o.sources.every((v: unknown) => {
      if (typeof v !== 'object' || v === null) return false
      const s = v as Record<string, unknown>
      return typeof s.path === 'string' && typeof s.encoding === 'string' && nonnegative(s.totalLines)
        && positive(s.startLine) && nonnegative(s.modifiedMs) && textError(s.error)
        && (s.version === undefined || positive(s.version))
    })
    && Array.isArray(o.rows) && o.rows.length <= 10000 && o.rows.every((v: unknown) => {
      if (typeof v !== 'object' || v === null) return false
      const r = v as Record<string, unknown>
      return typeof r.path === 'string' && positive(r.line) && positive(r.globalLine)
        && typeof r.text === 'string' && typeof r.truncated === 'boolean'
    })
}

/** 行窗口回包（P3 Task 6）：startLine/count 为实际服务值；totalLines 供占位范围计算 */
export interface LinesReadMessage {
  t: 'linesRead'
  path: string
  startLine: number
  count: number
  totalLines: number
  text: string
  log?: LogViewReply
}
/** 流式查找进度（P4 后台化，2026-09-21 进度条重做）：scannedLines = 已扫行数；
 * hits = 累计命中数；scannedBytes/totalBytes = 已扫字节/文件总字节（旧宿主缺省容忍，
 * 前端进度条按字节比例画真实百分比） */
export interface SearchProgressMessage {
  t: 'searchProgress'
  path: string
  seq: number
  scannedLines: number
  hits: number
  scannedBytes?: number
  totalBytes?: number
}
/** 流式查找回包（P3 Task 6，P4 后台化增量）：lines = 本批新增命中行号（1-based 升序）；
 * done=false 为增量批次（先到先跳）；done=true 为终包（truncated = 超 10000 截断） */
export interface SearchResultMessage {
  t: 'searchResult'
  path: string
  seq: number
  lines: number[]
  truncated: boolean
  done: boolean
}
/** 命中行提取回包（「导出命中行」）：text = 命中行按文件序拼接（无尾随换行）；
 * hits = 提取行数；truncated = 达行数/字符上限截断（导出文档为部分结果） */
export interface SearchExtractResultMessage {
  t: 'searchExtractResult'
  path: string
  text: string
  hits: number
  truncated: boolean
}
/** 切片写回成功（P3 Task 6）：totalLines = 写回后新总行数（刷新切片映射与只读窗口） */
export interface SliceSavedMessage {
  t: 'sliceSaved'
  path: string
  totalLines: number
}
/** 缓存信息（P3 Task 7）：udfPath = 设置值（null = 默认）；sizeBytes 为当前生效 UDF
 * 递归体积（-1 = 未知，超 5 万文件）；portable 为 marker 权威判定；
 * restartNeeded = 缓存设置已变更待重启 */
export interface CacheInfoResultMessage {
  t: 'cacheInfoResult'
  udfPath: string | null
  sizeBytes: number
  portable: boolean
  restartNeeded: boolean
}
/** 缓存位置设置结果（P3 Task 7）：成功无 error 且 restartNeeded=true；失败附 error */
export interface CacheSetDoneMessage { t: 'cacheSetDone'; restartNeeded: boolean; error?: string }
/** 目录选择结果（P3 Task 7）：path = null 表示取消 */
export interface CachePickedMessage { t: 'cachePicked'; path: string | null }
/** 清理已计划（P3 Task 7）：下次启动时在 WebHost 创建前清空 UDF 内容 */
export interface CacheCleanScheduledMessage { t: 'cacheCleanScheduled' }
/** 便携模式切换结果（P3 Task 7）：成功无 error 且 restartNeeded=true；失败附 error */
export interface PortableSetDoneMessage { t: 'portableSetDone'; restartNeeded: boolean; error?: string }
/** 工作区根目录选择结果（P4）：path = null 表示取消 */
export interface WorkspaceRootMessage { t: 'workspaceRoot'; path: string | null }
/** 目录条目回包（P4 工作区侧栏）：成功无 error 字段；失败 entries 为空 + error */
export interface WorkspaceEntriesMessage {
  t: 'workspaceEntries'
  path: string
  entries: { name: string; dir: boolean; size: number }[]
  error?: string
}
/** 通用目录选择结果（P4）：path = null 表示取消 */
export interface FolderPickedMessage { t: 'folderPicked'; path: string | null }
/** 跨文件查找结果（P4）：results = [{path, hits: [{line, text}]}]；
 * truncated = 超 2000 命中截断；scanned/skipped = 扫描与跳过（二进制/超限）文件数 */
export interface SearchInFilesResultMessage {
  t: 'searchInFilesResult'
  previewId?: number
  results: { path: string; occurrences?: number; hits: { line: number; text: string }[] }[]
  truncated: boolean
  scanned: number
  skipped: number
  error?: string
  log?: LogViewReply
}
/** 跨文件替换结果（P4）：errors = 逐文件失败信息（部分成功语义） */
export interface ReplaceInFilesResultMessage {
  t: 'replaceInFilesResult'
  previewId?: number
  files: number
  replacements: number
  errors: string[]
  error?: string
}
/** 运行外部命令结果（P4）：成功 ok=true；失败附 error */
export interface RunCommandResultMessage { t: 'runCommandResult'; ok: boolean; error?: string }
/** 对比目标读取完成（P4 文件对比）：形状同 fileOpened，但不建标签——前端挂活动标签 diffTarget */
export interface DiffLoadedMessage { t: 'diffLoaded'; path: string; text: string; encoding: string; format: string }
/** 对比文件选择取消（P4 文件对比） */
export interface DiffCancelledMessage { t: 'diffCancelled' }

export type EditorHostMessage =
  | FileOpenedMessage | FileOpenCancelledMessage | FileSavedMessage | FileSaveMissingMessage
  | FileReopenedMessage
  | FileIOErrorMessage
  | SettingsLoadedMessage | RecentFilesListMessage
  | RecentWorkspacesListMessage
  | SessionRestoreMessage
  | FormatTextRespMessage
  | ImageDataMessage
  | ImagePastedMessage | ImagePasteFailedMessage
  | RecoveryCandidatesMessage | BackupContentMessage
  | FileLargeMessage | LinesReadMessage | SearchProgressMessage | SearchResultMessage | SliceSavedMessage
  | SearchExtractResultMessage
  | CacheInfoResultMessage | CacheSetDoneMessage | CachePickedMessage
  | CacheCleanScheduledMessage | PortableSetDoneMessage
  | WorkspaceRootMessage | WorkspaceEntriesMessage | FolderPickedMessage
  | SearchInFilesResultMessage | ReplaceInFilesResultMessage | RunCommandResultMessage
  | DiffLoadedMessage | DiffCancelledMessage

export const EDITOR_HOST_TYPES: readonly string[] = [
  'fileOpened', 'fileOpenCancelled', 'fileSaved', 'fileSaveMissing', 'fileIOError',
  'fileReopened',
  'settingsLoaded', 'recentFiles', 'recentWorkspacesList',
  'sessionRestore',
  'formatTextResp',
  'imageData',
  'imagePasted', 'imagePasteFailed',
  'recoveryCandidates', 'backupContent',
  'fileLarge', 'linesRead', 'searchProgress', 'searchResult', 'sliceSaved', 'searchExtractResult',
  'cacheInfoResult', 'cacheSetDone', 'cachePicked', 'cacheCleanScheduled', 'portableSetDone',
  'workspaceRoot', 'workspaceEntries', 'folderPicked',
  'searchInFilesResult', 'replaceInFilesResult', 'runCommandResult',
  'diffLoaded', 'diffCancelled',
]

/** 编辑器域宿主消息解析（字段校验失败返回 null） */
export function parseEditorHostMessage(o: Record<string, unknown>): EditorHostMessage | null {
  switch (o.t) {
    case 'fileOpened':
      return typeof o.path === 'string' && typeof o.text === 'string'
        && typeof o.encoding === 'string' && typeof o.format === 'string'
        && (o.bom === undefined || typeof o.bom === 'boolean')
        ? { t: 'fileOpened', path: o.path, text: o.text, encoding: o.encoding, format: o.format, bom: o.bom === true }
        : null
    case 'fileReopened':
      // 形状同 fileOpened（编码 = 目标编码名）；bom 缺省归 false（旧宿主兼容口径）
      return typeof o.path === 'string' && typeof o.text === 'string'
        && typeof o.encoding === 'string' && typeof o.format === 'string'
        && (o.bom === undefined || typeof o.bom === 'boolean')
        ? { t: 'fileReopened', path: o.path, text: o.text, encoding: o.encoding, format: o.format, bom: o.bom === true }
        : null
    case 'fileOpenCancelled':
      return { t: 'fileOpenCancelled' }
    case 'fileSaved':
      return typeof o.path === 'string' ? { t: 'fileSaved', path: o.path } : null
    case 'fileSaveMissing':
      return typeof o.path === 'string' ? { t: 'fileSaveMissing', path: o.path } : null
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
    case 'recentWorkspacesList': {
      // aliases 缺省合法（宿主空映射省略键）；存在但非对象 / 值非全字符串 →
      // 降级为仅 paths（不整条拒绝，防御宿主异常载荷不崩溃）
      let aliases: Record<string, string> | undefined
      if (isObject(o.aliases)) {
        const m: Record<string, string> = {}
        let ok = true
        for (const [k, val] of Object.entries(o.aliases)) {
          if (typeof val !== 'string') {
            ok = false
            break
          }
          m[k] = val
        }
        if (ok) aliases = m
      }
      return Array.isArray(o.paths) && o.paths.every((p) => typeof p === 'string')
        ? { t: 'recentWorkspacesList', paths: o.paths as string[], aliases }
        : null
    }
    case 'sessionRestore': {
      // null = 无会话（合法）；非 null 且形状非法 → 整条消息忽略
      if (o.session === null) return { t: 'sessionRestore', session: null }
      const session = parseSessionPayload(o.session)
      return session === null ? null : { t: 'sessionRestore', session }
    }
    case 'formatTextResp':
      return typeof o.reqId === 'number' && typeof o.text === 'string'
        && (o.error === undefined || typeof o.error === 'string')
        ? { t: 'formatTextResp', reqId: o.reqId, text: o.text, error: o.error }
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
    case 'fileLarge':
      return typeof o.path === 'string' && typeof o.sizeBytes === 'number'
        && typeof o.encoding === 'string' && typeof o.format === 'string'
        && (o.bom === undefined || typeof o.bom === 'boolean')
        ? {
            t: 'fileLarge',
            path: o.path,
            sizeBytes: o.sizeBytes,
            encoding: o.encoding,
            format: o.format,
            bom: o.bom === true,
          }
        : null
    case 'linesRead':
      return typeof o.path === 'string' && typeof o.startLine === 'number'
        && typeof o.count === 'number' && typeof o.totalLines === 'number'
        && typeof o.text === 'string' && (o.log === undefined || isLogViewReply(o.log))
        ? {
            t: 'linesRead',
            path: o.path,
            startLine: o.startLine,
            count: o.count,
            totalLines: o.totalLines,
            text: o.text,
            ...(o.log === undefined ? {} : { log: o.log as LogViewReply }),
          }
        : null
    case 'searchProgress': {
      // scannedBytes/totalBytes = 已扫字节/文件总字节（2026-09-21 扫描进度条；
      // 旧宿主缺省合法——非 number 时不置键，保持容错不整条拒绝）
      if (typeof o.path !== 'string' || typeof o.seq !== 'number'
        || typeof o.scannedLines !== 'number' || typeof o.hits !== 'number') return null
      const sp: SearchProgressMessage = {
        t: 'searchProgress', path: o.path, seq: o.seq,
        scannedLines: o.scannedLines, hits: o.hits,
      }
      if (typeof o.scannedBytes === 'number') sp.scannedBytes = o.scannedBytes
      if (typeof o.totalBytes === 'number') sp.totalBytes = o.totalBytes
      return sp
    }
    case 'searchResult':
      return typeof o.path === 'string' && typeof o.seq === 'number' && Array.isArray(o.lines)
        && o.lines.every((l) => typeof l === 'number')
        && typeof o.truncated === 'boolean' && typeof o.done === 'boolean'
        ? {
            t: 'searchResult',
            path: o.path,
            seq: o.seq,
            lines: o.lines as number[],
            truncated: o.truncated,
            done: o.done,
          }
        : null
    case 'sliceSaved':
      return typeof o.path === 'string' && typeof o.totalLines === 'number'
        ? { t: 'sliceSaved', path: o.path, totalLines: o.totalLines }
        : null
    case 'searchExtractResult':
      return typeof o.path === 'string' && typeof o.text === 'string'
        && typeof o.hits === 'number' && typeof o.truncated === 'boolean'
        ? { t: 'searchExtractResult', path: o.path, text: o.text, hits: o.hits, truncated: o.truncated }
        : null
    case 'cacheInfoResult':
      return (o.udfPath === null || typeof o.udfPath === 'string') && typeof o.sizeBytes === 'number'
        && typeof o.portable === 'boolean' && typeof o.restartNeeded === 'boolean'
        ? { t: 'cacheInfoResult', udfPath: o.udfPath, sizeBytes: o.sizeBytes, portable: o.portable, restartNeeded: o.restartNeeded }
        : null
    case 'cacheSetDone':
    case 'portableSetDone':
      return typeof o.restartNeeded === 'boolean' && (o.error === undefined || typeof o.error === 'string')
        ? { t: o.t, restartNeeded: o.restartNeeded, error: o.error } as CacheSetDoneMessage | PortableSetDoneMessage
        : null
    case 'cachePicked':
      return o.path === null || typeof o.path === 'string'
        ? { t: 'cachePicked', path: o.path }
        : null
    case 'cacheCleanScheduled':
      return { t: 'cacheCleanScheduled' }
    case 'workspaceRoot':
      return o.path === null || typeof o.path === 'string'
        ? { t: 'workspaceRoot', path: o.path }
        : null
    case 'folderPicked':
      return o.path === null || typeof o.path === 'string'
        ? { t: 'folderPicked', path: o.path }
        : null
    case 'workspaceEntries':
      return typeof o.path === 'string' && Array.isArray(o.entries)
        && o.entries.every((e) => typeof e === 'object' && e !== null
          && typeof (e as Record<string, unknown>).name === 'string'
          && typeof (e as Record<string, unknown>).dir === 'boolean'
          && typeof (e as Record<string, unknown>).size === 'number')
        && (o.error === undefined || typeof o.error === 'string')
        ? {
            t: 'workspaceEntries',
            path: o.path,
            entries: o.entries as { name: string; dir: boolean; size: number }[],
            error: o.error,
          }
        : null
    case 'searchInFilesResult':
      return Array.isArray(o.results) && typeof o.truncated === 'boolean'
        && (o.log === undefined || isLogViewReply(o.log))
        && (o.previewId === undefined || (typeof o.previewId === 'number' && Number.isSafeInteger(o.previewId) && o.previewId > 0))
        && typeof o.scanned === 'number' && typeof o.skipped === 'number'
        && o.results.every((r) => typeof r === 'object' && r !== null
          && typeof (r as Record<string, unknown>).path === 'string'
          && (r.occurrences === undefined || (Number.isSafeInteger(r.occurrences) && r.occurrences > 0))
          && Array.isArray((r as Record<string, unknown>).hits)
          && ((r as Record<string, unknown>).hits as unknown[]).every((h) => typeof h === 'object' && h !== null
            && typeof (h as Record<string, unknown>).line === 'number'
            && typeof (h as Record<string, unknown>).text === 'string'))
        && (o.error === undefined || typeof o.error === 'string')
        ? {
            t: 'searchInFilesResult',
            previewId: o.previewId,
            results: o.results as SearchInFilesResultMessage['results'],
            truncated: o.truncated,
            scanned: o.scanned,
            skipped: o.skipped,
            error: o.error,
            ...(o.log === undefined ? {} : { log: o.log as LogViewReply }),
          }
        : null
    case 'replaceInFilesResult':
      return typeof o.files === 'number' && typeof o.replacements === 'number'
        && (o.previewId === undefined || (typeof o.previewId === 'number' && Number.isSafeInteger(o.previewId) && o.previewId > 0))
        && Array.isArray(o.errors) && o.errors.every((e) => typeof e === 'string')
        && (o.error === undefined || typeof o.error === 'string')
        ? {
            t: 'replaceInFilesResult',
            previewId: o.previewId,
            files: o.files,
            replacements: o.replacements,
            errors: o.errors as string[],
            error: o.error,
          }
        : null
    case 'runCommandResult':
      return typeof o.ok === 'boolean' && (o.error === undefined || typeof o.error === 'string')
        ? { t: 'runCommandResult', ok: o.ok, error: o.error }
        : null
    case 'diffLoaded':
      return typeof o.path === 'string' && typeof o.text === 'string'
        && typeof o.encoding === 'string' && typeof o.format === 'string'
        ? { t: 'diffLoaded', path: o.path, text: o.text, encoding: o.encoding, format: o.format }
        : null
    case 'diffCancelled':
      return { t: 'diffCancelled' }
  }
  return null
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
      bom: tab.bom === true,
    })
  }
  return { tabs, active: v.active }
}
