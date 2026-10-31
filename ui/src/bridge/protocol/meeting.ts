/* 会议纪要域（P7；与 src/bridge.rs 会议消息段严格镜像） */

import { isObject, isNonnegativeNumber } from './shared'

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

/* ---------- Client → Host ---------- */


/** 参会人档案（旧协议字符串可由宿主兼容转换） */
export interface Participant { name: string; organization: string; title: string; contact: string }

/** 会话阶段（与宿主 meeting.rs Phase 字符串镜像） */
export type MeetingPhase = 'idle' | 'draft' | 'recording' | 'paused' | 'stopping' | 'done' | 'cancelled'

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
/** 段级翻译（LLM 短超时；译文落 transcripts[].translation，经 transcript 事件对账） */
export interface MeetingTranslateSegMessage { t: 'meetingTranslateSeg'; meetingId: string; seq: number }
/** 单段重转（失败占位段重入 ASR 队列，宿主按 seq upsert 替换） */
export interface MeetingRetrySegMessage { t: 'meetingRetrySeg'; meetingId: string; seq: number }
/** 导入录音 → 建草稿会 → 内嵌引擎转写（resume=true 只续跑既有未完成作业，不选文件） */
export interface MeetingImportAudioMessage { t: 'meetingImportAudio'; resume?: boolean }
/** 取消转写作业（不改会议 phase/endedUnix、不删录音与已保存文字；jobId 空 = 当前作业） */
export interface MeetingTranscriptionCancelMessage { t: 'meetingTranscriptionCancel'; jobId?: string }
/** 原生回放会话目录内音频（chunk-NNN.wav / recording-full.wav；一次一个，新播先停旧）。
 * seekSample 在场 = 同文件跳转（在播时不重播）；未在播则从该位置起播 */
export interface MeetingPlayAudioMessage { t: 'meetingPlayAudio'; name: string; seekSample?: number }
/** 停止回放（幂等） */
export interface MeetingStopAudioMessage { t: 'meetingStopAudio' }
/** 在播文件内跳转（进度条拖动；幂等，未在播忽略） */
export interface MeetingSeekAudioMessage { t: 'meetingSeekAudio'; sample: number }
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
  /** 识别语言（auto = 逐片自动检测；zh/en 钉死——短切片 auto 误检防护，
   * 贯通云端请求 language 与本地 whisper spawn -l；sherpa 引擎恒自动） */
  asrLang: 'auto' | 'zh' | 'en'
  /** 段级翻译目标语言（off = 关闭；zh/en）——LLM 未配置时按钮置灰 */
  translateLang: 'off' | 'zh' | 'en'
  /** 纪要生成语言归一化（方言/外语 → 规范普通话书面语；缺省开） */
  minutesNormalize: boolean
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
    /** 方言/模型包 id（本地引擎实际装载目录 = models/<id>；缺省 sensevoice-small） */
    modelPackageId: string
    /** qwen3-asr 热词（逗号分隔，空 = 不启用） */
    hotwords: string
    /** SenseVoice 数字规范 ITN（缺省开） */
    itn: boolean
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
  /** 段终点秒（内嵌 ASR 段携带；旧宿主/人工段缺省缺位） */
  t1?: number
  /** 精确音频定位（样本索引；内嵌 ASR 段携带） */
  startSample?: number
  endSample?: number
  /** LLM 译文（旧宿主/未翻译缺省缺位） */
  translation?: string
  /** ASR 识别出的源语言（zh/en/…；独立于译文，供界面标注「原文语言」） */
  sourceLang?: string
}

export type MeetingClientMessage =
  | MeetingCreateDraftMessage | MeetingStartDraftMessage | MeetingUpdateParticipantsMessage
  | MeetingPauseMessage | MeetingResumeMessage | MeetingStopMessage
  | MeetingCancelMessage | MeetingStatusMessage | MeetingNotesMessage
  | MeetingRecordOnMessage | MeetingRecordOffMessage
  | MeetingSummarizeMessage | MeetingUpdateTranscriptMessage
  | MeetingTranslateSegMessage | MeetingRetrySegMessage
  | MeetingImportAudioMessage | MeetingTranscriptionCancelMessage
  | MeetingPlayAudioMessage | MeetingStopAudioMessage | MeetingSeekAudioMessage
  | MeetingListMessage | MeetingOpenMessage | MeetingRenameMessage
  | MeetingModeOnMessage | MeetingModeOffMessage
  | MeetingArchiveMessage | MeetingStorageMigrateMessage | MeetingRevealMessage
  | MeetingAudioMergeMessage
  | MeetingSettingsGetMessage | MeetingSettingsSetMessage
  | MeetingProfilesGetMessage | MeetingProfileSaveMessage | MeetingProfileDeleteMessage
  | MeetingSearchMessage

/* ---------- Host → Client ---------- */


export interface MeetingCreateResultMessage {
  t: 'meetingCreateResult'
  ok: boolean
  meetingId?: string | null
  dir?: string | null
  phase?: MeetingPhase | null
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
  /** 播放受理时返回的文件与代次；非播放命令缺省 */
  name?: string
  playbackId?: number
  /** 该文件在会议全局音频里的起始样本（切片偏移由宿主给出，前端不自行推算） */
  meetingStartSample?: number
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
  /** 引擎/作业阶段（loading/transcribing/idle…；内嵌引擎新增，旧宿主缺位） */
  stage?: string
  /** 当前模型包 id（内嵌引擎新增，旧宿主缺位） */
  packageId?: string
  /** bundled=false 时的人话缺件清单（内嵌引擎新增，旧宿主缺位） */
  missing?: string
  /** 实时录音进行中（内嵌引擎新增；前端据此同步录音按钮态） */
  recording?: boolean
  /** 本构建是否包含 ASR 运行时（V 线宿主新增；缺位 = 旧宿主，视为包含）。
   * false 时前端不得再承诺「云端识别 / 手填路径」——那是同一构建里同样没有的能力 */
  supported?: boolean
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
  /** LLM 已配置（段级翻译按钮可用性；旧宿主缺省缺位 = 视为未配置） */
  llmConfigured?: boolean
  /** 本构建是否包含 LLM 纪要生成（V 线宿主新增；缺位 = 旧宿主，视为包含） */
  llmSupported?: boolean
}
/** 宿主事件推送（单向）：seq 会话内单调递增防乱序；
 * kind ∈ stateChanged（M1）/ chunkDone·transcript·llmDone·error（M2+） */
export interface MeetingEventMessage {
  t: 'meetingEvent'
  seq: number
  kind: string
  payload: unknown
}

export type MeetingHostMessage =
  | MeetingCreateResultMessage | MeetingActionResultMessage
  | MeetingStatusResultMessage | MeetingEventMessage | MeetingSummaryResultMessage
  | MeetingAudioMergeResultMessage
  | MeetingListResultMessage | MeetingOpenResultMessage | MeetingStorageMigrateResultMessage
  | MeetingSettingsResultMessage
  | MeetingProfilesResultMessage
  | MeetingSearchResultMessage

/* ---------- 类型守卫 ---------- */

export function isMeetingPhase(v: unknown): v is MeetingPhase {
  return typeof v === 'string' && ['idle', 'draft', 'recording', 'paused', 'stopping', 'done', 'cancelled'].includes(v)
}
export function isMeetingSearchMode(v: unknown): v is MeetingSearchMode {
  return typeof v === 'string' && ['lexical', 'semantic', 'hybrid'].includes(v)
}

export function isMeetingTranscript(v: unknown): v is MeetingTranscriptPayload {
  return isObject(v) && isNonnegativeNumber(v.seq) && Number.isSafeInteger(v.seq)
    && typeof v.speaker === 'string' && typeof v.text === 'string'
    && isNonnegativeNumber(v.t0) && typeof v.ok === 'boolean'
    && (v.t1 === undefined || isNonnegativeNumber(v.t1))
    && (v.startSample === undefined || isNonnegativeNumber(v.startSample))
    && (v.endSample === undefined || isNonnegativeNumber(v.endSample))
    && (v.translation === undefined || typeof v.translation === 'string')
    && (v.sourceLang === undefined || typeof v.sourceLang === 'string')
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

export const MEETING_HOST_TYPES: readonly string[] = [
  'meetingCreateResult', 'meetingActionResult', 'meetingStatusResult', 'meetingEvent', 'meetingSummaryResult',
  'meetingAudioMergeResult',
  'meetingListResult', 'meetingOpenResult', 'meetingStorageMigrateResult', 'meetingSearchResult',
  'meetingSettingsResult', 'meetingProfilesResult',
]

/** 会议域宿主消息解析（字段校验失败返回 null） */
export function parseMeetingHostMessage(o: Record<string, unknown>): MeetingHostMessage | null {
  switch (o.t) {
    case 'meetingCreateResult':
      return typeof o.ok === 'boolean' && (o.error === undefined || typeof o.error === 'string')
        && (o.meetingId === undefined || o.meetingId === null || typeof o.meetingId === 'string')
        && (o.dir === undefined || o.dir === null || typeof o.dir === 'string')
        && (o.phase === undefined || o.phase === null || isMeetingPhase(o.phase))
        ? { t: 'meetingCreateResult', ok: o.ok, meetingId: o.meetingId ?? null,
          dir: o.dir ?? null, phase: (o.phase as MeetingPhase | null | undefined) ?? null,
          ...(o.error !== undefined ? { error: o.error } : {}) }
        : null
    case 'meetingActionResult':
      return typeof o.action === 'string' && typeof o.ok === 'boolean'
        && isMeetingPhase(o.state) && isNonnegativeNumber(o.seconds)
        && (o.error === undefined || typeof o.error === 'string')
        ? {
            t: 'meetingActionResult', action: o.action, ok: o.ok,
            state: o.state as MeetingPhase, seconds: o.seconds, error: o.error,
            ...(typeof o.name === 'string' ? { name: o.name } : {}),
            ...(typeof o.playbackId === 'number' && Number.isSafeInteger(o.playbackId) && o.playbackId >= 1 ? { playbackId: o.playbackId } : {}),
            ...(isNonnegativeNumber(o.meetingStartSample) ? { meetingStartSample: o.meetingStartSample } : {}),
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
        // 内嵌引擎新增字段（旧宿主缺位合法）
        if (typeof o.localEngine.stage === 'string') localEngine.stage = o.localEngine.stage
        if (typeof o.localEngine.packageId === 'string') localEngine.packageId = o.localEngine.packageId
        if (typeof o.localEngine.missing === 'string') localEngine.missing = o.localEngine.missing
        if (typeof o.localEngine.recording === 'boolean') localEngine.recording = o.localEngine.recording
        if (typeof o.localEngine.supported === 'boolean') localEngine.supported = o.localEngine.supported
      }
      return {
        t: 'meetingStatusResult', state: o.state as MeetingPhase, seconds: o.seconds,
        chunksDone: o.chunksDone, chunksTotal: o.chunksTotal, lastTranscript: o.lastTranscript,
        ...(transcripts !== undefined ? { transcripts } : {}), participants, createdAt, recordings,
        ...(localEngine !== undefined ? { localEngine } : {}),
        ...(typeof o.llmConfigured === 'boolean' ? { llmConfigured: o.llmConfigured } : {}),
        ...(typeof o.llmSupported === 'boolean' ? { llmSupported: o.llmSupported } : {}),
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
        asrLang: s.asrLang === 'zh' || s.asrLang === 'en' ? s.asrLang : 'zh',
        translateLang: s.translateLang === 'zh' || s.translateLang === 'en' ? s.translateLang : 'off',
        minutesNormalize: bool(s.minutesNormalize, true),
        storageDir: str(s.storageDir, ''),
        local: {
          enabled: bool(localRaw.enabled, true),
          engine: localRaw.engine === 'whisper' ? 'whisper' : 'sherpa',
          modelType: localRaw.modelType === 'fire-red-ctc' || localRaw.modelType === 'qwen3-asr'
            ? localRaw.modelType
            : 'sense-voice',
          modelPackageId: str(localRaw.modelPackageId, 'sensevoice-small'),
          hotwords: str(localRaw.hotwords, ''),
          itn: bool(localRaw.itn, true),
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
  return null
}
