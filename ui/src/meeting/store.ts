/**
 * 会议纪要状态（M1，设计 v1.1 会议模式全屏工作台）：
 * phase/计时（宿主权威 + 本地秒针平滑）/手工记录文本与节流落盘/转写段数组（M1 占位）
 * /meetingEvent seq 去重/桥命令封装。
 * 计时对账：宿主回包（actionResult/statusResult）携带权威 seconds，本地每秒自增仅在
 * recording 相位生效（暂停冻结），回包到达即归零重锚——事件丢失经低频轮询兜底收敛。
 * 转写插入桥：TranscriptStream 的「引用到笔记」经 insertRequest 递交给 NotesPane
 * （Monaco 第二实例在其内部，跨组件不直接持有编辑器引用）。
 */

import { defineStore } from 'pinia'
import {
  sendMeetingArchive,
  sendMeetingCancel,
  sendMeetingNotes,
  sendMeetingPause,
  sendMeetingRecover,
  sendMeetingRecordOff,
  sendMeetingRecordOn,
  sendMeetingReveal,
  sendMeetingResume,
  sendMeetingStart,
  sendMeetingStatus,
  sendMeetingStop,
  sendMeetingSummarize,
  sendMeetingUpdateTranscript,
} from '../bridge/client'
import type {
  MeetingEventMessage,
  MeetingPhase,
  MeetingRecoveryResultMessage,
  MeetingStartResultMessage,
  MeetingStatusResultMessage,
  MeetingSummaryResultMessage,
} from '../bridge/protocol'

/** 未完结会话候选（M4 崩溃恢复横幅消费） */
export interface RecoveryCandidate {
  id: string
  phase: MeetingPhase
  title: string
  project: string
  startedUnix: number
  chunksDone: number
  chunksTotal: number
  dir: string
}

/** 转写段（M1 占位：M2 由 transcript 事件填充；形状与 meeting.json 段落数组镜像） */
export interface TranscriptSegment {
  seq: number
  speaker: string
  text: string
  /** 段起始秒（会议计时） */
  t0: number
  ok: boolean
}

/** meetingNotes 节流间隔（设计：2s） */
const NOTES_THROTTLE_MS = 2000
/** meetingStatus 兜底轮询间隔（设计：低频轮询对账） */
export const STATUS_POLL_MS = 5000

/** notes 节流定时器（store 单例，模块级持有即可；不进 $reset 快照） */
let notesTimer: number | undefined

/** updateTranscript 受理回包 FIFO 队列（保存顺序 = 回包对应顺序；模块级不进快照） */
const editAckQueue: number[] = []

/** 在途归档 id（archive 回包对账用；模块级不进快照） */
let pendingArchiveId: string | null = null

/** 在途恢复 id/dir（recover 回包回填 meetingId/dir 用；模块级不进快照） */
let pendingRecover: { id: string; dir: string } | null = null

export const useMeeting = defineStore('meeting', {
  state: () => ({
    phase: 'idle' as MeetingPhase,
    meetingId: null as string | null,
    /** 会话目录（宿主建会回包；状态栏 tooltip 展示落盘位置） */
    dir: null as string | null,
    /** 会议元信息（M1 前端侧持有；project 空 = 宿主落「默认会议」目录） */
    title: '',
    project: '',
    participantsText: '',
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
    /** 未完结会话候选（M4：进入工作台时 host 扫描产出，恢复/归档后移除） */
    recoveryCandidates: [] as RecoveryCandidate[],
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
  },

  actions: {
    /* ---------- 桥命令封装 ---------- */

    /** 进入工作台即建会（设计：meetingStart 不带录音开关，进入即建会话目录） */
    startMeeting(): void {
      if (this.summaryBusy) return // 纪要生成中：防建新会悬挂旧任务
      const participants = this.participantsText
        .split(/[,，、;；]/)
        .map((s) => s.trim())
        .filter((s) => s !== '')
      sendMeetingStart(this.title.trim(), participants, this.project.trim())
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
      const participants = this.participantsText
        .split(/[,，、;；]/)
        .map((s) => s.trim())
        .filter((s) => s !== '')
      sendMeetingSummarize(this.notes, this.title.trim(), participants)
      return true
    },

    /** 纪要生成回包（异步线程经 post_to_ui 推送；meetingId 防旧会话迟到包串扰） */
    handleSummaryResult(msg: MeetingSummaryResultMessage): void {
      if (msg.meetingId !== this.meetingId) return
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

    /* ---------- 回包/事件处理（App.vue onHostMessage 转发） ---------- */

    handleStartResult(msg: MeetingStartResultMessage): void {
      if (!msg.ok) {
        this.lastError = msg.error ?? '建会失败'
        return
      }
      this.phase = 'recording'
      this.meetingId = msg.meetingId ?? null
      this.dir = msg.dir ?? null
      this.seconds = 0
      this.localTick = 0
      this.seqLast = 0
      this.lastError = null
    },

    /** 会话动作回包：state/seconds 重锚本地计时；recordOn/Off 成功翻转开关 */
    applyState(action: string | null, state: MeetingPhase, seconds: number, error?: string): void {
      this.phase = state
      this.seconds = seconds
      this.localTick = 0
      if (error !== undefined) this.lastError = error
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
    }): void {
      this.applyState(msg.action, msg.state, msg.seconds, msg.ok ? undefined : msg.error)
      // summarize 受理：受理 ≠ 完成（summaryBusy 保持到 summaryResult）；
      // 仅受理失败（ok=false）即时解锁并落错误
      if (msg.action === 'summarize' && !msg.ok) {
        this.summaryBusy = false
        this.summaryError = msg.error ?? '纪要生成失败'
      }
      if (msg.action === 'updateTranscript') {
        this.ackTranscriptEdit(msg.ok, msg.ok ? '' : msg.error ?? '保存失败')
      }
      // M4 恢复/归档对账
      if (msg.action === 'recover') {
        if (msg.ok) {
          // 回填会话身份（actionResult 不带 id/dir；从在途恢复记录取），
          // 使生成纪要等依赖 meetingId 的入口立即可用
          this.meetingId = pendingRecover?.id ?? this.meetingId
          this.dir = pendingRecover?.dir ?? this.dir
          this.recoveryCandidates = []
        }
        pendingRecover = null
        // ok 的状态机转移经 stateChanged 事件 / applyState 到达
      }
      if (msg.action === 'archive' && msg.ok) {
        this.recoveryCandidates = this.recoveryCandidates.filter((c) => c.id !== pendingArchiveId)
      }
    },

    handleStatusResult(msg: MeetingStatusResultMessage): void {
      this.applyState(null, msg.state, msg.seconds)
      this.chunksDone = msg.chunksDone
      this.chunksTotal = msg.chunksTotal
      this.lastTranscript = msg.lastTranscript
      // M4：transcripts 全量对账（恢复/重连后以宿主为权威；在途编辑草稿保留）
      if (msg.transcripts !== undefined) {
        this.transcripts = msg.transcripts.map((p) => ({
          seq: p.seq, speaker: p.speaker, text: p.text, t0: p.t0, ok: p.ok,
        }))
      }
    },

    /** M4：未完结会话扫描结果（进入工作台时请求） */
    handleRecoveryResult(msg: MeetingRecoveryResultMessage): void {
      this.recoveryCandidates = msg.sessions.map((c) => ({ ...c }))
    },

    /** 恢复未完结会话（无活动会话才可发；回包 ok 后回填 meetingId/dir） */
    recover(id: string): boolean {
      if (this.isActive || this.meetingId !== null) return false
      const cand = this.recoveryCandidates.find((c) => c.id === id)
      pendingRecover = cand !== undefined ? { id, dir: cand.dir } : null
      sendMeetingRecover(id)
      return true
    },

    /** 归档未完结会话（回包 ok 后移除候选） */
    archive(id: string): void {
      pendingArchiveId = id
      sendMeetingArchive(id)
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
      if (msg.kind === 'stateChanged') {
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
          }
          const idx = this.transcripts.findIndex((s) => s.seq === seg.seq)
          if (idx >= 0) this.transcripts.splice(idx, 1, seg)
          else this.transcripts.push(seg)
          // 确认事件到达：该段编辑收口（清草稿）
          if (this.transcriptEdits[seg.seq]?.pending) {
            // eslint-disable-next-line @typescript-eslint/no-dynamic-delete
            delete this.transcriptEdits[seg.seq]
            const qi = editAckQueue.indexOf(seg.seq)
            if (qi >= 0) editAckQueue.splice(qi, 1)
          }
        }
      } else if (msg.kind === 'error') {
        const payload = msg.payload as { error?: unknown }
        if (typeof payload?.error === 'string') this.lastError = payload.error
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

    /** 「引用到笔记」：转写段以 > [MM:SS] 说话人: 内容 追加（双栏桥接） */
    quoteSegment(seg: TranscriptSegment): void {
      const speaker = seg.speaker === '' ? '?' : seg.speaker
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

    /** 受理回包 FIFO 对账：ok 保持 pending（等宿主确认 transcript 事件收口）；
     * 失败解锁队首草稿并落错误（transcripts 未动，可直接改后重试） */
    ackTranscriptEdit(ok: boolean, error: string): void {
      const seq = editAckQueue.shift()
      const draft = seq !== undefined ? this.transcriptEdits[seq] : undefined
      if (draft === undefined) return
      if (!ok) {
        draft.pending = false
        draft.error = error
      }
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
