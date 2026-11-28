/**
 * 会议纪要状态（M1，设计 v1.1 会议模式全屏工作台）：
 * phase/计时（宿主权威 + 本地秒针平滑）/手工记录文本与节流落盘/转写段数组（M1 占位）
 * /meetingEvent seq 去重/桥命令封装。
 * 计时对账：宿主回包（actionResult/statusResult）携带权威 seconds，本地每秒自增仅在
 * recording 相位生效（暂停冻结），回包到达即归零重锚——事件丢失经低频轮询兜底收敛。
 * 转写插入桥：TranscriptStream 的「引用到笔记」经 insertRequest 递交给 NotesPane
 * （编辑器第二实例在其内部，跨组件不直接持有编辑器引用）。
 */

import { defineStore } from 'pinia'
import { t } from '../i18n'
import { useMeetingConfig } from '../stores/meetingConfig'
import {
  sendMeetingArchive,
  sendMeetingAudioMerge,
  sendMeetingCancel,
  sendMeetingCreateDraft,
  sendMeetingList,
  sendMeetingModeOff,
  sendMeetingModeOn,
  sendMeetingNotes,
  sendMeetingOpen,
  sendMeetingPause,
  sendMeetingRecordOff,
  sendMeetingRecordOn,
  sendMeetingRename,
  sendMeetingReveal,
  sendMeetingResume,
  sendMeetingSearch,
  sendMeetingStartDraft,
  sendMeetingStorageMigrate,
  sendMeetingStatus,
  sendMeetingImportAudio,
  sendMeetingPlayAudio,
  sendMeetingSeekAudio,
  sendMeetingStopAudio,
  sendMeetingRetrySeg,
  sendMeetingTranscriptionCancel,
  sendMeetingStop,
  sendMeetingSummarize,
  sendMeetingTranslateSeg,
  sendMeetingUpdateParticipants,
  sendMeetingUpdateTranscript,
} from '../bridge/client'
import type {
  MeetingAudioMergeResultMessage,
  MeetingCreateResultMessage,
  MeetingEventMessage,
  MeetingListResultMessage,
  MeetingOpenResultMessage,
  MeetingPhase,
  MeetingSearchItem,
  MeetingSearchMode,
  MeetingSearchResultMessage,
  MeetingStatusResultMessage,
  MeetingStorageMigrateResultMessage,
  MeetingStorageMigrationSource,
  MeetingSummary,
  MeetingSummaryResultMessage,
  Participant,
} from '../bridge/protocol'

/** 宿主默认项目目录名（groupMeetingsByProject/openMeeting 匹配用；与宿主
 * meeting.rs 目录构建镜像——展示文案 meeting.defaultProject 是 i18n 键不能混用） */
export const DEFAULT_PROJECT = '默认会议'

/** 会议历史列表条目（全阶段） */
export type MeetingListItem = MeetingSummary

export interface MeetingProjectGroup {
  project: string
  meetings: MeetingListItem[]
}

/** 项目按最近会议倒序；项目内按真实创建时间倒序。 */
export function groupMeetingsByProject(items: MeetingListItem[]): MeetingProjectGroup[] {
  const groups = new Map<string, MeetingListItem[]>()
  for (const item of items) {
    const key = item.project === DEFAULT_PROJECT ? '' : item.project
    const group = groups.get(key) ?? []
    group.push(item)
    groups.set(key, group)
  }
  return [...groups.entries()]
    .map(([project, meetings]) => ({ project, meetings: meetings.sort((a, b) => b.createdAt - a.createdAt) }))
    .sort((a, b) => (b.meetings[0]?.createdAt ?? 0) - (a.meetings[0]?.createdAt ?? 0))
}

export function participantTooltip(profile: Participant): string {
  return [profile.name, profile.organization, profile.title, profile.contact].filter((value) => value.trim() !== '').join('\n')
}

/** 转写段编辑的说话人候选条目（参会人副行 = 单位 · 职务；转写说话人副行 = 标记文案） */
export interface SpeakerCandidate {
  name: string
  sub: string
}

/** 说话人候选表：参会人优先、按名去重；转写中已出现但不在参会人的排后面。
 * fromTranscriptLabel = i18n「转写中出现」文案（调用方传入避免 store 依赖 i18n）。 */
export function buildSpeakerCandidates(
  participants: Participant[],
  transcriptSpeakers: string[],
  fromTranscriptLabel: string,
): SpeakerCandidate[] {
  const out: SpeakerCandidate[] = []
  const seen = new Set<string>()
  for (const p of participants) {
    if (p.name.trim() === '' || seen.has(p.name)) continue
    seen.add(p.name)
    out.push({
      name: p.name,
      sub: [p.organization, p.title].map((v) => v.trim()).filter((v) => v !== '').join(' · '),
    })
  }
  for (const name of transcriptSpeakers) {
    if (name === '' || seen.has(name)) continue
    seen.add(name)
    out.push({ name, sub: fromTranscriptLabel })
  }
  return out
}

/** 候选按输入子串过滤（大小写不敏感；空白 = 全量） */
export function filterSpeakerCandidates(candidates: SpeakerCandidate[], query: string): SpeakerCandidate[] {
  const needle = query.trim().toLocaleLowerCase()
  if (needle === '') return candidates
  return candidates.filter((c) => c.name.toLocaleLowerCase().includes(needle))
}

/** 段 → 切片文件映射（回放定位）：
 * ① 句级段（2026-10-24 实时模式）带 startSample：按 15s 窗口算所属切片，
 *    录音列表在场时精确验证，不在场（极端情况）回退计算值；
 * ② 旧 15s 片段（无样本坐标）：seq 即切片号，精确匹配；
 * ③ 无录音列表的旧数据：30 秒节奏估算（历史会话兜底）。 */
export function recordingForTranscript(
  segment: Pick<TranscriptSegment, 'seq' | 't0' | 'startSample'>,
  recordings: string[],
  chunksTotal: number,
): string | null {
  const chunkAt = (index: number): string => `chunk-${String(index).padStart(3, '0')}.wav`
  const byIndex = (index: number): string | null => {
    const want = chunkAt(index)
    const hit = recordings.find((name) => name.toLowerCase() === want.toLowerCase())
    if (hit !== undefined) return hit
    return recordings.length === 0 && index >= 1 ? want : null
  }
  if (segment.startSample !== undefined) {
    return byIndex(Math.floor(segment.startSample / 240000) + 1)
  }
  const seqPattern = new RegExp(`^chunk-${String(segment.seq).padStart(3, '0')}\.wav$`, 'i')
  const exact = recordings.find((name) => seqPattern.test(name))
  if (exact !== undefined) return exact
  if (recordings.length > 0) return null
  if (chunksTotal === 0) return null
  // 30s = 旧切片节奏（只服务无映射的老会话）
  const index = Math.min(chunksTotal, Math.max(1, Math.floor(segment.t0 / 30) + 1))
  return chunkAt(index)
}

/** 转写段（M1 占位：M2 由 transcript 事件填充；形状与 meeting.json 段落数组镜像） */
export interface TranscriptSegment {
  seq: number
  speaker: string
  text: string
  /** 段起始秒（会议计时） */
  t0: number
  /** 段终点秒（内嵌 ASR 段携带；旧宿主/人工段缺省缺位） */
  t1?: number
  /** 精确音频定位（样本索引；内嵌 ASR 段携带） */
  startSample?: number
  endSample?: number
  ok: boolean
  /** LLM 译文（段级「翻译」产物；undefined = 未翻译） */
  translation?: string
  /** ASR 识别源语言（zh/en/…）；原文是 text，译文是 translation，两者不混用 */
  sourceLang?: string
  /** true = chunkDone 占位段（切片已入队，transcript 事件未回；准流式反馈） */
  pending?: boolean
}

/** 完整录音合并产物文件名（会议详情「总录音回放」；宿主 meeting.rs FULL_RECORDING_NAME 镜像，
 * 经 app.local/meeting-audio/ 回放通道取当前会话目录） */
export const FULL_RECORDING_FILE = 'recording-full.wav'

/** 引擎状态文案键（工作台胶囊与设置面板状态行共用）。
 * `supported:false` = 本构建根本没有 ASR 运行时，不能再说「未检测到内置引擎，
 * 将使用云端识别或手填路径」——云端与手填路径在同一构建里同样不存在。 */
export function localEngineTextKey(
  engine: { bundled: boolean; running: boolean; supported?: boolean } | null,
): string {
  if (engine === null) return 'st.localAsrStatus'
  if (engine.supported === false) return 'st.localAsrUnsupported'
  if (engine.running) return 'st.localAsrRunning'
  if (engine.bundled) return 'st.localAsrBundled'
  return 'st.localAsrMissing'
}

/** meetingNotes 节流间隔（设计：2s） */
const NOTES_THROTTLE_MS = 2000
/** meetingStatus 兜底轮询间隔（设计：低频轮询对账） */
export const STATUS_POLL_MS = 5000

/** 宿主检索回包等待上限：超时未见 meetingSearchResult 即降级本地历史扫描
 * （宿主检索命令未实现/白名单忽略时必然走到此回退；宿主实现后回包先到则取消） */
export const SEARCH_FALLBACK_MS = 1200
/** 本地回退扫描/宿主缺省返回条数上限 */
export const SEARCH_DEFAULT_LIMIT = 50

/**
 * 本地历史扫描（无数据库回退，Task 6）：对已加载的会议列表做标题/项目
 * 大小写不敏感子串匹配，命中产出 kind='meeting' 的元数据条目（snippet = 命中
 * 字段原文，t0/t1 = null——不读会议正文，不伪造转写命中）。
 * createdAt 倒序；project 过滤（空串 = 不过滤）；limit 缺省 SEARCH_DEFAULT_LIMIT。
 */
export function searchMeetingHistory(
  items: MeetingListItem[],
  query: string,
  project?: string,
  limit: number = SEARCH_DEFAULT_LIMIT,
): MeetingSearchItem[] {
  const q = query.trim().toLocaleLowerCase()
  if (q === '') return []
  const hits: MeetingSearchItem[] = []
  for (const item of [...items].sort((a, b) => b.createdAt - a.createdAt)) {
    if (project !== undefined && project !== '' && item.project !== project) continue
    const matched = [item.title, item.project].find((text) => text !== '' && text.toLocaleLowerCase().includes(q))
    if (matched === undefined) continue
    hits.push({
      meetingId: item.id,
      project: item.project,
      title: item.title,
      kind: 'meeting',
      snippet: matched,
      createdAt: item.createdAt,
      t0: null,
      t1: null,
      dir: item.dir,
    })
    if (hits.length >= limit) break
  }
  return hits
}

/** notes 节流定时器（store 单例，模块级持有即可；不进 $reset 快照） */
let notesTimer: number | undefined

/** 纪要生成超时兜底（宿主 LLM 240s 上限 + 投递余量）：回包丢失时强解 summaryBusy，
 * 否则暂停/停止/取消/复位全被锁死且无出口（P1 修复） */
const SUMMARY_TIMEOUT_MS = 300_000
let summaryTimer: number | undefined

/** meetingOpen 回包等待上限（宿主不回包/丢包时强解 openingId，否则后续打开全被挡） */
const OPEN_TIMEOUT_MS = 15_000
let openTimer: number | undefined

function clearSummaryTimer(): void {
  if (summaryTimer !== undefined) {
    window.clearTimeout(summaryTimer)
    summaryTimer = undefined
  }
}

function clearOpenTimer(): void {
  if (openTimer !== undefined) {
    window.clearTimeout(openTimer)
    openTimer = undefined
  }
}

/** updateTranscript 受理回包 FIFO 队列（宿主按提交序回包；模块级不进快照）。
 * 确认 transcript 事件**不**摘队列——连续保存两段且后一段受理失败时，先到的事件
 * 会清队首草稿，若同时摘队列会让失败回包错配/落空，草稿永久 pending（P0 修复） */
const editAckQueue: number[] = []

/** 检索回退定时器（模块级单例；宿主回包/新检索/复位时取消，不进 $reset 快照） */
let searchFallbackTimer: number | undefined

function clearSearchFallback(): void {
  if (searchFallbackTimer !== undefined) {
    window.clearTimeout(searchFallbackTimer)
    searchFallbackTimer = undefined
  }
}

export const useMeeting = defineStore('meeting', {
  state: () => ({
    phase: 'idle' as MeetingPhase,
    meetingId: null as string | null,
    /** 会话目录（宿主建会回包；状态栏 tooltip 展示落盘位置） */
    dir: null as string | null,
    /** 会议元信息（M1 前端侧持有；project 空 = 宿主落「默认会议」目录） */
    title: '',
    project: '',
    /** 参会人（chips 添加模式；summarize 送姓名数组） */
    participants: [] as Participant[],
    /** 参会人输入与历史档案搜索 */
    participantInput: '',
    participantSearch: '',
    /** 独立新建会议弹窗；createStartAfterSave 关联异步 create 回包。 */
    createDialogOpen: false,
    /** 项目名预填锁定（首页项目分组「新建会议」入口带入；true = 弹窗内项目只读） */
    projectLocked: false,
    createBusy: false,
    createStartAfterSave: false,
    /** 手工记录全文（NotesPane 内容镜像；2s 节流经 meetingNotes 落盘） */
    notes: '',
    /** 宿主权威计时秒 + 本地秒针（recording 相位自增，回包重锚归零） */
    seconds: 0,
    localTick: 0,
    /** 转写段数组（M1 占位空；M2 transcript 事件驱动追加） */
    transcripts: [] as TranscriptSegment[],
    chunksDone: 0,
    chunksTotal: 0,
    lastTranscript: null as string | null,
    /** 最近一次错误（状态栏「上次错误」） */
    lastError: null as string | null,
    /** 录音开关（M1 仅标记；M2 接采集线程） */
    recordOn: false,
    /** 转写流跟随滚动开关（悬停暂停由组件侧叠加） */
    follow: true,
    /** 工作台最小化（状态栏内置项消费；会议管线宿主自治不中断） */
    minimized: false,
    /** 事件 seq 去重水位（小于等于水位 = 迟到/重复包，丢弃） */
    seqLast: 0,
    /** 转写 → 手工记录插入请求（tick 递增驱动 NotesPane watch） */
    insertRequest: null as { tick: number; text: string } | null,
    /** 纪要生成中（宿主受理到回包全程；期间锁破坏性命令与退出，退出降级最小化） */
    summaryBusy: false,
    /** 最近一次纪要生成错误（保留旧结果供查看，重试不丢） */
    summaryError: null as string | null,
    /** 最近一次成功的纪要（宿主落盘 minutes.md 的镜像；null = 从未生成成功） */
    summaryResult: null as { markdown: string; path: string | null } | null,
    /** 左栏视图切换：notes = 手工记录，result = 纪要结果（无结果时不可切） */
    summaryView: 'notes' as 'notes' | 'result',
    /** 转写段编辑草稿（seq → 草稿；pending = 已发宿主等确认事件） */
    transcriptEdits: {} as Record<number, { speaker: string; text: string; pending: boolean; error: string | null }>,
    /** 会议历史列表（进入模式/返回首页时刷新；含 done/cancelled 全阶段） */
    history: [] as MeetingListItem[],
    /** 视图：list = 会议列表首页，workbench = 工作台（新建/进行/查看） */
    view: 'list' as 'list' | 'workbench',
    /** 正在打开的会话 id（meetingOpen 回包对账） */
    openingId: null as string | null,
    /** 纪要全文（历史查看用；meetingOpen/summaryResult 双通道填充） */
    minutes: null as string | null,
    /** 回放音频（当前打开会话的 chunk-NNN.wav 文件名数组） */
    recordings: [] as string[],
    /** 完整录音合并状态（会议详情「总录音回放」）：none = 未合并，merging = 宿主
     * 后台线程合并中，ready = recording-full.wav 可播。切片集合变化即失效重建。 */
    fullAudioState: 'none' as 'none' | 'merging' | 'ready',
    createdAt: 0,
    /** 本地转写引擎状态（meetingStatusResult.localEngine 对账；null = 宿主未上报旧版） */
    localEngine: null as { bundled: boolean; running: boolean; kind?: 'whisper' | 'sherpa'; modelType?: 'sense-voice' | 'fire-red-ctc' | 'qwen3-asr'; stage?: string; packageId?: string; missing?: string; supported?: boolean } | null,
    /** 转写作业进度（transcriptionState 事件对账；null = 无在途/最近作业） */
    transcribeJob: null as { jobId: string; stage: string; processed: number; total: number; succeeded: number; failed: number; noSpeech: number; error: string | null } | null,
    /** 导入录音受理在途（actionResult 收口） */
    importBusy: false,
    /** 原生回放在播文件名（null = 未在播；playbackFinished 事件复位） */
    playingFile: null as string | null,
    playingMeetingStart: 0,
    /** 原生回放实例代次（迟到事件只能命中同一实例） */
    playbackId: null as number | null,
    /** 回放进度（样本；playbackPosition 事件 100ms 对账；null = 未在播） */
    playbackPos: null as { positionSample: number; totalSamples: number } | null,
    /** 暂停在位文件（宿主 WASAPI 无 pause：暂停 = 停播并记住片内样本，继续 = 从该样本重播） */
    pausedFile: null as string | null,
    /** 暂停点（片内样本，与 playbackPos.positionSample 同坐标） */
    pausedAtSample: 0,
    /** 暂停文件起点（会议绝对样本；切片 = 片号×15s，完整录音恒 0） */
    pausedMeetingStart: 0,
    /** 最后一次上报的总样本数（暂停/播完后播放条仍要显示时长） */
    lastTotalSamples: 0,
    /** 本端主动 Stop 引发的 playbackFinished 不得改写成「播完停在 00:00」 */
    finishSuppressed: false,
    /** 麦克风音量（0~1；audioLevel 事件 250ms 对账；录音中断流 = 归零平线） */
    level: 0,
    /** LLM 已配置（meetingStatusResult.llmConfigured 对账；段级翻译按钮可用性） */
    llmConfigured: false,
    /** 本构建是否包含 LLM 纪要生成（llmSupported 对账；旧宿主缺位 = 视为包含，
     * 与 llmConfigured 分工：supported 是能力有无，configured 是有没有填地址） */
    llmSupported: true,
    /** 段级翻译在途 seq（单飞；actionResult 收口） */
    translateBusySeq: null as number | null,
    /** 单段重转在途 seq（transcript 事件收口） */
    retryBusySeq: null as number | null,
    /** Storage migration state; presentation is intentionally deferred to Task 6. */
    storageMigrationBusy: false,
    storageMigrationRetryable: false,
    storageMigrationSources: [] as MeetingStorageMigrationSource[],
    /** 会议检索（Task 6）：searchQuery 空 = 未在检索视图；searchMode 记录实际执行
     * 模式（semantic/hybrid 降级后为 lexical）；degraded/error 承载降级原因 */
    searchBusy: false,
    searchQuery: '',
    searchMode: 'lexical' as MeetingSearchMode,
    searchItems: [] as MeetingSearchItem[],
    searchDegraded: false,
    searchError: null as string | null,
  }),

  getters: {
    /** 会话进行中（含停止收尾态；退出确认/状态栏指示灯判定用） */
    isActive(state): boolean {
      return state.phase === 'recording' || state.phase === 'paused' || state.phase === 'stopping'
    },
    /** 展示计时秒（宿主权威 + recording 相位本地秒针） */
    displaySeconds(state): number {
      return state.seconds + state.localTick
    },
    /** 计时文本：MM:SS（满 1 小时进 H:MM:SS，防溢出显示错乱） */
    elapsedText(state): string {
      return formatMMSS(state.seconds + state.localTick)
    },
    /** 是否有在途转写编辑（pending = 已发宿主等确认事件） */
    hasPendingEdits(state): boolean {
      return Object.values(state.transcriptEdits).some((d) => d.pending)
    },
    /** 回放甲板打开（在播或暂停在位） */
    deckOpen(state): boolean {
      return state.playingFile !== null || state.pausedFile !== null
    },
    /** 甲板文件（在播优先） */
    deckFile(state): string | null {
      return state.playingFile ?? state.pausedFile
    },
    /** 甲板是否正在出声（false = 暂停或播完停在 00:00） */
    deckPlaying(state): boolean {
      return state.playingFile !== null
    },
    /** 甲板当前位置（片内样本；拖动预览由组件本地维护） */
    deckSample(state): number {
      if (state.playingFile !== null) return state.playbackPos?.positionSample ?? 0
      return state.pausedAtSample
    },
    /** 甲板总长（暂停/播完沿用最后一次上报） */
    deckTotal(state): number {
      return state.playbackPos?.totalSamples ?? state.lastTotalSamples
    },
    /** 甲板文件起点（会议绝对样本；seekAudio 的输入坐标） */
    deckMeetingStart(state): number {
      return state.playingFile !== null ? state.playingMeetingStart : state.pausedMeetingStart
    },
    /** 可搜索的参会人档案（宿主 SQLite 权威，meetingConfig 对账）；已选姓名排除。 */
    participantHistory(state): Participant[] {
      const query = state.participantSearch.trim().toLocaleLowerCase()
      return useMeetingConfig().profiles.filter((profile) => {
        if (state.participants.some((selected) => selected.name === profile.name)) return false
        if (query === '') return true
        return [profile.name, profile.organization, profile.title, profile.contact]
          .some((value) => value.toLocaleLowerCase().includes(query))
      })
    },
  },

  actions: {
    /* ---------- 桥命令封装 ---------- */

    /* ---------- 草稿创建/启动 ---------- */

    /** 带 project 实参 = 首页项目分组入口：预填项目名且弹窗内不可改（空项目落「默认会议」） */
    openCreateDialog(project?: string): void {
      if (this.isActive || this.createBusy) return
      this.title = ''
      this.project = project ?? ''
      this.projectLocked = project !== undefined
      this.participants = []
      this.participantInput = ''
      this.participantSearch = ''
      this.lastError = null
      this.createDialogOpen = true
    },

    closeCreateDialog(): void {
      if (!this.createBusy) this.createDialogOpen = false
    },

    createDraft(startAfterSave = false): boolean {
      if (this.createBusy || this.title.trim() === '') return false
      this.createBusy = true
      this.createStartAfterSave = startAfterSave
      this.lastError = null
      this.persistParticipantHistory()
      sendMeetingCreateDraft(this.project.trim(), this.title.trim(), this.participants.map((p) => ({ ...p })))
      return true
    },

    handleCreateResult(msg: MeetingCreateResultMessage): void {
      this.createBusy = false
      if (!msg.ok || msg.meetingId == null) {
        this.lastError = msg.error ?? '保存会议失败'
        return
      }
      this.meetingId = msg.meetingId
      this.dir = msg.dir ?? null
      this.phase = msg.phase ?? 'draft'
      // 新会话事件水位归零：防止上一会话残留的 seq 水位丢弃新会话早期事件
      // （草稿事件晚于回包到达时不丢）
      this.seqLast = 0
      this.invalidateFullAudio()
      this.createdAt = Math.floor(Date.now() / 1000)
      this.createDialogOpen = false
      if (this.createStartAfterSave) {
        this.view = 'workbench'
        sendMeetingStartDraft(msg.meetingId)
      } else {
        this.view = 'list'
        this.refreshHistory()
      }
      this.createStartAfterSave = false
    },

    startDraft(): boolean {
      if (this.meetingId === null || this.phase !== 'draft') return false
      this.saveParticipants()
      sendMeetingStartDraft(this.meetingId)
      return true
    },

    pauseMeeting(): void {
      if (this.summaryBusy) return
      sendMeetingPause()
    },
    resumeMeeting(): void {
      if (this.summaryBusy) return
      sendMeetingResume()
    },
    stopMeeting(): void {
      if (this.summaryBusy) return
      sendMeetingStop()
    },
    cancelMeeting(): void {
      if (this.summaryBusy) return
      sendMeetingCancel()
    },
    pollStatus(): void {
      sendMeetingStatus()
    },
    toggleRecord(): void {
      if (!this.isActive || this.summaryBusy) return
      if (this.recordOn) sendMeetingRecordOff()
      else sendMeetingRecordOn()
    },

    /* ---------- 纪要生成（M3，设计 §6） ---------- */

    /**
     * 生成纪要：携带手工记录全文 + 当前标题/参会人快照（元信息随会话落盘，项目/
     * 存储目录不变）。前置不满足返回 false 不发送：已有生成在途 / 无活动会话 /
     * 有在途转写编辑（确认整理未收口，快照可能不含修正）。
     */
    summarize(): boolean {
      if (this.summaryBusy || this.meetingId === null || this.hasPendingEdits) return false
      this.summaryBusy = true
      this.summaryError = null
      this.summaryView = 'result'
      clearSummaryTimer()
      summaryTimer = window.setTimeout(() => {
        summaryTimer = undefined
        if (this.summaryBusy) {
          this.summaryBusy = false
          this.summaryError = t('meeting.summaryTimeout')
        }
      }, SUMMARY_TIMEOUT_MS)
      // node 测试环境句柄是 Timeout 对象（可 unref 防拖住事件循环）；浏览器为 number
      ;(summaryTimer as unknown as { unref?: () => void })?.unref?.()
      sendMeetingSummarize(this.notes, this.title.trim(), this.participants.map((p) => p.name))
      return true
    },

    /** 纪要生成回包（异步线程经 post_to_ui 推送；meetingId 防旧会话迟到包串扰） */
    handleSummaryResult(msg: MeetingSummaryResultMessage): void {
      if (msg.meetingId !== this.meetingId) return
      clearSummaryTimer()
      this.summaryBusy = false
      if (msg.ok) {
        this.summaryResult = { markdown: msg.markdown ?? '', path: msg.path ?? null }
        this.summaryError = null
        this.summaryView = 'result'
      } else {
        // 保留旧结果供查看；错误区展示 + 重试
        this.summaryError = msg.error ?? '纪要生成失败'
      }
    },

    /* ---------- 完整录音回放（会议详情「总录音回放」，M6 后迭代） ---------- */

    /** 切片集合变化/换会话即失效：宿主按载荷总量判定缓存，重放自动重建 */
    invalidateFullAudio(): void {
      if (this.fullAudioState !== 'none') this.fullAudioState = 'none'
    },

    /**
     * 请求合并完整录音（宿主后台线程）：已 ready 幂等返回 true 可直接播；
     * merging/无会话/进行中/无切片 不发送返回 false。
     */
    mergeFullAudio(): boolean {
      if (this.fullAudioState === 'ready') return true
      if (this.fullAudioState === 'merging') return false
      if (this.meetingId === null || this.isActive) return false
      if (this.chunksTotal === 0 && this.recordings.length === 0) return false
      this.fullAudioState = 'merging'
      sendMeetingAudioMerge()
      return true
    },

    /** 合并回包（meetingId 防旧会话迟到包串扰；失败落 lastError 走状态栏） */
    handleAudioMergeResult(msg: MeetingAudioMergeResultMessage): void {
      if (msg.meetingId !== this.meetingId) return
      if (msg.ok) {
        this.fullAudioState = 'ready'
      } else {
        this.fullAudioState = 'none'
        this.lastError = msg.error ?? '录音合并失败'
      }
    },

    /* ---------- 回包/事件处理（App.vue onHostMessage 转发） ---------- */

    /** 会话动作回包：state/seconds 重锚本地计时；recordOn/Off 成功翻转开关 */
    applyState(action: string | null, state: MeetingPhase, seconds: number, error?: string): void {
      this.phase = state
      this.seconds = seconds
      this.localTick = 0
      if (error !== undefined) this.lastError = error
      else if (action !== null) this.lastError = null
      if (error === undefined && action === 'recordOn') this.recordOn = true
      if (error === undefined && action === 'recordOff') this.recordOn = false
    },

    /** App.vue meetingActionResult 统一入口（带动作名语义分发） */
    handleActionResult(msg: {
      action: string
      ok: boolean
      state: MeetingPhase
      seconds: number
      error?: string
      name?: string
      playbackId?: number
      meetingStartSample?: number
    }): void {
      this.applyState(msg.action, msg.state, msg.seconds, msg.ok ? undefined : msg.error)
      // 成功动作清陈旧错误（此前 lastError 一旦产生永不清除，旧错误永久误导）
      if (msg.ok && msg.action !== 'updateTranscript') this.lastError = null
      // summarize 受理：受理 ≠ 完成（summaryBusy 保持到 summaryResult）；
      // 仅受理失败（ok=false）即时解锁并落错误
      if (msg.action === 'summarize' && !msg.ok) {
        this.summaryBusy = false
        this.summaryError = msg.error ?? '纪要生成失败'
      }
      if (msg.action === 'updateTranscript') {
        this.ackTranscriptEdit(msg.ok, msg.ok ? '' : msg.error ?? '保存失败')
      }
      if (msg.action === 'translateSeg') {
        this.translateBusySeq = null
        if (!msg.ok) this.lastError = msg.error ?? '翻译失败'
      }
      if (msg.action === 'retrySeg' && !msg.ok) {
        this.retryBusySeq = null
        this.lastError = msg.error ?? '重转失败'
      }
      if (msg.action === 'playAudio') {
        if (msg.ok && typeof msg.name === 'string' && typeof msg.playbackId === 'number') {
          this.playingFile = msg.name
          this.playbackId = msg.playbackId
          // 片内偏移以宿主回报为准（切片长度可变：续录尾片不再按 15s 推算）
          this.playingMeetingStart =
            typeof msg.meetingStartSample === 'number'
              ? msg.meetingStartSample
              : msg.name === FULL_RECORDING_FILE
                ? 0
                : (Number(msg.name.slice(6, 9)) - 1) * 240000
          this.playbackPos = null
          this.lastTotalSamples = 0
          this.finishSuppressed = false
          this.pausedFile = null
          this.pausedAtSample = 0
          this.pausedMeetingStart = 0
        } else if (!msg.ok) {
          this.playingFile = null
          this.playbackId = null
          this.playbackPos = null
          this.lastError = msg.error ?? '录音播放失败'
        }
      }
      if (msg.action === 'seekAudio' && !msg.ok) this.lastError = msg.error ?? '跳转失败'
      if (msg.action === 'importAudio') {
        this.importBusy = false
        if (!msg.ok && msg.error !== undefined && msg.error !== '已取消选择录音文件') {
          this.lastError = msg.error
        }
      }
      if (msg.action === 'transcriptionCancel' && !msg.ok) {
        this.lastError = msg.error ?? '取消失败'
      }
      if (msg.action === 'start' && msg.ok) {
        this.phase = msg.state
        this.view = 'workbench'
      }
      if (msg.action === 'updateParticipants' && !msg.ok) {
        this.lastError = msg.error ?? '保存参会人失败'
      }
      // M4 恢复/归档对账（meetingOpen 已统一承载恢复场景）
      if (msg.action === 'archive' && msg.ok) {
        this.refreshHistory() // 列表页归档：刷新历史
      }
      if (msg.action === 'rename' && msg.ok) {
        // 主题 → 目录名已生效：对账 dir 尾段（宿主已更新 MEETING_DIR）
        if (this.dir !== null) {
          const renamed = this.history.find((h) => h.id === this.meetingId)
          if (renamed !== undefined) this.dir = renamed.dir
        }
      }
    },

    handleStatusResult(msg: MeetingStatusResultMessage): void {
      this.applyState(null, msg.state, msg.seconds)
      const chunksChanged = msg.chunksTotal !== this.chunksTotal
      this.chunksDone = msg.chunksDone
      this.chunksTotal = msg.chunksTotal
      // 切片集合变化（续录补片/恢复重转）→ 已合并完整录音失效
      if (chunksChanged) this.invalidateFullAudio()
      this.lastTranscript = msg.lastTranscript
      // 新建弹窗/创建在途时参会人是本地草稿（宿主尚无权威副本），不对账——
      // 否则 5s 状态轮询把用户刚选的参会人清空（冒烟实修：弹窗停留超轮询周期必现）
      if (msg.participants !== undefined && !this.createDialogOpen && !this.createBusy) {
        this.participants = msg.participants.map((p) => ({ ...p }))
      }
      if (msg.createdAt !== undefined) this.createdAt = msg.createdAt
      if (msg.recordings !== undefined) this.recordings = [...msg.recordings]
      // 本地转写引擎状态对账（宿主未上报 = 旧版缺位，保持现值）
      if (msg.localEngine !== undefined) this.localEngine = { ...msg.localEngine }
      // 实时录音态跟随宿主权威（开始会议自动开录音；5s 轮询 + 状态查询即时对账）
      if (msg.localEngine?.recording !== undefined) this.recordOn = msg.localEngine.recording
      // LLM 配置状态对账（旧宿主缺位 = 保持现值）
      if (msg.llmConfigured !== undefined) this.llmConfigured = msg.llmConfigured
      if (msg.llmSupported !== undefined) this.llmSupported = msg.llmSupported
      // M4：transcripts 全量对账（恢复/重连后以宿主为权威；在途编辑草稿保留）。
      // chunkDone 占位段（转写进行中）不被对账抹掉——宿主只在 ASR 完成才落段，
      // 转写耗时跨过 5s 轮询时占位卡曾被清空、事件到达再闪回（P1 修复）
      if (msg.transcripts !== undefined) {
        const host = msg.transcripts.map((p) => ({
          seq: p.seq, speaker: p.speaker, text: p.text, t0: p.t0, ok: p.ok,
          ...(p.t1 !== undefined ? { t1: p.t1 } : {}),
          ...(p.startSample !== undefined ? { startSample: p.startSample } : {}),
          ...(p.endSample !== undefined ? { endSample: p.endSample } : {}),
          ...(p.translation !== undefined ? { translation: p.translation } : {}),
          ...(p.sourceLang !== undefined ? { sourceLang: p.sourceLang } : {}),
          pending: false,
        }))
        const pendingOnly = this.transcripts.filter(
          (seg) => seg.pending === true && !host.some((h) => h.seq === seg.seq),
        )
        this.transcripts = [...host, ...pendingOnly]
      }
    },

    /** 会议历史列表（进入模式/返回首页时刷新） */
    handleListResult(msg: MeetingListResultMessage): void {
      this.history = msg.sessions.map((c) => ({ ...c }))
      if (!this.dir || !this.meetingId) return
      // 迁移回包触发的列表刷新只对账界面路径；失败源或重名的其它项目不能接管。
      const key = (p: string) => p.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase()
      const old = key(this.dir)
      const moved = this.storageMigrationSources.find((s) =>
        s.error === null && s.copied && s.verified && s.deleted && old.startsWith(`${key(s.source)}/`))
      if (!moved) return
      const suffix = old.slice(key(moved.source).length)
      const matches = msg.sessions.filter((row) => row.id === this.meetingId && key(row.dir).endsWith(suffix))
      if (matches.length === 1) this.dir = matches[0]!.dir
    },

    /** 会议模式打开（App.vue 进模式即调）：本地 ASR 子进程自动拉起 + 列表刷新
     * + 立即对账一次状态（设置面板「引擎状态」即时点亮，不等 5s 轮询） */
    openMode(): void {
      sendMeetingModeOn()
      sendMeetingStatus()
      this.refreshHistory()
      useMeetingConfig().load() // 会议设置 + 参会人档案（SQLite 权威）对账
    },

    /** 会议模式关闭：本地 ASR 子进程自动结束。
     * 活跃会话最小化例外（P0 修复）：录音/计时宿主自治继续，此时杀 whisper
     * 子进程/清 sherpa 激活位会让后续切片全部转写失败——引擎保留到真正退出 */
    closeMode(): void {
      this.closeAudio()
      if (!this.isActive) sendMeetingModeOff()
    },

    refreshHistory(): void {
      sendMeetingList()
    },

    migrateStorage(): void {
      if (this.storageMigrationBusy) return
      this.storageMigrationBusy = true
      sendMeetingStorageMigrate()
    },

    handleStorageMigrateResult(msg: MeetingStorageMigrateResultMessage): void {
      this.storageMigrationBusy = false
      this.storageMigrationRetryable = msg.retryable
      this.storageMigrationSources = msg.sources.map((source) => ({ ...source }))
      if (!msg.ok) this.lastError = msg.sources.find((source) => source.error !== null)?.error ?? '会议存储迁移失败'
      this.refreshHistory()
    },

    /* ---------- 会议检索（Task 6） ---------- */

    /**
     * 会议检索入口：lexical 发宿主 meetingSearch 并挂回退定时器（超时未见回包 =
     * 宿主检索不可用，降级本地历史扫描）；semantic/hybrid 能力未启用，不发送、
     * 不伪造向量结果——明确报错并按 lexical 本地扫描执行。空查询返回 false。
     */
    searchMeetings(query: string, mode: MeetingSearchMode = 'lexical', project?: string, limit?: number): boolean {
      const q = query.trim()
      if (q === '') return false
      clearSearchFallback()
      this.searchQuery = q
      this.searchBusy = true
      this.searchDegraded = false
      this.searchError = null
      if (mode !== 'lexical') {
        this.applySearchResult(q, searchMeetingHistory(this.history, q, project, limit), true, t('meeting.searchSemanticDisabled'))
        return true
      }
      this.searchMode = 'lexical'
      sendMeetingSearch(q, 'lexical', project, limit)
      searchFallbackTimer = window.setTimeout(() => {
        searchFallbackTimer = undefined
        if (this.searchBusy && this.searchQuery === q) {
          this.applySearchResult(q, searchMeetingHistory(this.history, q, project, limit), true, t('meeting.searchFallback'))
        }
      }, SEARCH_FALLBACK_MS)
      return true
    },

    /** meetingSearchResult 回包（query 对账防旧包串扰）：先到即取消回退定时器 */
    handleSearchResult(msg: MeetingSearchResultMessage): void {
      if (msg.query !== this.searchQuery) return
      clearSearchFallback()
      this.applySearchResult(msg.query, msg.items.map((item) => ({ ...item })), msg.degraded, msg.error)
    },

    clearSearch(): void {
      clearSearchFallback()
      this.searchQuery = ''
      this.searchBusy = false
      this.searchItems = []
      this.searchDegraded = false
      this.searchError = null
    },

    applySearchResult(query: string, items: MeetingSearchItem[], degraded: boolean, error?: string): void {
      this.searchBusy = false
      this.searchMode = 'lexical'
      this.searchItems = items
      this.searchDegraded = degraded
      this.searchError = error ?? null
      if (this.searchQuery !== query) this.searchQuery = query
    },

    /** 打开历史会话（查看纪要/回放/继续未完结）；标题/项目/参会人以列表条目预填 */
    openMeeting(id: string): void {
      if (this.isActive || this.openingId !== null) return
      const item = this.history.find((h) => h.id === id)
      if (item !== undefined) {
        this.title = item.title
        this.project = item.project === DEFAULT_PROJECT ? '' : item.project
      }
      this.openingId = id
      clearOpenTimer()
      openTimer = window.setTimeout(() => {
        openTimer = undefined
        if (this.openingId === id) {
          this.openingId = null
          this.lastError = t('meeting.openTimeout')
        }
      }, OPEN_TIMEOUT_MS)
      ;(openTimer as unknown as { unref?: () => void })?.unref?.()
      sendMeetingOpen(id)
    },

    /** meetingOpen 回包：全量快照入 store（含纪要/笔记/转写/计时） */
    handleOpenResult(msg: MeetingOpenResultMessage): void {
      if (this.openingId === null) return
      this.openingId = null
      clearOpenTimer()
      // 事件水位归零：与建会路径同防（上一会话残留水位丢弃新会话早期事件）
      this.seqLast = 0
      if (!msg.ok) {
        this.lastError = msg.error ?? '打开会话失败'
        return
      }
      this.view = 'workbench'
      this.meetingId = msg.meetingId ?? null
      this.dir = msg.dir ?? null
      this.phase = msg.phase ?? 'idle'
      this.seconds = msg.seconds ?? 0
      this.localTick = 0
      this.notes = msg.notes ?? ''
      this.minutes = msg.minutes ?? null
      this.transcripts = (msg.transcripts ?? []).map((p) => ({
        seq: p.seq, speaker: p.speaker, text: p.text, t0: p.t0, ok: p.ok,
        ...(p.t1 !== undefined ? { t1: p.t1 } : {}),
        ...(p.startSample !== undefined ? { startSample: p.startSample } : {}),
        ...(p.endSample !== undefined ? { endSample: p.endSample } : {}),
        ...(p.translation !== undefined ? { translation: p.translation } : {}),
      }))
      this.summaryResult =
        this.minutes !== null ? { markdown: this.minutes, path: null } : null
      this.summaryView = this.minutes !== null ? 'result' : 'notes'
      this.participants = msg.participants.map((p) => ({ ...p }))
      this.recordings = [...msg.recordings]
      this.createdAt = msg.createdAt
      // 切片数按 recordings（真实 chunk 文件）口径，段数做下界——转写段数顶替
      // 会把失败段当切片、多段/片时虚高（此前还漏设 chunksDone）
      this.chunksTotal = Math.max(this.recordings.length, this.transcripts.length)
      this.chunksDone = this.transcripts.length
      this.invalidateFullAudio()
      this.history = []
      sendMeetingList() // 打开后回列表页仍需数据（懒刷新）
    },

    /** 归档未完结会话（列表页/工作台横幅均可；回包 ok 后刷新列表） */
    archive(id: string): void {
      sendMeetingArchive(id)
    },

    /** 导入录音（首页入口）：宿主开 WAV 选择器 → 建草稿 → 内嵌引擎转写。
     * 受理回包经 actionResult(importAudio) 收口；进度经 transcriptionState 事件。 */
    importAudio(): boolean {
      if (this.importBusy || this.isActive) return false
      this.importBusy = true
      sendMeetingImportAudio(false)
      return true
    },

    /** 续跑当前会话的未完成转写作业（Interrupted 恢复路径；不选文件） */
    resumeTranscription(): void {
      if (this.importBusy || this.meetingId === null) return
      this.importBusy = true
      sendMeetingImportAudio(true)
    },

    /** 取消转写作业（jobId 空 = 当前作业；宿主不改会议阶段、不删录音） */
    cancelTranscription(): void {
      if (this.transcribeJob === null) return
      sendMeetingTranscriptionCancel(this.transcribeJob.jobId)
    },

    /** 原生回放（宿主 WASAPI；一次一个，新播先停旧）。name = chunk-NNN.wav
     * 或 recording-full.wav；seekSample 在播时跳转不重播（转写卡片点击跳转）。
     * 播完/失败由 playbackFinished 事件收口（自然播完停在 00:00 可重播） */
    playAudio(name: string, seekSample?: number): boolean {
      if (name === '') return false
      this.pausedFile = null
      this.pausedAtSample = 0
      this.pausedMeetingStart = 0
      sendMeetingPlayAudio(name, seekSample)
      return true
    },

    /** 暂停 = 记住片内样本后停播（宿主无 pause 命令；继续从该样本重播） */
    pauseAudio(): void {
      if (this.playingFile === null) return
      const name = this.playingFile
      const start = this.playingMeetingStart
      const at = Math.max(0, this.playbackPos?.positionSample ?? 0)
      this.stopAudio()
      this.pausedFile = name
      this.pausedAtSample = at
      this.pausedMeetingStart = start
    },

    /** 继续暂停位（无暂停态 = no-op） */
    resumeAudio(): void {
      const name = this.pausedFile
      if (name === null) return
      const at = this.pausedAtSample
      this.playAudio(name, at)
    },

    /** 点文跳转与播放条共用同一坐标换算，避免组件各自推算片内偏移。
     * 完整录音在播/暂停时一律留在同一音源内（其片内样本 = 会议绝对样本）。 */
    jumpToTranscript(seq: number): boolean {
      const seg = this.transcripts.find((item) => item.seq === seq)
      if (seg === undefined || seg.pending) return false
      const seek = Math.max(0, Math.floor(seg.startSample ?? seg.t0 * 16000))
      if (this.playingFile === FULL_RECORDING_FILE || this.pausedFile === FULL_RECORDING_FILE) {
        this.seekAudio(seek)
        return true
      }
      const name = recordingForTranscript(seg, this.recordings, this.chunksTotal)
      if (name === null) return false
      if (this.playingFile === name || this.pausedFile === name) {
        this.seekAudio(seek)
        return true
      }
      return this.playAudio(name, seek)
    },

    /** 跳转（会议绝对样本）：在播 = 宿主 Seek；暂停在位 = 只移动暂停点，继续时生效 */
    seekAudio(sample: number): void {
      if (!Number.isFinite(sample)) return
      const target = Math.max(0, Math.floor(sample))
      if (this.playingFile === null) {
        if (this.pausedFile === null) return
        this.pausedAtSample = Math.max(0, target - this.pausedMeetingStart)
        return
      }
      sendMeetingSeekAudio(target)
    },

    /** 停止回放并清暂停位（幂等） */
    stopAudio(): void {
      if (this.playingFile === null) {
        this.pausedFile = null
        this.pausedAtSample = 0
        this.pausedMeetingStart = 0
        this.lastTotalSamples = 0
        return
      }
      this.finishSuppressed = true
      sendMeetingStopAudio()
      this.playingFile = null
      this.playbackId = null
      this.playbackPos = null
      this.pausedFile = null
      this.pausedAtSample = 0
      this.pausedMeetingStart = 0
    },

    /** 关闭回放甲板：停播 + 清暂停位 + 清总长（✕ / 离开会议模式） */
    closeAudio(): void {
      this.stopAudio()
      this.lastTotalSamples = 0
    },

    /** 主题改会话目录名（打开会话即可用；宿主消毒+去重） */
    renameByTitle(): void {
      if (this.meetingId === null || this.title.trim() === '') return
      sendMeetingRename(this.title.trim())
    },

    /** 返回会议列表：活跃会话先最小化，已结束落盘复位 */
    backToList(): void {
      if (this.isActive) {
        this.minimized = true
        return
      }
      this.flushNotes()
      this.reset()
      this.view = 'list'
      this.refreshHistory()
    },

    /* ---------- 参会人档案 ---------- */

    addParticipantProfile(profile: Participant): boolean {
      const normalized = {
        name: profile.name.trim(),
        organization: profile.organization.trim(),
        title: profile.title.trim(),
        contact: profile.contact.trim(),
      }
      if (normalized.name === '' || this.participants.some((p) => p.name === normalized.name)) return false
      this.participants.push(normalized)
      this.participantSearch = ''
      return true
    },

    /** 添加纯姓名参会人（批量输入兼容入口）。 */
    addParticipant(name: string): boolean {
      const n = name.trim()
      const exact = useMeetingConfig().profileByName(n)
      return this.addParticipantProfile(exact ?? { name: n, organization: '', title: '', contact: '' })
    },

    updateParticipant(index: number, profile: Participant): boolean {
      if (index < 0 || index >= this.participants.length || profile.name.trim() === '') return false
      const duplicate = this.participants.some((item, i) => i !== index && item.name === profile.name.trim())
      if (duplicate) return false
      this.participants.splice(index, 1, {
        name: profile.name.trim(), organization: profile.organization.trim(),
        title: profile.title.trim(), contact: profile.contact.trim(),
      })
      return true
    },

    /** 参会人写入档案库（宿主 SQLite upsert，按名唯一；广播对账刷新列表） */
    persistParticipantHistory(): void {
      const config = useMeetingConfig()
      for (const profile of this.participants) {
        if (profile.name.trim() === '') continue
        config.saveProfile(profile)
      }
    },

    saveParticipants(): boolean {
      this.persistParticipantHistory()
      if (this.meetingId === null) return false
      sendMeetingUpdateParticipants(this.meetingId, this.participants.map((p) => ({ ...p })))
      return true
    },

    /** 输入框提交（添加按钮/Enter/失焦共用）：清空输入 */
    commitParticipantInput(): void {
      // 顿号/逗号分隔批量：整段粘贴也按多行处理
      const names = this.participantInput
        .split(/[,，、;；\n]/)
        .map((x) => x.trim())
        .filter((x) => x !== '')
      for (const n of names) this.addParticipant(n)
      this.participantInput = ''
    },

    removeParticipant(name: string): void {
      this.participants = this.participants.filter((p) => p.name !== name)
    },

    /** 资源管理器定位会话产物（纯文件名；目录逃逸由宿主二次校验，前端先挡） */
    requestReveal(name: string): boolean {
      if (name === '' || name.includes('/') || name.includes('\\\\') || name.includes('..')) return false
      sendMeetingReveal(name)
      return true
    },

    /** 宿主事件（seq 单调去重；stateChanged 驱动相位，transcript M2 接入） */
    handleEvent(msg: MeetingEventMessage): void {
      if (msg.seq <= this.seqLast) return
      this.seqLast = msg.seq
      if (msg.kind === 'elapsed') {
        // 宿主权威秒针（1Hz elapsed 事件；原生 setInterval 是计数桩不可用）
        const p = msg.payload as { seconds?: unknown }
        if (typeof p?.seconds === 'number') {
          this.seconds = p.seconds
          this.localTick = 0
        }
      } else if (msg.kind === 'transcriptionState') {
        // 转写作业进度（内嵌 ASR）：payload 含 meetingId/jobId 围栏
        const p = msg.payload as { meetingId?: unknown; jobId?: unknown; stage?: unknown; processed?: unknown; total?: unknown; succeeded?: unknown; failed?: unknown; noSpeech?: unknown; error?: unknown }
        if (typeof p?.meetingId === 'string' && this.meetingId !== p.meetingId) {
          // 导入流程：首个状态事件即确立当前会话（宿主已建草稿并开始导入）
          this.meetingId = p.meetingId
          this.view = 'workbench'
          this.transcripts = []
          this.lastTranscript = null
          this.refreshHistory()
        }
        this.transcribeJob = {
          jobId: typeof p?.jobId === 'string' ? p.jobId : '',
          stage: typeof p?.stage === 'string' ? p.stage : 'unknown',
          processed: typeof p?.processed === 'number' ? p.processed : 0,
          total: typeof p?.total === 'number' ? p.total : 0,
          succeeded: typeof p?.succeeded === 'number' ? p.succeeded : 0,
          failed: typeof p?.failed === 'number' ? p.failed : 0,
          noSpeech: typeof p?.noSpeech === 'number' ? p.noSpeech : 0,
          error: typeof p?.error === 'string' ? p.error : null,
        }
        if (this.transcribeJob.stage === 'transcribing') {
          this.chunksDone = this.transcribeJob.processed
          this.chunksTotal = Math.max(this.transcribeJob.total, this.transcribeJob.processed)
        }
        return
      }
      if (msg.kind === 'captureStarted') {
        this.recordOn = true
      } else if (msg.kind === 'captureEnded') {
        this.recordOn = false
        this.level = 0
      } else if (msg.kind === 'stateChanged') {
        const payload = msg.payload as { state?: unknown }
        if (typeof payload?.state === 'string') {
          this.phase = payload.state as MeetingPhase
          this.localTick = 0
        }
      } else if (msg.kind === 'transcript') {
        // M2/M3：payload = { seq, speaker, text, t0, ok }；按 seq upsert——
        // 新段追加，确认整理的宿主确认事件覆盖本地草稿段（迟到包由上方 seq 去重拦截）
        const p = msg.payload as Partial<TranscriptSegment>
        if (typeof p?.text === 'string') {
          const seg: TranscriptSegment = {
            seq: p.seq ?? 0,
            speaker: p.speaker ?? '',
            text: p.text,
            t0: p.t0 ?? 0,
            ok: p.ok ?? true,
            ...(p.t1 !== undefined ? { t1: p.t1 } : {}),
            ...(p.startSample !== undefined ? { startSample: p.startSample } : {}),
            ...(p.endSample !== undefined ? { endSample: p.endSample } : {}),
            ...(p.translation !== undefined ? { translation: p.translation } : {}),
            ...(p.sourceLang !== undefined ? { sourceLang: p.sourceLang } : {}),
          }
          const idx = this.transcripts.findIndex((s) => s.seq === seg.seq)
          if (idx >= 0) this.transcripts.splice(idx, 1, seg)
          else this.transcripts.push(seg)
          // 单段重转收口：该段新段落已回（ok=true 或更新后的失败段）
          if (this.retryBusySeq === seg.seq) this.retryBusySeq = null
          // 确认事件到达：该段编辑收口（清草稿）。**不摘 editAckQueue**——
          // 队列与 actionResult 一一对应，摘除会让后续失败回包错配（P0 修复）
          if (this.transcriptEdits[seg.seq]?.pending) {
            // eslint-disable-next-line @typescript-eslint/no-dynamic-delete
            delete this.transcriptEdits[seg.seq]
          }
        }
      } else if (msg.kind === 'chunkDone') {
        // 准流式占位段（P7-M6）：切片落盘即出占位卡，transcript 事件按 seq upsert 替换
        const p = msg.payload as { seq?: unknown; t0?: unknown }
        this.invalidateFullAudio() // 新切片落盘：已合并完整录音过期
        if (typeof p?.seq === 'number' && !this.transcripts.some((s) => s.seq === p.seq)) {
          this.transcripts.push({
            seq: p.seq,
            speaker: '',
            text: '',
            t0: typeof p.t0 === 'number' ? p.t0 : 0,
            ok: true,
            pending: true,
          })
        }
      } else if (msg.kind === 'audioLevel') {
        const p = msg.payload as { level?: unknown }
        if (typeof p?.level === 'number') this.level = Math.min(1, Math.max(0, p.level))
      } else if (msg.kind === 'playbackPosition') {
        const p = msg.payload as { playbackId?: unknown; positionSample?: unknown; totalSamples?: unknown }
        if (this.playbackId !== null && typeof p?.playbackId === 'number' && p.playbackId !== this.playbackId) return
        if (typeof p?.positionSample === 'number' && typeof p?.totalSamples === 'number') {
          this.playbackPos = { positionSample: p.positionSample, totalSamples: p.totalSamples }
          if (p.totalSamples > 0) this.lastTotalSamples = p.totalSamples
        }
      } else if (msg.kind === 'playbackFinished') {
        const p = msg.payload as { playbackId?: unknown; name?: unknown; error?: unknown }
        // 迟到事件可能属于上一实例（暂停/换源的 Stop 同样收口为 finished）：
        // 只有当前实例或无在播实例能动状态，且迟到事件不得消费新实例的抑制位
        if (this.playbackId !== null && typeof p?.playbackId === 'number' && p.playbackId !== this.playbackId) return
        const suppressed = this.finishSuppressed
        this.finishSuppressed = false
        const errorText = typeof p?.error === 'string' ? p.error : ''
        // 播放失败必须可见：静默无声是用户报告的主要症状，不能只复位按钮
        if (errorText !== '') this.lastError = errorText
        const finishedName = typeof p?.name === 'string' ? p.name : (this.playingFile ?? '')
        const finishedStart = this.playingMeetingStart
        this.playingFile = null
        this.playbackId = null
        this.playbackPos = null
        // 自然播完：甲板停在 00:00 可重播；本端 Stop / 失败 / 换源不留在位
        if (!suppressed && errorText === '' && finishedName !== '') {
          this.pausedFile = finishedName
          this.pausedAtSample = 0
          this.pausedMeetingStart = finishedStart
        }
      } else if (msg.kind === 'error') {
        const payload = msg.payload as { error?: unknown }
        if (typeof payload?.error === 'string') this.lastError = payload.error
      } else if (msg.kind === 'asrFallback') {
        // 在线 ASR 失败已切本地引擎（宿主一次性事件）：状态栏提醒用户
        const payload = msg.payload as { message?: unknown }
        this.lastError = typeof payload?.message === 'string'
          ? payload.message
          : '在线语音转写失败，已切换到本地引擎'
      }
    },

    /* ---------- 手工记录节流落盘（2s） ---------- */

    /** NotesPane 内容变更入口：镜像文本 + 2s 节流发 meetingNotes */
    onNotesInput(text: string): void {
      this.notes = text
      if (notesTimer === undefined) {
        notesTimer = window.setTimeout(() => {
          notesTimer = undefined
          this.flushNotes()
        }, NOTES_THROTTLE_MS)
      }
    },

    /** 立即冲刷挂起的 notes 落盘（退出模式/结束会议前调用，防尾差丢失） */
    flushNotes(): void {
      if (notesTimer !== undefined) {
        window.clearTimeout(notesTimer)
        notesTimer = undefined
      }
      if (this.dir === null) return
      sendMeetingNotes(this.notes)
    },

    /** 「标记要点」：NotesPane 在光标处插入 [MM:SS] ● （Otter 高亮语义） */
    markHighlight(): void {
      this.requestInsert(`[${formatMMSS(this.displaySeconds)}] ● `)
    },

    /** 「引用到笔记」：转写段以 > [MM:SS] 说话人: 内容 追加（双栏桥接）。
     * 纪要视图下插入目标编辑器被 v-show 隐藏——先切回笔记页签保插入可见 */
    quoteSegment(seg: TranscriptSegment): void {
      const speaker = seg.speaker === '' ? '?' : seg.speaker
      if (this.summaryView === 'result') this.summaryView = 'notes'
      this.requestInsert(`\n> [${formatMMSS(seg.t0)}] ${speaker}: ${seg.text}\n`)
    },

    requestInsert(text: string): void {
      const tick = (this.insertRequest?.tick ?? 0) + 1
      this.insertRequest = { tick, text }
    },

    /* ---------- 转写段确认整理（M3，设计 §1 Otter 对标） ---------- */

    /**
     * 开始编辑某段（以已确认文本为初值）。生成中/在途 pending 段不可再开草稿。
     * 草稿仅本地，保存成功且宿主确认事件到达才落 transcripts。
     */
    beginTranscriptEdit(seq: number): void {
      if (this.summaryBusy || this.transcriptEdits[seq]?.pending) return
      const seg = this.transcripts.find((s) => s.seq === seq)
      if (seg === undefined) return
      this.transcriptEdits[seq] = {
        speaker: seg.speaker,
        text: seg.text,
        pending: false,
        error: null,
      }
    },

    /** 放弃草稿还原显示（在途 pending 不可取消——已提交宿主，须等回包） */
    cancelTranscriptEdit(seq: number): void {
      if (this.transcriptEdits[seq]?.pending) return
      // eslint-disable-next-line @typescript-eslint/no-dynamic-delete
      delete this.transcriptEdits[seq]
    },

    /** 提交草稿（成功 true；无草稿/已在途返回 false 防重复提交）。乐观不改 transcripts */
    saveTranscriptEdit(seq: number): boolean {
      const draft = this.transcriptEdits[seq]
      if (draft === undefined || draft.pending) return false
      draft.pending = true
      draft.error = null
      editAckQueue.push(seq)
      sendMeetingUpdateTranscript(seq, draft.speaker, draft.text)
      return true
    },

    /** 受理回包 FIFO 对账（宿主按提交序回包）：ok 保持 pending（等确认事件收口）；
     * 失败解锁对应草稿并落错误（transcripts 未动，可直接改后重试）。
     * 草稿已不存在 = 确认事件先到已收口，静默消化本条回包 */
    ackTranscriptEdit(ok: boolean, error: string): void {
      const seq = editAckQueue.shift()
      const draft = seq !== undefined ? this.transcriptEdits[seq] : undefined
      if (draft === undefined) return
      if (!ok) {
        draft.pending = false
        draft.error = error
      }
    },

    /** 陈旧错误手动清除（首页/状态栏错误行的关闭钮） */
    clearLastError(): void {
      this.lastError = null
    },

    /* ---------- 段级翻译 / 单段重转（会议详情操作区） ---------- */

    /** 段级翻译（LLM 未配置/在途/无会话不发；回包 translateSeg 收口 busy） */
    translateSeq(seq: number): boolean {
      if (this.meetingId === null || this.translateBusySeq !== null) return false
      if (!this.llmConfigured) {
        this.lastError = t(this.llmSupported ? 'meeting.llmNotConfigured' : 'meeting.llmUnsupported')
        return false
      }
      this.translateBusySeq = seq
      sendMeetingTranslateSeg(this.meetingId, seq)
      return true
    },

    /** 单段重转（失败段专用；transcript 事件收口 busy） */
    retrySeq(seq: number): boolean {
      if (this.meetingId === null || this.retryBusySeq !== null) return false
      this.retryBusySeq = seq
      sendMeetingRetrySeg(this.meetingId, seq)
      return true
    },

    /** 退出模式复位（会议数据已落盘于会话目录，与前端状态解耦）。
     * 纪要生成中不可复位（异步任务仍会回包）——降级最小化到状态栏，状态保留 */
    reset(): void {
      if (this.summaryBusy) {
        this.minimized = true
        return
      }
      if (notesTimer !== undefined) {
        window.clearTimeout(notesTimer)
        notesTimer = undefined
      }
      clearSummaryTimer()
      clearOpenTimer()
      clearSearchFallback()
      editAckQueue.length = 0
      this.$reset()
    },
  },
})

/** 秒 → 计时文本：MM:SS（≥1h 为 H:MM:SS） */
export function formatMMSS(total: number): string {
  const secs = Math.max(0, Math.floor(total))
  const h = Math.floor(secs / 3600)
  const m = Math.floor((secs % 3600) / 60)
  const s = secs % 60
  const mm = String(m).padStart(2, '0')
  const ss = String(s).padStart(2, '0')
  return h > 0 ? `${h}:${mm}:${ss}` : `${mm}:${ss}`
}
