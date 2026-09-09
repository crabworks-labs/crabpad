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
  sendMeetingCancel,
  sendMeetingNotes,
  sendMeetingPause,
  sendMeetingRecordOff,
  sendMeetingRecordOn,
  sendMeetingResume,
  sendMeetingStart,
  sendMeetingStatus,
  sendMeetingStop,
} from '../bridge/client'
import type {
  MeetingEventMessage,
  MeetingPhase,
  MeetingStartResultMessage,
  MeetingStatusResultMessage,
} from '../bridge/protocol'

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
  },

  actions: {
    /* ---------- 桥命令封装 ---------- */

    /** 进入工作台即建会（设计：meetingStart 不带录音开关，进入即建会话目录） */
    startMeeting(): void {
      const participants = this.participantsText
        .split(/[,，、;；]/)
        .map((s) => s.trim())
        .filter((s) => s !== '')
      sendMeetingStart(this.title.trim(), participants, this.project.trim())
    },

    pauseMeeting(): void {
      sendMeetingPause()
    },
    resumeMeeting(): void {
      sendMeetingResume()
    },
    stopMeeting(): void {
      sendMeetingStop()
    },
    cancelMeeting(): void {
      sendMeetingCancel()
    },
    pollStatus(): void {
      sendMeetingStatus()
    },
    toggleRecord(): void {
      if (!this.isActive) return
      if (this.recordOn) sendMeetingRecordOff()
      else sendMeetingRecordOn()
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

    handleStatusResult(msg: MeetingStatusResultMessage): void {
      this.applyState(null, msg.state, msg.seconds)
      this.chunksDone = msg.chunksDone
      this.chunksTotal = msg.chunksTotal
      this.lastTranscript = msg.lastTranscript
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
        // M2：payload = { seq, speaker, text, t0, ok }；M1 不产出
        const p = msg.payload as Partial<TranscriptSegment>
        if (typeof p?.text === 'string') {
          this.transcripts.push({
            seq: p.seq ?? 0,
            speaker: p.speaker ?? '',
            text: p.text,
            t0: p.t0 ?? 0,
            ok: p.ok ?? true,
          })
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

    /** 退出模式复位（会议数据已落盘于会话目录，与前端状态解耦） */
    reset(): void {
      if (notesTimer !== undefined) {
        window.clearTimeout(notesTimer)
        notesTimer = undefined
      }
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
