/**
 * 桥协议类型定义：与 src/bridge.rs 严格镜像（【镜像契约】）。
 * 方向：ClientMessage 经 window.chrome.webview.postMessage 发往宿主；
 *       HostMessage 经 message 事件从宿主到达。
 * 语义：未知 t / 非法载荷一律忽略（与 Rust 白名单一致），见 parseHostMessage。
 */

import type { Connector, Rule } from '../find/engine'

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
export interface LocalAsrSettings {
  /** 启用本地语音转文字（whisper.cpp server 子进程，随会议模式启停） */
  enabled: boolean
  /** whisper-server 可执行文件绝对路径 */
  exe: string
  /** ggml 模型文件绝对路径（推荐 tiny/base 量化，低配 CPU 可跑） */
  model: string
  /** 本地服务端口（默认 18930） */
  port: number
}

export interface MeetingSettings {
  asrUrl: string
  asrKey: string
  /** Only openai-audio/whisper-cpp are implemented; retain custom values without silently rewriting settings. */
  asrFormat: string
  asrModel: string
  llmUrl: string
  llmKey: string
  llmModel: string
  speaker: boolean
  /** 参会人历史档案（按姓名去重，供会议弹窗搜索选择；上限 50） */
  participantHistory: Participant[]
  /** 本地语音转文字引擎（打开会议模式自动开启、关闭自动结束） */
  local: LocalAsrSettings
}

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
  /** 列模式（P4：Monaco columnSelection，全局编辑器状态，非 per-tab） */
  columnMode?: boolean
  /** 自动换行（P4：列模式期间被强制 off，退出恢复） */
  wordWrap?: boolean
  /** 彩虹括号（Monaco bracketPairColorization；仅对有括号文法的语言生效——
   * json/css/html/js/xml 等，sql/markdown/plaintext 无括号文法不显示） */
  rainbowBrackets?: boolean
  /** 诊断日志（宿主 diag.log 写盘门控；默认关，env CRABPAD_DIAG=1 优先强制开） */
  diagLog?: boolean
  /** 鼠标悬停十字阴影（P4 后迭代：横向整行 + 纵向鼠标所在列字符格底色） */
  crosshair?: boolean
  /** 插件主题 id（P-C：'' = 无插件主题；插件 themes 声明，View 菜单「插件主题」选择） */
  pluginTheme?: string
  /** 会议存储目录（M1 会议纪要：会议记录落盘根目录；空 = 数据根\meetings。
   * 宿主每次 meetingStart 读取，改后即建会生效，无需重启） */
  meetingStorageDir?: string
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
export type FormatKind = 'json' | 'sql' | 'markdown' | 'xml'

/** 格式化动作（minify/escape/unescape 仅对 json 合法：escape 压缩并转 JSON 字符串字面量，unescape 为其逆） */
export type FormatAction = 'format' | 'minify' | 'escape' | 'unescape'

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
/** encoding 省略 = UTF-8 无 BOM；force = 原路径文件丢失确认后重建（宿主对未带 force
 * 且文件不存在的保存回 fileSaveMissing，不写盘） */
export interface FileSaveMessage { t: 'fileSave'; path: string; text: string; encoding?: string; force?: true }
/** 另存为（宿主弹保存对话框），回包 fileSaved 携带新路径 */
export interface FileSaveAsMessage { t: 'fileSaveAs'; text: string; encoding?: string }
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
/** 取消在途大文件查找（P4 后台化；面板关闭/切标签等不再有新查询的场景）；宿主不回包 */
export interface SearchCancelMessage { t: 'searchCancel' }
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
  root: string
  pattern: string
  caseSensitive: boolean
  wholeWord: boolean
  filters: string[]
}
/** 跨文件替换（P4；载荷语义同 searchInFiles + replacement；宿主回 replaceInFilesResult） */
export interface ReplaceInFilesMessage {
  t: 'replaceInFiles'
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

/* ---------- 关于对话框内存监控 ---------- */

/** 内存占用查询（关于对话框实时监控；宿主回 memInfoResult） */
export interface MemInfoMessage { t: 'memInfo' }
/** 修剪工作集释放内存（主进程 + webhost 子进程；宿主回 memReleaseResult） */
export interface MemReleaseMessage { t: 'memRelease' }

/* ---------- 会议纪要（M1：9 入站；与 src/bridge.rs 严格镜像） ---------- */

/** 参会人档案（旧协议字符串可由宿主兼容转换） */
export interface Participant { name: string; organization: string; title: string; contact: string }

/** 会话阶段（与宿主 meeting.rs Phase 字符串镜像） */
export type MeetingPhase = 'idle' | 'draft' | 'recording' | 'paused' | 'stopping' | 'done' | 'cancelled'

/** 进入会议模式建会（旧兼容入口） */
export interface MeetingStartMessage { t: 'meetingStart'; title?: string; participants?: string[]; project?: string }
export interface MeetingCreateDraftMessage { t: 'meetingCreateDraft'; project: string; title: string; participants: Participant[] }
export interface MeetingStartDraftMessage { t: 'meetingStartDraft'; meetingId: string }
export interface MeetingUpdateParticipantsMessage { t: 'meetingUpdateParticipants'; meetingId: string; participants: Participant[] }
/** 暂停（计时冻结） */
export interface MeetingPauseMessage { t: 'meetingPause' }
/** 继续 */
export interface MeetingResumeMessage { t: 'meetingResume' }
/** 结束会议（≠ 退出模式；工作台保留可继续编辑/生成纪要） */
export interface MeetingStopMessage { t: 'meetingStop' }
/** 取消会议（会话目录保留） */
export interface MeetingCancelMessage { t: 'meetingCancel' }
/** 状态查询（事件丢失兜底轮询） */
export interface MeetingStatusMessage { t: 'meetingStatus' }
/** 手工记录节流落盘（前端 2s 节流；宿主原子写 notes.md） */
export interface MeetingNotesMessage { t: 'meetingNotes'; text: string }
/** 录音开（M1 预留，M2 接采集线程） */
export interface MeetingRecordOnMessage { t: 'meetingRecordOn' }
/** 录音关（M1 预留） */
export interface MeetingRecordOffMessage { t: 'meetingRecordOff' }
/** Notes and current metadata; project/storage directory remain unchanged. */
export interface MeetingSummarizeMessage { t: 'meetingSummarize'; text: string; title?: string; participants?: string[] }
export interface MeetingUpdateTranscriptMessage { t: 'meetingUpdateTranscript'; seq: number; speaker: string; text: string }
export interface MeetingSummaryResultMessage {
  t: 'meetingSummaryResult'
  meetingId: string
  ok: boolean
  markdown?: string
  path?: string
  error?: string
}
/** 合并当前会话全部切片为完整录音（会议详情「总录音回放」） */
export interface MeetingAudioMergeMessage { t: 'meetingAudioMerge' }
/** 完整录音合并回包（meetingId 防旧会话迟到包串扰；ok=true 后走 meeting-audio/recording-full.wav） */
export interface MeetingAudioMergeResultMessage {
  t: 'meetingAudioMergeResult'
  meetingId: string
  ok: boolean
  error?: string
}
/** 会议历史列表 / 打开 / 重命名 / 本地 ASR 模式开关（M4 后迭代） */
export interface MeetingListMessage { t: 'meetingList' }
export interface MeetingOpenMessage { t: 'meetingOpen'; id: string }
export interface MeetingRenameMessage { t: 'meetingRename'; title: string }
export interface MeetingModeOnMessage { t: 'meetingModeOn' }
export interface MeetingModeOffMessage { t: 'meetingModeOff' }
export interface MeetingArchiveMessage { t: 'meetingArchive'; id: string }
/** Retry migration of retained/default meeting storage roots into the active root. */
export interface MeetingStorageMigrateMessage { t: 'meetingStorageMigrate' }
/** 会议检索（Task 6）：mode=lexical 本轮实装；semantic/hybrid 前端明确降级
 * lexical（能力未启用不伪造向量结果）。宿主检索命令未实现时回包缺位，前端
 * 超时回退本地历史扫描。 */
export interface MeetingSearchMessage {
  t: 'meetingSearch'
  query: string
  mode: MeetingSearchMode
  project?: string
  limit?: number
}
export interface MeetingRevealMessage { t: 'meetingReveal'; name: string }

/* ---------- 会议设置/参会人档案（P7-M6：宿主 meeting.sqlite3 权威，settings.json 仅迁移播种源） ---------- */

/** 会议设置子树（与宿主 meeting_settings 表 `meeting` 键 JSON 严格镜像） */
export interface MeetingSettingsPayload {
  /** 云端语音识别地址（OpenAI 兼容 /v1/audio/transcriptions；空 = 未配置，走本地引擎） */
  asrUrl: string
  asrKey: string
  asrFormat: 'openai-audio' | 'whisper-cpp'
  asrModel: string
  /** 纪要生成（大模型）服务 */
  llmUrl: string
  llmKey: string
  llmModel: string
  /** 云端说话人分离（openai-audio 不支持，仅厂商方言） */
  speaker: boolean
  /** 会议存储目录（空 = 数据根\meetings） */
  storageDir: string
  /** 本地语音识别引擎（whisper = whisper.cpp 常驻 server；sherpa = sherpa-onnx 按片 CLI） */
  local: {
    enabled: boolean
    engine: 'whisper' | 'sherpa'
    /** sherpa 识别模型档位（sense-voice 轻量 / fire-red-ctc 精度 / qwen3-asr 最高+热词） */
    modelType: 'sense-voice' | 'fire-red-ctc' | 'qwen3-asr'
    /** qwen3-asr 热词（逗号分隔，空 = 不启用） */
    hotwords: string
    exe: string
    model: string
    port: number
  }
}

/** 参会人档案（会议域通讯录；与会内参会人区分） */
export interface MeetingProfilePayload {
  name: string
  organization: string
  title: string
  contact: string
}

export interface MeetingSettingsGetMessage { t: 'meetingSettingsGet' }
export interface MeetingSettingsSetMessage { t: 'meetingSettingsSet'; patch: Partial<MeetingSettingsPayload> }
export interface MeetingProfilesGetMessage { t: 'meetingProfilesGet' }
export interface MeetingProfileSaveMessage { t: 'meetingProfileSave'; name: string; organization: string; title: string; contact: string }
export interface MeetingProfileDeleteMessage { t: 'meetingProfileDelete'; name: string }

/** 会议设置回包/广播（Get 回包与 Set 成功后全量广播同形状） */
export interface MeetingSettingsResultMessage {
  t: 'meetingSettingsResult'
  settings: MeetingSettingsPayload
}

/** 参会人档案回包/广播（保存/删除成功后宿主全量广播） */
export interface MeetingProfilesResultMessage {
  t: 'meetingProfilesResult'
  profiles: MeetingProfilePayload[]
}
/** 会话列表条目（全阶段；最新优先） */
export interface MeetingSummary {
  id: string
  phase: MeetingPhase
  title: string
  project: string
  startedUnix: number
  endedUnix: number | null
  chunksDone: number
  chunksTotal: number
  hasMinutes: boolean
  dir: string
  draft: boolean
  createdAt: number
  participants?: Participant[]
  recordings?: string[]
}
export interface MeetingListResultMessage { t: 'meetingListResult'; sessions: MeetingSummary[] }
export interface MeetingStorageMigrationSource {
  source: string
  copied: boolean
  verified: boolean
  deleted: boolean
  error: string | null
}
export interface MeetingStorageMigrateResultMessage {
  t: 'meetingStorageMigrateResult'
  ok: boolean
  retryable: boolean
  sources: MeetingStorageMigrationSource[]
}
/** 检索模式（与未来宿主实现镜像）：仅 lexical 本轮启用 */
export type MeetingSearchMode = 'lexical' | 'semantic' | 'hybrid'
/** 检索命中条目：kind = 命中文档种类（宿主 FTS 文档 kind：notes/minutes/transcript；
 * 'meeting' = 标题/项目元数据命中——本地回退扫描只产生该类）。t0/t1 为转写/笔记内
 * 时间窗（秒；null = 元数据命中或宿主未提供）。 */
export interface MeetingSearchItem {
  meetingId: string
  project: string
  title: string
  kind: string
  snippet: string
  createdAt: number
  t0: number | null
  t1: number | null
  dir: string
}
/** 检索回包（统一形状）：degraded=true 表示宿主检索不可用/未启用已降级；
 * error 携带降级原因或失败信息 */
export interface MeetingSearchResultMessage {
  t: 'meetingSearchResult'
  query: string
  mode: MeetingSearchMode
  items: MeetingSearchItem[]
  degraded: boolean
  error?: string
}
export type MeetingOpenResultMessage = {
  t: 'meetingOpenResult'
  ok: true
  meetingId: string
  dir: string
  phase: MeetingPhase
  seconds: number
  notes: string
  minutes?: string
  transcripts: MeetingTranscriptPayload[]
  participants: Participant[]
  createdAt: number
  recordings: string[]
} | {
  t: 'meetingOpenResult'
  ok: false
  error?: string
}
export interface MeetingTranscriptPayload {
  seq: number
  speaker: string
  text: string
  t0: number
  ok: boolean
}

/* ---------- P-A 插件体系 ---------- */

/** 查询插件列表（P-A；宿主扫描 data_root\plugins\，回 pluginListResult） */
export interface PluginListMessage { t: 'pluginList' }/** 启用/禁用插件（P-A；写 settings.json，重启生效；宿主回 pluginSetEnabledResult） */
export interface PluginSetEnabledMessage { t: 'pluginSetEnabled'; id: string; enabled: boolean }
/** 卸载插件（P-A；删除插件目录，重启生效；宿主回 pluginUninstallResult） */
export interface PluginUninstallMessage { t: 'pluginUninstall'; id: string }

/** pluginListResult 条目：manifest 为清单原文（宿主已校验，前端二次防御解析）；
 * system = 内嵌系统插件（不可卸载，管理面板徽标） */
export interface PluginSummaryWire {
  id: string
  name: string
  version: string
  description: string
  error: string | null
  enabled: boolean
  system: boolean
  manifest: unknown
}
/** 插件列表回包（P-A）：pluginsDir = 安装目录（管理面板空态指引；null = 数据根不可定位） */
export interface PluginListResultMessage {
  t: 'pluginListResult'
  plugins: PluginSummaryWire[]
  pluginsDir: string | null
}
/** 插件启用/禁用结果（P-A）：成功无 error 字段 */
export interface PluginSetEnabledResultMessage { t: 'pluginSetEnabledResult'; ok: boolean; error?: string }
/** 插件卸载结果（P-A）：成功无 error 字段 */
export interface PluginUninstallResultMessage { t: 'pluginUninstallResult'; ok: boolean; error?: string }

/* ---------- 会议纪要（M1：4 出站） ---------- */

export interface MeetingCreateResultMessage {
  t: 'meetingCreateResult'
  ok: boolean
  meetingId?: string | null
  dir?: string | null
  phase?: MeetingPhase | null
  error?: string
}
/** 建会结果：成功携带 meetingId/会话目录/计时起点（UNIX 秒）；失败 ok=false + error */
export interface MeetingStartResultMessage {
  t: 'meetingStartResult'
  ok: boolean
  meetingId?: string | null
  dir?: string | null
  startedUnix?: number | null
  error?: string
}
/** 会话动作结果（pause/resume/stop/cancel/notes/recordOn/recordOff 共用）：
 * state/seconds 随包携带（本地计时对账源） */
export interface MeetingActionResultMessage {
  t: 'meetingActionResult'
  action: string
  ok: boolean
  state: MeetingPhase
  seconds: number
  error?: string
}
/** 状态查询回包：state/seconds/切片进度/最近转写（null = 尚无转写） */
/** 转写段（M3 镜像 meeting.json transcripts） */
/** 本地转写引擎状态（宿主 meetingStatusResult.localEngine 镜像）：
 * bundled = 随安装包引擎就绪（exe 同目录 asr\whisper\whisper-server.exe 存在）；
 * running = whisper-server 子进程存活 */
export interface LocalAsrEngineStatus {
  bundled: boolean
  running: boolean
  /** 引擎类型（旧宿主缺省 = whisper） */
  kind?: 'whisper' | 'sherpa'
  /** sherpa 档位（旧宿主缺省 = sense-voice） */
  modelType?: 'sense-voice' | 'fire-red-ctc' | 'qwen3-asr'
}
export interface MeetingStatusResultMessage {
  t: 'meetingStatusResult'
  state: MeetingPhase
  seconds: number
  chunksDone: number
  chunksTotal: number
  lastTranscript: string | null
  /** M4：转写段全量对账（恢复/重连后前端权威同步；无会话 = 空数组） */
  transcripts?: MeetingTranscriptPayload[]
  participants?: Participant[]
  createdAt?: number
  recordings?: string[]
  /** 本地转写引擎状态（设置面板状态行 / 会议模式诊断） */
  localEngine?: LocalAsrEngineStatus
}
/** 宿主事件推送（单向）：seq 会话内单调递增防乱序；
 * kind ∈ stateChanged（M1）/ chunkDone·transcript·llmDone·error（M2+） */
export interface MeetingEventMessage {
  t: 'meetingEvent'
  seq: number
  kind: string
  payload: unknown
}

export type ClientMessage =
  | ReadyMessage | WindowMinMessage | WindowMaxMessage | WindowCloseMessage | WindowDragMessage
  | ShellOpenMessage | EchoMessage
  | FileOpenMessage | FileSaveMessage | FileSaveAsMessage
  | SettingsGetMessage | SettingsPutMessage | RecentFilesMessage
  | SessionSaveMessage
  | FormatTextReqMessage
  | ReadImageMessage
  | ImagePasteMessage
  | BackupSaveMessage | ReadBackupMessage | ClearBackupsMessage
  | ReadLinesMessage | WriteSliceMessage | SearchFileMessage | SearchCancelMessage
  | CacheInfoMessage | CacheSetUdfMessage | CacheBrowseMessage | CacheCleanMessage | PortableSetMessage
  | WorkspaceOpenMessage | WorkspaceListMessage | PickFolderMessage
  | RecentWorkspacesMessage | WorkspaceOpenPathMessage | WorkspaceRemoveMessage
  | WorkspaceAliasSetMessage
  | SearchInFilesMessage | ReplaceInFilesMessage | RunCommandMessage | DiffPickMessage
  | PluginListMessage | PluginSetEnabledMessage | PluginUninstallMessage
  | MemInfoMessage | MemReleaseMessage
  | MeetingStartMessage | MeetingCreateDraftMessage | MeetingStartDraftMessage | MeetingUpdateParticipantsMessage
  | MeetingPauseMessage | MeetingResumeMessage | MeetingStopMessage
  | MeetingCancelMessage | MeetingStatusMessage | MeetingNotesMessage
  | MeetingRecordOnMessage | MeetingRecordOffMessage
  | MeetingSummarizeMessage | MeetingUpdateTranscriptMessage
  | MeetingListMessage | MeetingOpenMessage | MeetingRenameMessage
  | MeetingModeOnMessage | MeetingModeOffMessage
  | MeetingArchiveMessage | MeetingStorageMigrateMessage | MeetingRevealMessage
  | MeetingAudioMergeMessage
| MeetingSettingsGetMessage
  | MeetingSettingsSetMessage
  | MeetingProfilesGetMessage
  | MeetingProfileSaveMessage
  | MeetingProfileDeleteMessage
  | MeetingSearchMessage

/* ---------- Host → Client ---------- */

export interface InitMessage { t: 'init'; ok: boolean }
export interface EchoReplyMessage { t: 'echoReply'; text: string }
/** 文件打开成功（format 为宿主识别名，如 "JSON"/"Markdown"/"纯文本"） */
export interface FileOpenedMessage { t: 'fileOpened'; path: string; text: string; encoding: string; format: string }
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
}
/** 行窗口回包（P3 Task 6）：startLine/count 为实际服务值；totalLines 供占位范围计算 */
export interface LinesReadMessage {
  t: 'linesRead'
  path: string
  startLine: number
  count: number
  totalLines: number
  text: string
}
/** 流式查找进度（P4 后台化）：scannedLines = 已扫行数；hits = 累计命中数 */
export interface SearchProgressMessage {
  t: 'searchProgress'
  path: string
  seq: number
  scannedLines: number
  hits: number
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
  results: { path: string; hits: { line: number; text: string }[] }[]
  truncated: boolean
  scanned: number
  skipped: number
  error?: string
}
/** 跨文件替换结果（P4）：errors = 逐文件失败信息（部分成功语义） */
export interface ReplaceInFilesResultMessage {
  t: 'replaceInFilesResult'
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

/* ---------- 关于对话框内存监控 ---------- */

/** 内存占用回包：字节单位（host = 主进程，web = webhost 子进程合计）。
 * error 存在 = 快照整体失败（前端数字区显示 --） */
export interface MemInfoResultMessage {
  t: 'memInfoResult'
  hostWS: number
  hostPriv: number
  webWS: number
  webPriv: number
  webProcCount: number
  error?: string
}
/** 工作集修剪结果：releasedProc/failedProc = 成功/失败进程数；整体异常 ok=false 带 error */
export interface MemReleaseResultMessage {
  t: 'memReleaseResult'
  ok: boolean
  releasedProc: number
  failedProc: number
  error?: string
}

export type HostMessage =
  | InitMessage | EchoReplyMessage
  | FileOpenedMessage | FileOpenCancelledMessage | FileSavedMessage | FileSaveMissingMessage
  | FileIOErrorMessage
  | SettingsLoadedMessage | RecentFilesListMessage
  | RecentWorkspacesListMessage
  | SessionRestoreMessage
  | FormatTextRespMessage
  | ImageDataMessage
  | ImagePastedMessage | ImagePasteFailedMessage
  | RecoveryCandidatesMessage | BackupContentMessage
  | FileLargeMessage | LinesReadMessage | SearchProgressMessage | SearchResultMessage | SliceSavedMessage
  | CacheInfoResultMessage | CacheSetDoneMessage | CachePickedMessage
  | CacheCleanScheduledMessage | PortableSetDoneMessage
  | WorkspaceRootMessage | WorkspaceEntriesMessage | FolderPickedMessage
  | SearchInFilesResultMessage | ReplaceInFilesResultMessage | RunCommandResultMessage
  | DiffLoadedMessage | DiffCancelledMessage
  | PluginListResultMessage | PluginSetEnabledResultMessage | PluginUninstallResultMessage
  | MemInfoResultMessage | MemReleaseResultMessage
  | MeetingCreateResultMessage | MeetingStartResultMessage | MeetingActionResultMessage
  | MeetingStatusResultMessage | MeetingEventMessage | MeetingSummaryResultMessage
  | MeetingAudioMergeResultMessage
  | MeetingListResultMessage | MeetingOpenResultMessage | MeetingStorageMigrateResultMessage
  | MeetingSettingsResultMessage
  | MeetingProfilesResultMessage
  | MeetingSearchResultMessage

/* ---------- 类型守卫 / 解析 ---------- */

const HOST_TYPES: ReadonlySet<string> = new Set([
  'init', 'echoReply',
  'fileOpened', 'fileOpenCancelled', 'fileSaved', 'fileSaveMissing', 'fileIOError',
  'settingsLoaded', 'recentFiles', 'recentWorkspacesList',
  'sessionRestore',
  'formatTextResp',
  'imageData',
  'imagePasted', 'imagePasteFailed',
  'recoveryCandidates', 'backupContent',
  'fileLarge', 'linesRead', 'searchProgress', 'searchResult', 'sliceSaved',
  'cacheInfoResult', 'cacheSetDone', 'cachePicked', 'cacheCleanScheduled', 'portableSetDone',
  'workspaceRoot', 'workspaceEntries', 'folderPicked',
  'searchInFilesResult', 'replaceInFilesResult', 'runCommandResult',
  'diffLoaded', 'diffCancelled',
  'pluginListResult', 'pluginSetEnabledResult', 'pluginUninstallResult',
  'memInfoResult', 'memReleaseResult',
  'meetingCreateResult', 'meetingStartResult', 'meetingActionResult', 'meetingStatusResult', 'meetingEvent', 'meetingSummaryResult',
  'meetingAudioMergeResult',
  'meetingListResult', 'meetingOpenResult', 'meetingStorageMigrateResult', 'meetingSearchResult',
  'meetingSettingsResult', 'meetingProfilesResult',
])

function isObject(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null
}

export function isMeetingPhase(v: unknown): v is MeetingPhase {
  return typeof v === 'string' && ['idle', 'draft', 'recording', 'paused', 'stopping', 'done', 'cancelled'].includes(v)
}
export function isMeetingSearchMode(v: unknown): v is MeetingSearchMode {
  return typeof v === 'string' && ['lexical', 'semantic', 'hybrid'].includes(v)
}
function isNonnegativeNumber(v: unknown): v is number {
  return typeof v === 'number' && Number.isFinite(v) && v >= 0
}
export function isMeetingTranscript(v: unknown): v is MeetingTranscriptPayload {
  return isObject(v) && isNonnegativeNumber(v.seq) && Number.isSafeInteger(v.seq)
    && typeof v.speaker === 'string' && typeof v.text === 'string'
    && isNonnegativeNumber(v.t0) && typeof v.ok === 'boolean'
}

function isParticipant(v: unknown): v is Participant {
  return isObject(v) && typeof v.name === 'string' && typeof v.organization === 'string'
    && typeof v.title === 'string' && typeof v.contact === 'string'
}

function normalizeParticipants(v: unknown): Participant[] | null {
  if (v === undefined) return []
  if (!Array.isArray(v)) return null
  const participants: Participant[] = []
  for (const participant of v) {
    if (typeof participant === 'string') participants.push({ name: participant, organization: '', title: '', contact: '' })
    else if (isParticipant(participant)) participants.push(participant)
    else return null
  }
  return participants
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
        ? {
            t: 'fileLarge',
            path: o.path,
            sizeBytes: o.sizeBytes,
            encoding: o.encoding,
            format: o.format,
          }
        : null
    case 'linesRead':
      return typeof o.path === 'string' && typeof o.startLine === 'number'
        && typeof o.count === 'number' && typeof o.totalLines === 'number'
        && typeof o.text === 'string'
        ? {
            t: 'linesRead',
            path: o.path,
            startLine: o.startLine,
            count: o.count,
            totalLines: o.totalLines,
            text: o.text,
          }
        : null
    case 'searchProgress':
      return typeof o.path === 'string' && typeof o.seq === 'number'
        && typeof o.scannedLines === 'number' && typeof o.hits === 'number'
        ? { t: 'searchProgress', path: o.path, seq: o.seq, scannedLines: o.scannedLines, hits: o.hits }
        : null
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
        && typeof o.scanned === 'number' && typeof o.skipped === 'number'
        && o.results.every((r) => typeof r === 'object' && r !== null
          && typeof (r as Record<string, unknown>).path === 'string'
          && Array.isArray((r as Record<string, unknown>).hits)
          && ((r as Record<string, unknown>).hits as unknown[]).every((h) => typeof h === 'object' && h !== null
            && typeof (h as Record<string, unknown>).line === 'number'
            && typeof (h as Record<string, unknown>).text === 'string'))
        && (o.error === undefined || typeof o.error === 'string')
        ? {
            t: 'searchInFilesResult',
            results: o.results as { path: string; hits: { line: number; text: string }[] }[],
            truncated: o.truncated,
            scanned: o.scanned,
            skipped: o.skipped,
            error: o.error,
          }
        : null
    case 'replaceInFilesResult':
      return typeof o.files === 'number' && typeof o.replacements === 'number'
        && Array.isArray(o.errors) && o.errors.every((e) => typeof e === 'string')
        && (o.error === undefined || typeof o.error === 'string')
        ? {
            t: 'replaceInFilesResult',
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
    case 'memInfoResult':
      return typeof o.hostWS === 'number' && typeof o.hostPriv === 'number'
        && typeof o.webWS === 'number' && typeof o.webPriv === 'number'
        && typeof o.webProcCount === 'number'
        && (o.error === undefined || typeof o.error === 'string')
        ? {
            t: 'memInfoResult',
            hostWS: o.hostWS,
            hostPriv: o.hostPriv,
            webWS: o.webWS,
            webPriv: o.webPriv,
            webProcCount: o.webProcCount,
            error: o.error,
          }
        : null
    case 'memReleaseResult':
      return typeof o.ok === 'boolean' && typeof o.releasedProc === 'number'
        && typeof o.failedProc === 'number'
        && (o.error === undefined || typeof o.error === 'string')
        ? {
            t: 'memReleaseResult',
            ok: o.ok,
            releasedProc: o.releasedProc,
            failedProc: o.failedProc,
            error: o.error,
          }
        : null
    case 'pluginListResult': {
      if (!Array.isArray(o.plugins) || (o.pluginsDir !== null && typeof o.pluginsDir !== 'string')) {
        return null
      }
      const plugins: PluginSummaryWire[] = []
      for (const p of o.plugins) {
        if (
          !isObject(p) || typeof p.id !== 'string' || typeof p.name !== 'string'
          || typeof p.version !== 'string' || typeof p.description !== 'string'
          || (p.error !== null && typeof p.error !== 'string') || typeof p.enabled !== 'boolean'
          || typeof p.system !== 'boolean'
        ) {
          return null
        }
        plugins.push({
          id: p.id, name: p.name, version: p.version, description: p.description,
          error: p.error, enabled: p.enabled, system: p.system, manifest: p.manifest,
        })
      }
      return { t: 'pluginListResult', plugins, pluginsDir: o.pluginsDir }
    }
    case 'pluginSetEnabledResult':
    case 'pluginUninstallResult':
      return typeof o.ok === 'boolean' && (o.error === undefined || typeof o.error === 'string')
        ? { t: o.t, ok: o.ok, error: o.error } as PluginSetEnabledResultMessage | PluginUninstallResultMessage
        : null
    case 'meetingCreateResult':
      return typeof o.ok === 'boolean' && (o.error === undefined || typeof o.error === 'string')
        && (o.meetingId === undefined || o.meetingId === null || typeof o.meetingId === 'string')
        && (o.dir === undefined || o.dir === null || typeof o.dir === 'string')
        && (o.phase === undefined || o.phase === null || isMeetingPhase(o.phase))
        ? { t: 'meetingCreateResult', ok: o.ok, meetingId: o.meetingId ?? null,
          dir: o.dir ?? null, phase: (o.phase as MeetingPhase | null | undefined) ?? null,
          ...(o.error !== undefined ? { error: o.error } : {}) }
        : null
    case 'meetingStartResult':
      return typeof o.ok === 'boolean' && (o.error === undefined || typeof o.error === 'string')
        && (o.meetingId === undefined || o.meetingId === null || typeof o.meetingId === 'string')
        && (o.dir === undefined || o.dir === null || typeof o.dir === 'string')
        && (o.startedUnix === undefined || o.startedUnix === null || typeof o.startedUnix === 'number')
        ? {
            t: 'meetingStartResult', ok: o.ok, meetingId: o.meetingId ?? null,
            dir: o.dir ?? null, startedUnix: o.startedUnix ?? null, error: o.error,
          }
        : null
    case 'meetingActionResult':
      return typeof o.action === 'string' && typeof o.ok === 'boolean'
        && isMeetingPhase(o.state) && isNonnegativeNumber(o.seconds)
        && (o.error === undefined || typeof o.error === 'string')
        ? {
            t: 'meetingActionResult', action: o.action, ok: o.ok,
            state: o.state as MeetingPhase, seconds: o.seconds, error: o.error,
          }
        : null
    case 'meetingStatusResult': {
      if (!isMeetingPhase(o.state) || !isNonnegativeNumber(o.seconds)
        || typeof o.chunksDone !== 'number' || typeof o.chunksTotal !== 'number'
        || (o.lastTranscript !== null && typeof o.lastTranscript !== 'string')) return null
      let transcripts: MeetingTranscriptPayload[] | undefined
      if (o.transcripts !== undefined) {
        if (!Array.isArray(o.transcripts)) return null
        for (const seg of o.transcripts) {
          if (!isMeetingTranscript(seg)) return null
        }
        transcripts = o.transcripts as MeetingTranscriptPayload[]
      }
      const participants = normalizeParticipants(o.participants)
      if (participants === null) return null
      const createdAt = typeof o.createdAt === 'number' ? o.createdAt : 0
      const recordings = o.recordings === undefined ? []
        : Array.isArray(o.recordings) && o.recordings.every((r) => typeof r === 'string') ? o.recordings as string[] : null
      if (recordings === null) return null
      // localEngine 缺省合法（旧宿主省略键）；存在但形状非法 → 丢弃该键不整条拒绝
      let localEngine: LocalAsrEngineStatus | undefined
      if (isObject(o.localEngine) && typeof o.localEngine.bundled === 'boolean'
        && typeof o.localEngine.running === 'boolean') {
        localEngine = { bundled: o.localEngine.bundled, running: o.localEngine.running }
        if (o.localEngine.kind === 'whisper' || o.localEngine.kind === 'sherpa') {
          localEngine.kind = o.localEngine.kind
        }
        if (o.localEngine.modelType === 'fire-red-ctc' || o.localEngine.modelType === 'qwen3-asr') {
          localEngine.modelType = o.localEngine.modelType
        } else if (o.localEngine.modelType === 'sense-voice') {
          localEngine.modelType = 'sense-voice'
        }
      }
      return {
        t: 'meetingStatusResult', state: o.state as MeetingPhase, seconds: o.seconds,
        chunksDone: o.chunksDone, chunksTotal: o.chunksTotal, lastTranscript: o.lastTranscript,
        ...(transcripts !== undefined ? { transcripts } : {}), participants, createdAt, recordings,
        ...(localEngine !== undefined ? { localEngine } : {}),
      }
    }
    case 'meetingSummaryResult':
      if (typeof o.meetingId !== 'string' || o.meetingId === '' || typeof o.ok !== 'boolean'
        || (o.markdown !== undefined && typeof o.markdown !== 'string')
        || (o.path !== undefined && typeof o.path !== 'string')
        || (o.error !== undefined && typeof o.error !== 'string')) return null
      return {
        t: 'meetingSummaryResult', meetingId: o.meetingId, ok: o.ok,
        ...(o.markdown !== undefined ? { markdown: o.markdown } : {}),
        ...(o.path !== undefined ? { path: o.path } : {}),
        ...(o.error !== undefined ? { error: o.error } : {}),
      }
    case 'meetingAudioMergeResult':
      if (typeof o.meetingId !== 'string' || typeof o.ok !== 'boolean'
        || (o.error !== undefined && typeof o.error !== 'string')) return null
      return {
        t: 'meetingAudioMergeResult', meetingId: o.meetingId, ok: o.ok,
        ...(o.error !== undefined ? { error: o.error } : {}),
      }
    case 'meetingListResult': {
      if (!Array.isArray(o.sessions)) return null
      const sessions: MeetingSummary[] = []
      for (const c of o.sessions) {
        if (!isObject(c) || typeof c.id !== 'string' || !isMeetingPhase(c.phase)
          || typeof c.title !== 'string' || typeof c.project !== 'string'
          || typeof c.startedUnix !== 'number'
          || (c.endedUnix !== null && typeof c.endedUnix !== 'number')
          || typeof c.chunksDone !== 'number' || typeof c.chunksTotal !== 'number'
          || typeof c.hasMinutes !== 'boolean' || typeof c.dir !== 'string') return null
        const participants = normalizeParticipants(c.participants)
        if (participants === null) return null
        const recordings = Array.isArray(c.recordings) && c.recordings.every((r) => typeof r === 'string') ? c.recordings as string[] : []
        sessions.push({ ...c, draft: typeof c.draft === 'boolean' ? c.draft : false,
          createdAt: typeof c.createdAt === 'number' ? c.createdAt : c.startedUnix,
          participants, recordings } as MeetingSummary)
      }
      return { t: 'meetingListResult', sessions }
    }
    case 'meetingStorageMigrateResult': {
      if (typeof o.ok !== 'boolean' || typeof o.retryable !== 'boolean' || !Array.isArray(o.sources)) return null
      const sources: MeetingStorageMigrationSource[] = []
      for (const source of o.sources) {
        if (!isObject(source) || typeof source.source !== 'string'
          || typeof source.copied !== 'boolean' || typeof source.verified !== 'boolean'
          || typeof source.deleted !== 'boolean'
          || (source.error !== null && typeof source.error !== 'string')) return null
        sources.push({
          source: source.source,
          copied: source.copied,
          verified: source.verified,
          deleted: source.deleted,
          error: source.error,
        })
      }
      return { t: 'meetingStorageMigrateResult', ok: o.ok, retryable: o.retryable, sources }
    }
    case 'meetingSearchResult': {
      if (typeof o.query !== 'string' || !isMeetingSearchMode(o.mode)
        || typeof o.degraded !== 'boolean' || !Array.isArray(o.items)) return null
      const items: MeetingSearchItem[] = []
      for (const item of o.items) {
        if (!isObject(item) || typeof item.meetingId !== 'string' || item.meetingId === ''
          || typeof item.project !== 'string' || typeof item.title !== 'string'
          || typeof item.kind !== 'string' || typeof item.snippet !== 'string'
          || !isNonnegativeNumber(item.createdAt)
          || (item.t0 !== null && !isNonnegativeNumber(item.t0))
          || (item.t1 !== null && !isNonnegativeNumber(item.t1))
          || typeof item.dir !== 'string') return null
        items.push({
          meetingId: item.meetingId, project: item.project, title: item.title,
          kind: item.kind, snippet: item.snippet, createdAt: item.createdAt,
          t0: item.t0, t1: item.t1, dir: item.dir,
        })
      }
      return {
        t: 'meetingSearchResult', query: o.query, mode: o.mode as MeetingSearchMode,
        items, degraded: o.degraded,
        ...(typeof o.error === 'string' ? { error: o.error } : {}),
      }
    }
    case 'meetingOpenResult': {
      if (typeof o.ok !== 'boolean') return null
      if (!o.ok) {
        return { t: 'meetingOpenResult', ok: false, error: typeof o.error === 'string' ? o.error : undefined }
      }
      if (typeof o.meetingId !== 'string' || o.meetingId === '' || typeof o.dir !== 'string'
        || !isMeetingPhase(o.phase) || typeof o.seconds !== 'number'
        || typeof o.notes !== 'string'
        // 宿主无 minutes.md 时序列化为 null（非省略键）——同 lastTranscript/t0/t1
        // 约定：null 合法，归一为「无纪要」
        || (o.minutes !== undefined && o.minutes !== null && typeof o.minutes !== 'string')
        || !Array.isArray(o.transcripts)) return null
      const participants = normalizeParticipants(o.participants)
      if (participants === null) return null
      const createdAt = typeof o.createdAt === 'number' ? o.createdAt : 0
      const recordings = o.recordings === undefined ? []
        : Array.isArray(o.recordings) && o.recordings.every((r) => typeof r === 'string') ? o.recordings as string[] : null
      if (recordings === null) return null
      for (const seg of o.transcripts) {
        if (!isMeetingTranscript(seg)) return null
      }
      return {
        t: 'meetingOpenResult', ok: true,
        meetingId: o.meetingId, dir: o.dir, phase: o.phase as MeetingPhase, seconds: o.seconds,
        notes: o.notes,
        participants, createdAt, recordings,
        ...(typeof o.minutes === 'string' ? { minutes: o.minutes } : {}),
        transcripts: o.transcripts as MeetingTranscriptPayload[],
      }
    }
    case 'meetingEvent':
      if (!isNonnegativeNumber(o.seq) || !Number.isSafeInteger(o.seq) || typeof o.kind !== 'string') return null
      if (o.kind === 'transcript' && !isMeetingTranscript(o.payload)) return null
      if (o.kind === 'stateChanged' && (!isObject(o.payload) || !isMeetingPhase(o.payload.state))) return null
      return { t: 'meetingEvent', seq: o.seq, kind: o.kind, payload: o.payload }
    case 'meetingSettingsResult': {
      // 宿主为权威且字段自完备（缺省逐键兜底，容忍旧宿主/未来新增键）
      if (!isObject(o.settings)) return null
      const s = o.settings
      const str = (v: unknown, d: string) => (typeof v === 'string' ? v : d)
      const bool = (v: unknown, d: boolean) => (typeof v === 'boolean' ? v : d)
      const num = (v: unknown, d: number) => (typeof v === 'number' && Number.isFinite(v) ? v : d)
      const localRaw: Record<string, unknown> = isObject(s.local) ? s.local : {}
      const settings: MeetingSettingsPayload = {
        asrUrl: str(s.asrUrl, ''),
        asrKey: str(s.asrKey, ''),
        asrFormat: s.asrFormat === 'whisper-cpp' ? 'whisper-cpp' : 'openai-audio',
        asrModel: str(s.asrModel, 'whisper-1'),
        llmUrl: str(s.llmUrl, ''),
        llmKey: str(s.llmKey, ''),
        llmModel: str(s.llmModel, ''),
        speaker: bool(s.speaker, false),
        storageDir: str(s.storageDir, ''),
        local: {
          enabled: bool(localRaw.enabled, true),
          engine: localRaw.engine === 'sherpa' ? 'sherpa' : 'whisper',
          modelType: localRaw.modelType === 'fire-red-ctc' || localRaw.modelType === 'qwen3-asr'
            ? localRaw.modelType
            : 'sense-voice',
          hotwords: str(localRaw.hotwords, ''),
          exe: str(localRaw.exe, ''),
          model: str(localRaw.model, ''),
          port: Math.floor(num(localRaw.port, 18930)),
        },
      }
      return { t: 'meetingSettingsResult', settings }
    }
    case 'meetingProfilesResult': {
      if (!Array.isArray(o.profiles)) return null
      for (const p of o.profiles) {
        if (!isObject(p) || typeof p.name !== 'string' || typeof p.organization !== 'string'
          || typeof p.title !== 'string' || typeof p.contact !== 'string') return null
      }
      return {
        t: 'meetingProfilesResult',
        profiles: (o.profiles as MeetingProfilePayload[]).map((p) => ({ ...p })),
      }
    }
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
