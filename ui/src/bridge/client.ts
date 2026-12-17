/**
 * 桥客户端：postMessage 发送 + 宿主消息订阅。
 * 无宿主（非原生环境）时发送仅告警，保证页面可独立调试。
 */

import { parseHostMessage, type ClientMessage, type EditorSettings, type FormatAction, type FormatKind, type HostMessage, type MeetingSearchMessage, type MeetingSearchMode, type SessionTabPayload } from './protocol'
import type { Connector, Rule } from '../find/engine'
import type { LogViewRequest } from './protocol'

type HostMessageHandler = (msg: HostMessage) => void

const handlers = new Set<HostMessageHandler>()
let listening = false

/** 发送消息到宿主；无宿主时仅告警（不抛错，P1 骨架页可在浏览器独立打开） */
export function send(msg: ClientMessage): void {
  const wv = window.chrome?.webview
  if (wv) wv.postMessage(msg)
  else console.warn('[bridge] 宿主不存在，丢弃消息:', msg.t)
}

/** 订阅宿主消息（已做白名单+字段校验）；返回退订函数 */
export function onHostMessage(handler: HostMessageHandler): () => void {
  handlers.add(handler)
  ensureListening()
  return () => {
    handlers.delete(handler)
  }
}

function ensureListening(): void {
  if (listening || !window.chrome?.webview) return
  listening = true
  window.chrome.webview.addEventListener('message', (ev: MessageEvent) => {
    const msg = parseHostMessage(ev.data)
    if (msg === null) {
      console.warn('[bridge] 忽略非法宿主消息:', ev.data)
      return
    }
    for (const h of handlers) h(msg)
  })
}

/* ---------- 类型化发送助记（与 ClientMessage 形状一一对应） ---------- */

export function sendReady(): void {
  send({ t: 'ready' })
}

export function sendWindowMin(): void {
  send({ t: 'windowMin' })
}

export function sendWindowMax(): void {
  send({ t: 'windowMax' })
}

export function sendWindowClose(): void {
  send({ t: 'windowClose' })
}

export function sendWindowDrag(): void {
  send({ t: 'windowDrag' })
}

/** 无 path = 宿主弹系统打开对话框 */
export function sendFileOpen(path?: string): void {
  send(path === undefined ? { t: 'fileOpen' } : { t: 'fileOpen', path })
}

/** force = 原路径文件丢失确认后重建（宿主对未带 force 且文件不存在的保存回 fileSaveMissing）；
 * bom 显式决定是否写 BOM（省略 = 宿主旧语义缺省） */
export function sendFileSave(path: string, text: string, encoding?: string, force?: boolean, bom?: boolean): void {
  const msg: { t: 'fileSave'; path: string; text: string; encoding?: string; force?: true; bom?: boolean } =
    { t: 'fileSave', path, text }
  if (encoding !== undefined) msg.encoding = encoding
  if (force === true) msg.force = true
  if (bom !== undefined) msg.bom = bom
  send(msg)
}

export function sendFileSaveAs(text: string, encoding?: string, bom?: boolean): void {
  const msg: { t: 'fileSaveAs'; text: string; encoding?: string; bom?: boolean } = { t: 'fileSaveAs', text }
  if (encoding !== undefined) msg.encoding = encoding
  if (bom !== undefined) msg.bom = bom
  send(msg)
}

/** 按指定编码重读文件（编码转换「以…重读」；宿主回 fileReopened） */
export function sendFileReinterpret(path: string, encoding: string): void {
  send({ t: 'fileReinterpret', path, encoding })
}

export function sendSettingsGet(): void {
  send({ t: 'settingsGet' })
}

export function sendSettingsPut(editor: EditorSettings): void {
  send({ t: 'settingsPut', editor })
}

export function sendRecentFiles(): void {
  send({ t: 'recentFiles' })
}

/** 会话快照落盘（fire-and-forget，宿主不回包） */
export function sendSessionSave(tabs: SessionTabPayload[], active: number): void {
  send({ t: 'sessionSave', tabs, active })
}

/** 格式化请求（宿主 lang.rs 执行，回包 formatTextResp；reqId 由 formatRpc 发号） */
export function sendFormatTextReq(reqId: number, format: FormatKind, action: FormatAction, text: string): void {
  send({ t: 'formatTextReq', reqId, format, action, text })
}

/** 读取本地图片（P3 预览；宿主回包 imageData，dataUrl 为 data:<mime>;base64,…） */
export function sendReadImage(path: string): void {
  send({ t: 'readImage', path })
}

/** 粘贴截图落盘（P3；宿主回包 imagePasted（相对路径）/ imagePasteFailed（错误提示）） */
export function sendImagePaste(dataBase64: string, mdPath: string | null): void {
  send({ t: 'imagePaste', dataBase64, mdPath })
}

/** 定时备份（P3 Task 5，fire-and-forget；宿主不回包） */
export function sendBackupSave(tabs: { path: string; text: string }[]): void {
  send({ t: 'backupSave', tabs })
}

/** 读取某文件的备份文本（P3 Task 5；宿主回 backupContent） */
export function sendReadBackup(path: string): void {
  send({ t: 'readBackup', path })
}

/** 清空全部备份（P3 Task 5 横幅「忽略并清除」，fire-and-forget） */
export function sendClearBackups(): void {
  send({ t: 'clearBackups' })
}

/** 大文件行窗口读取（P3 Task 6；宿主回 linesRead） */
export function sendReadLines(path: string, encoding: string, startLine: number, count: number): void {
  send({ t: 'readLines', path, encoding, startLine, count })
}

/** 独立日志窗口及多文件搜索，使用现有命令的可选参数，不改命令表。 */
export function sendLogWindow(log: LogViewRequest, startLine = 1, count = 500): void {
  send({ t: 'readLines', path: log.paths[0] ?? '', encoding: 'UTF-8', startLine, count, log })
}
export function sendLogSearch(log: LogViewRequest, pattern: string, caseSensitive: boolean, wholeWord: boolean): void {
  send({ t: 'searchInFiles', root: '', pattern, caseSensitive, wholeWord, filters: [], log })
}
export function sendLogPick(viewId: number, requestId: number): void {
  send({ t: 'fileOpen', log: { viewId, requestId } })
}
export function sendLogCancel(requestId: number): void {
  send({ t: 'searchCancel', scope: 'logs', previewId: requestId })
}

/** 大文件切片写回（P3 Task 6；宿主回 sliceSaved / fileIOError） */
export function sendWriteSlice(
  path: string,
  encoding: string,
  startLine: number,
  endLine: number,
  totalLinesBefore: number,
  text: string,
): void {
  send({ t: 'writeSlice', path, encoding, startLine, endLine, totalLinesBefore, text })
}

/** 大文件流式全文查找（P3 Task 6，P4 后台化；seq 递增使宿主在途旧查询失效；
 * 宿主后台线程回 searchProgress / searchResult（增量批次 + 终包）） */
export function sendSearchFile(
  seq: number,
  path: string,
  encoding: string,
  conditions: { connector: Connector | null; rule: Rule; text: string; caseSensitive: boolean }[],
): void {
  send({ t: 'searchFile', seq, path, encoding, conditions })
}

/** 取消在途大文件查找（P4 后台化；宿主使活动序号失效，扫描线程静默退出） */
export function sendSearchCancel(): void {
  send({ t: 'searchCancel' })
}

/** 命中行提取（查找面板「导出命中行」）：宿主后台流式复扫收集命中行全文，
 * 回 searchExtractResult（text 按文件序拼接，行数/字符双上限截断） */
export function sendSearchFileExtract(
  path: string,
  encoding: string,
  conditions: { connector: Connector | null; rule: Rule; text: string; caseSensitive: boolean }[],
): void {
  send({ t: 'searchFileExtract', path, encoding, conditions })
}

/** 缓存信息查询（P3 Task 7；宿主回 cacheInfoResult） */
export function sendCacheInfo(): void {
  send({ t: 'cacheInfo' })
}

/** 设置缓存位置（P3 Task 7；宿主回 cacheSetDone，重启生效） */
export function sendCacheSetUdf(path: string): void {
  send({ t: 'cacheSetUdf', path })
}

/** 浏览缓存目录（P3 Task 7；宿主回 cachePicked，path=null = 取消） */
export function sendCacheBrowse(): void {
  send({ t: 'cacheBrowse' })
}

/** 计划下次启动清理缓存（P3 Task 7；宿主回 cacheCleanScheduled） */
export function sendCacheClean(): void {
  send({ t: 'cacheClean' })
}

/** 便携模式切换（P3 Task 7；宿主回 portableSetDone，重启生效） */
export function sendPortableSet(enabled: boolean): void {
  send({ t: 'portableSet', enabled })
}

/** 打开工作区（P4；宿主弹目录选择对话框，回 workspaceRoot） */
export function sendWorkspaceOpen(): void {
  send({ t: 'workspaceOpen' })
}

/** 列目录一层（P4 工作区懒加载展开；宿主回 workspaceEntries） */
export function sendWorkspaceList(path: string): void {
  send({ t: 'workspaceList', path })
}

/** 查询最近工作区（P4 后迭代；宿主回 recentWorkspacesList） */
export function sendRecentWorkspaces(): void {
  send({ t: 'recentWorkspaces' })
}

/** 打开指定最近工作区（P4 后迭代；宿主回 workspaceRoot，null = 目录不存在） */
export function sendWorkspaceOpenPath(path: string): void {
  send({ t: 'workspaceOpenPath', path })
}

/** 从最近工作区列表移除记录（P4 后迭代；仅删记录，宿主回 recentWorkspacesList） */
export function sendWorkspaceRemove(path: string): void {
  send({ t: 'workspaceRemove', path })
}

/** 设置/清除工作区别名（P4 后迭代；alias trim 后空串 = 清除、超 64 字符宿主拒绝；
 * 宿主回 recentWorkspacesList（无论成功与否均回最新列表）） */
export function sendWorkspaceAliasSet(path: string, alias: string): void {
  send({ t: 'workspaceAliasSet', path, alias })
}

/** 通用目录选择（P4；宿主回 folderPicked，null = 取消） */
export function sendPickFolder(): void {
  send({ t: 'pickFolder' })
}

/** 跨文件查找（P4；宿主回 searchInFilesResult） */
export function sendSearchInFiles(
  root: string,
  pattern: string,
  caseSensitive: boolean,
  wholeWord: boolean,
  filters: string[],
  previewId?: number,
): void {
  send({ t: 'searchInFiles', root, pattern, caseSensitive, wholeWord, filters, previewId })
}

/** 跨文件替换（P4；宿主回 replaceInFilesResult；替换前文本由宿主留底备份） */
/** 取消指定 previewId 的跨文件扫描，不影响大文件查找。 */
export function sendSearchInFilesCancel(previewId: number): void {
  send({ t: 'searchCancel', scope: 'inFiles', previewId })
}

export function sendReplaceInFiles(
  root: string,
  pattern: string,
  replacement: string,
  caseSensitive: boolean,
  wholeWord: boolean,
  filters: string[],
  previewId: number,
): void {
  send({ t: 'replaceInFiles', root, pattern, replacement, caseSensitive, wholeWord, filters, previewId })
}

/** 运行外部命令（P4 运行菜单；宿主分离启动，回 runCommandResult） */
export function sendRunCommand(command: string): void {
  send({ t: 'runCommand', command })
}

/** 选择对比目标文件（P4 文件对比；宿主弹文件对话框，回 diffLoaded / diffCancelled） */
export function sendDiffPick(): void {
  send({ t: 'diffPick' })
}

/* ---------- P-A 插件体系 ---------- */

/** 查询插件列表（宿主回 pluginListResult） */
export function sendPluginList(): void {
  send({ t: 'pluginList' })
}

/** 启用/禁用插件（重启生效；宿主回 pluginSetEnabledResult） */
export function sendPluginSetEnabled(id: string, enabled: boolean): void {
  send({ t: 'pluginSetEnabled', id, enabled })
}

/** 卸载插件（删除目录，重启生效；宿主回 pluginUninstallResult） */
export function sendPluginUninstall(id: string): void {
  send({ t: 'pluginUninstall', id })
}

/* ---------- 关于对话框内存监控 ---------- */

/** 内存占用查询（宿主回 memInfoResult） */
export function sendMemInfo(): void {
  send({ t: 'memInfo' })
}

/** 修剪工作集释放内存（宿主回 memReleaseResult） */
export function sendMemRelease(): void {
  send({ t: 'memRelease' })
}

/** 第三方许可清单查询（宿主回 licenseNoticesResult） */
export function sendLicenseNotices(): void {
  send({ t: 'licenseNotices' })
}

/* ---------- 会议纪要（M1） ---------- */

export function sendMeetingCreateDraft(project: string, title: string, participants: import('./protocol').Participant[]): void {
  send({ t: 'meetingCreateDraft', project, title, participants })
}

export function sendMeetingStartDraft(meetingId: string): void {
  send({ t: 'meetingStartDraft', meetingId })
}

export function sendMeetingUpdateParticipants(meetingId: string, participants: import('./protocol').Participant[]): void {
  send({ t: 'meetingUpdateParticipants', meetingId, participants })
}

/** 暂停（计时冻结；宿主回 meetingActionResult） */
export function sendMeetingPause(): void {
  send({ t: 'meetingPause' })
}

/** 继续 */
export function sendMeetingResume(): void {
  send({ t: 'meetingResume' })
}

/** 结束会议（≠ 退出模式） */
export function sendMeetingStop(): void {
  send({ t: 'meetingStop' })
}

/** 取消会议（目录保留） */
export function sendMeetingCancel(): void {
  send({ t: 'meetingCancel' })
}

/** 状态查询（事件丢失兜底轮询） */
export function sendMeetingStatus(): void {
  send({ t: 'meetingStatus' })
}

/** 手工记录节流落盘（前端 2s 节流后调用） */
export function sendMeetingNotes(text: string): void {
  send({ t: 'meetingNotes', text })
}

/** 录音开（M1 预留，M2 接采集线程） */
export function sendMeetingRecordOn(): void {
  send({ t: 'meetingRecordOn' })
}

/** 录音关（M1 预留） */
export function sendMeetingRecordOff(): void {
  send({ t: 'meetingRecordOff' })
}

/** 生成纪要（M3：手工记录全文 + 标题/参会人快照；宿主后台线程 LLM 双源总结，
 * 回 meetingSummaryResult。项目/存储目录不变） */
export function sendMeetingSummarize(text: string, title?: string, participants?: string[]): void {
  const msg: { t: 'meetingSummarize'; text: string; title?: string; participants?: string[] } = { t: 'meetingSummarize', text }
  if (title !== undefined && title !== '') msg.title = title
  if (participants !== undefined && participants.length > 0) msg.participants = participants
  send(msg)
}

/** 转写段确认整理（M3：按 seq 改说话人/文本；宿主落盘后回 transcript 事件确认） */
export function sendMeetingUpdateTranscript(seq: number, speaker: string, text: string): void {
  send({ t: 'meetingUpdateTranscript', seq, speaker, text })
}

/** 段级翻译（LLM 短超时；译文经 transcript 事件对账） */
export function sendMeetingTranslateSeg(meetingId: string, seq: number): void {
  send({ t: 'meetingTranslateSeg', meetingId, seq })
}

/** 单段重转（失败占位段重入 ASR 队列；宿主按 seq upsert） */
export function sendMeetingRetrySeg(meetingId: string, seq: number): void {
  send({ t: 'meetingRetrySeg', meetingId, seq })
}

/** 导入录音（宿主开 WAV 选择器 → 建草稿 → 内嵌引擎转写）；resume=true 只续跑既有作业 */
export function sendMeetingImportAudio(resume = false): void {
  send({ t: 'meetingImportAudio', resume })
}

/** 取消转写作业（jobId 空 = 当前作业；不改会议阶段、不删录音） */
export function sendMeetingTranscriptionCancel(jobId = ''): void {
  send({ t: 'meetingTranscriptionCancel', jobId })
}

/** 原生回放会话音频（切片/合并产物；一次一个，新播先停旧）。
 * seekSample：同文件跳转（在播时不重播）；未在播从该位置起播 */
export function sendMeetingPlayAudio(name: string, seekSample?: number): void {
  send({ t: 'meetingPlayAudio', name, ...(seekSample !== undefined ? { seekSample } : {}) })
}

/** 在播文件内跳转（进度条拖动；幂等） */
export function sendMeetingSeekAudio(sample: number): void {
  send({ t: 'meetingSeekAudio', sample })
}

/** 停止回放（幂等） */
export function sendMeetingStopAudio(): void {
  send({ t: 'meetingStopAudio' })
}

/** 会议历史列表（全阶段；宿主回 meetingListResult） */
export function sendMeetingList(): void {
  send({ t: 'meetingList' })
}

/** 打开会话（历史进入/恢复；宿主回 meetingOpenResult 全量快照） */
export function sendMeetingOpen(id: string): void {
  send({ t: 'meetingOpen', id })
}

/** 主题改会话目录名（宿主消毒+去重后 rename，回 actionResult） */
export function sendMeetingRename(title: string): void {
  send({ t: 'meetingRename', title })
}

/** 会议模式打开（本地 ASR 子进程自动拉起） */
export function sendMeetingModeOn(): void {
  send({ t: 'meetingModeOn' })
}

/** 会议模式关闭（本地 ASR 子进程自动结束） */
export function sendMeetingModeOff(): void {
  send({ t: 'meetingModeOff' })
}

/** 归档未完结会话（直接落 cancelled，不载入） */
export function sendMeetingArchive(id: string): void {
  send({ t: 'meetingArchive', id })
}

/** Retry safe migration of retained meeting roots into the active root. */
export function sendMeetingStorageMigrate(): void {
  send({ t: 'meetingStorageMigrate' })
}

/** 会议检索（Task 6；mode=lexical 本轮实装，semantic/hybrid 由 store 降级不外发；
 * 宿主检索命令实现前回包缺位，前端超时回退本地历史扫描） */
export function sendMeetingSearch(
  query: string,
  mode: MeetingSearchMode = 'lexical',
  project?: string,
  limit?: number,
): void {
  const msg: MeetingSearchMessage = { t: 'meetingSearch', query, mode }
  if (project !== undefined && project !== '') msg.project = project
  if (limit !== undefined) msg.limit = limit
  send(msg)
}

/** 资源管理器定位会话产物（name 限纯文件名，宿主二次校验目录内） */
export function sendMeetingReveal(name: string): void {
  send({ t: 'meetingReveal', name })
}

/** 合并当前会话全部切片为完整录音（会议详情「总录音回放」；宿主后台线程合并后回包） */
export function sendMeetingAudioMerge(): void {
  send({ t: 'meetingAudioMerge' })
}

/* ---------- 会议设置/参会人档案（P7-M6） ---------- */

export function sendMeetingSettingsGet(): void {
  send({ t: 'meetingSettingsGet' })
}

export function sendMeetingSettingsSet(patch: Partial<import('./protocol').MeetingSettingsPayload>): void {
  send({ t: 'meetingSettingsSet', patch })
}

export function sendMeetingProfilesGet(): void {
  send({ t: 'meetingProfilesGet' })
}

export function sendMeetingProfileSave(profile: import('./protocol').MeetingProfilePayload): void {
  send({ t: 'meetingProfileSave', ...profile })
}

export function sendMeetingProfileDelete(name: string): void {
  send({ t: 'meetingProfileDelete', name })
}
