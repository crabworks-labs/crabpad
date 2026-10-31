<script setup lang="ts">
/** 转写流（会议模式右栏）：只读段落流 + 跟随滚动开关 + 悬停暂停 + 悬停操作。
 * transcript 事件驱动 store.transcripts（按 seq upsert，确认整理的宿主确认事件
 * 覆盖本地段）。每段悬停出「引用到笔记」（以 > [MM:SS] 说话人: 内容 经
 * store.insertRequest 桥接进手工记录光标处）与「编辑」（M3 确认整理：纠错/改名，
 * 草稿在 store.transcriptEdits，宿主确认事件到达才落正式段）。
 * 组件形态（naive 批次二 + 回放甲板收口）：段操作行与编辑行的动作钮 `.ts-btn`（含
 * `.primary`）全量改 `AppButton size="tiny"`（原族 = 12px 字 + padding 1px 8px ≈ naive
 * tiny 22px 高），五条 scoped 规则随之删除。回放甲板三钮与段内播放钮同为 `AppButton`
 * （主色圆片 / tiny 描边 / quaternary 圆片 / tiny 圆片），字形路径仍走内联 SVG
 * （Unicode ▶/⏹ 在原生字体里缺字，出黑块）；进度轨是拖拽面而非控件，配色取 naive
 * 主色绿。仍留 chrome 的族：`ts-combo-btn`（说话人组合框 ▾）与候选列表项——它们是
 * 浮层列表，等浮层接线（follower 几何回灌）那批一起换。 */

import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { AppButton } from '../components/native'
import {
  buildSpeakerCandidates,
  filterSpeakerCandidates,
  formatMMSS,
  FULL_RECORDING_FILE,
  recordingForTranscript,
  useMeeting,
  type SpeakerCandidate,
} from './store'
import { useMeetingConfig } from '../stores/meetingConfig'
import { t } from '../i18n'

const meeting = useMeeting()
const listEl = ref<HTMLElement | null>(null)

/* ---- 录音回放（2026-10-27 重设计：统一回放甲板） ----
 * 宿主 WASAPI 渲染（meetingPlayAudio/Seek/Stop），前端只做呈现与交互。
 * 甲板承载任何来源的回放（分段 / 完整录音合并产物）：圆形播放暂停、±10s、
 * 可拖进度轨、时间与关闭。宿主无 pause 命令 ⇒ 暂停 = 记下片内样本后停播，
 * 继续 = playAudio(name, sample) 从该样本起播；自然播完甲板停在 00:00 可重播。
 * 进度轨是「拖拽面」（同时挂 mousedown/mousemove）：宿主按轨矩形算 ratio 随
 * 伪鼠标事件下发（假 DOM 的 getBoundingClientRect 恒 0，坐标只能由宿主给）。
 * 点击转写行 = 跳到该句起点；完整录音在播/暂停时留在同一音源内。 */
const playingSeq = ref<number | null>(null)
/** 瞬时提示（回放失败/无切片源；1.8s 自动消退，不打进持久 lastError） */
const notice = ref('')
let noticeTimer: number | undefined

function flashNotice(text: string): void {
  notice.value = text
  if (noticeTimer !== undefined) window.clearTimeout(noticeTimer)
  noticeTimer = window.setTimeout(() => {
    notice.value = ''
    noticeTimer = undefined
  }, 1800)
}

function chunkNameFor(seg: { seq: number; t0: number }): string | null {
  return recordingForTranscript(seg, meeting.recordings, meeting.chunksTotal)
}

const SAMPLE_RATE = 16000
const SKIP_SECS = 10

/** 「这一句正在播」——同一判据在段内钮的类/标题/变体/图标四处要用 */
function isPlayingSeq(seq: number): boolean {
  return playingSeq.value === seq && meeting.deckPlaying
}

/* ---- 完整录音（合并产物）：ready 回包一到即起播 ---- */
/** 用户点了「完整录音回放」但宿主还在合并：ready 回包一到即起播 */
const wantFull = ref(false)

/** 有切片且非进行中（进行中合并产物即时过期，禁用） */
const canFullPlay = computed(
  () =>
    !meeting.isActive &&
    meeting.phase !== 'draft' &&
    (meeting.chunksTotal > 0 || meeting.recordings.length > 0),
)

const fullPreparing = computed(() => meeting.fullAudioState === 'merging' && wantFull.value)

/* ---- 甲板状态 ---- */
/** 甲板打开（在播/暂停在位），或完整录音合并中（骨架态） */
const deckVisible = computed(() => meeting.deckOpen || fullPreparing.value)

/** 拖动预览与落点：宿主 Seek 的即时位置事件到达前先按住落点，防拇指回弹 */
const dragging = ref(false)
const dragSample = ref<number | null>(null)
const pendingSeek = ref<number | null>(null)
const displaySample = computed(() => dragSample.value ?? pendingSeek.value ?? meeting.deckSample)
const deckTotal = computed(() => Math.max(1, meeting.deckTotal))
const deckPct = computed(() =>
  Math.min(100, Math.max(0, (displaySample.value / deckTotal.value) * 100)),
)
const deckCurText = computed(() => formatMMSS(Math.floor(displaySample.value / SAMPLE_RATE)))
const deckTotalText = computed(() => formatMMSS(Math.floor(meeting.deckTotal / SAMPLE_RATE)))

/** 当前高亮段：甲板位置（会议绝对样本）落在段区间内 */
const activeSeq = computed(() => {
  if (!meeting.deckOpen) return playingSeq.value
  const pos = meeting.deckMeetingStart + displaySample.value
  const hit = meeting.transcripts.find(
    (seg) =>
      seg.startSample !== undefined &&
      seg.endSample !== undefined &&
      pos >= seg.startSample &&
      pos < seg.endSample,
  )
  return hit !== undefined ? hit.seq : null
})

watch(
  () => [meeting.deckSample, meeting.deckFile] as const,
  () => {
    pendingSeek.value = null
  },
)

/* ---- 甲板交互 ---- */
function resetDrag(): void {
  dragging.value = false
  dragSample.value = null
  pendingSeek.value = null
}

/** 伪鼠标事件携带宿主算好的轨道比例；真浏览器兜底按元素矩形换算 */
function ratioOf(e: MouseEvent): number | null {
  const r = (e as unknown as { ratio?: unknown }).ratio
  if (typeof r === 'number' && Number.isFinite(r)) return Math.min(1, Math.max(0, r))
  const el = e.currentTarget as HTMLElement | null
  if (el !== null && typeof el.getBoundingClientRect === 'function') {
    const rect = el.getBoundingClientRect()
    if (rect.width > 0) return Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width))
  }
  return null
}

function onTrackDown(e: MouseEvent): void {
  if (fullPreparing.value || meeting.deckTotal <= 0) return
  const r = ratioOf(e)
  if (r === null) return
  dragging.value = true
  dragSample.value = Math.round(r * meeting.deckTotal)
}

function onTrackMove(e: MouseEvent): void {
  if (!dragging.value) return
  const r = ratioOf(e)
  if (r === null) return
  dragSample.value = Math.round(r * meeting.deckTotal)
}

function onTrackUp(): void {
  if (!dragging.value) return
  const sample = dragSample.value
  dragging.value = false
  dragSample.value = null
  if (sample === null) return
  pendingSeek.value = sample
  meeting.seekAudio(meeting.deckMeetingStart + sample)
}

function toggleDeck(): void {
  if (fullPreparing.value) return
  if (meeting.deckPlaying) meeting.pauseAudio()
  else meeting.resumeAudio()
}

function skipBy(seconds: number): void {
  if (fullPreparing.value || meeting.deckTotal <= 0) return
  const target = Math.min(
    meeting.deckTotal,
    Math.max(0, meeting.deckSample + seconds * SAMPLE_RATE),
  )
  pendingSeek.value = target
  meeting.seekAudio(meeting.deckMeetingStart + target)
}

function closeDeck(): void {
  wantFull.value = false
  playingSeq.value = null
  resetDrag()
  meeting.closeAudio()
}

function startFull(): void {
  wantFull.value = true
  playingSeq.value = null
  resetDrag()
  if (meeting.fullAudioState === 'ready') playFull()
  else if (!meeting.mergeFullAudio()) wantFull.value = false
}

function playFull(): void {
  playingSeq.value = null
  meeting.playAudio(FULL_RECORDING_FILE)
}

/** 点击转写卡片（文字/时间）：跳到该句起点；暂停在位时从该句继续播 */
function jumpToSeg(seg: { seq: number; t0: number; startSample?: number }): void {
  wantFull.value = false
  if (!meeting.jumpToTranscript(seg.seq)) {
    flashNotice(chunkNameFor(seg) === null ? t('meeting.segmentMissing') : t('meeting.audioPlayError'))
    return
  }
  playingSeq.value = seg.seq
  if (meeting.pausedFile !== null) meeting.resumeAudio()
  // 完整录音纵览在播时宿主 Seek 不回地址，先按点击处落本地读数，位置事件到达即对账
  if (meeting.deckFile === FULL_RECORDING_FILE) {
    pendingSeek.value = Math.max(0, Math.floor(seg.startSample ?? seg.t0 * SAMPLE_RATE))
  }
}

function togglePlay(seg: { seq: number; t0: number; startSample?: number }): void {
  if (playingSeq.value === seg.seq && meeting.deckPlaying) {
    meeting.pauseAudio()
    return
  }
  jumpToSeg(seg)
}

// 宿主收口（播完/停止/失败）→ 复位分段播放按钮态
watch(
  () => meeting.playingFile,
  (f) => {
    if (f === null) playingSeq.value = null
  },
)

// 合并回包对账：ready 起播；失败（merging→none）撤销等待态（错误落状态栏 lastError）
watch(
  () => meeting.fullAudioState,
  (state) => {
    if (state === 'ready' && wantFull.value) playFull()
    else if (state === 'none') wantFull.value = false
  },
)

/** 悬停即暂停跟随（Otter 语义：人工回看时不被自动滚动拉走） */
const hovering = ref(false)

const followOn = computed(() => meeting.follow && !hovering.value)

/** 新段落/跟随开启时滚到底部（跟随关闭期间不扰动视口） */
watch(
  () => [meeting.transcripts.length, followOn.value] as const,
  ([len, follow]) => {
    if (!follow || len === 0) return
    requestAnimationFrame(() => {
      const el = listEl.value
      if (el !== null) el.scrollTop = el.scrollHeight
    })
  },
)

/** 说话人着色（标签底色按名字哈希取固定档位，同人说同色） */
function speakerClass(speaker: string): string {
  let hash = 0
  for (let i = 0; i < speaker.length; i++) hash = (hash * 31 + speaker.charCodeAt(i)) | 0
  return `spk-${Math.abs(hash) % 5}`
}

function quote(seg: (typeof meeting.transcripts)[number]): void {
  meeting.quoteSegment(seg)
}

/* ---- 确认整理（M3）：草稿在 store，宿主确认事件到达才落正式段 ---- */

function editing(seq: number): boolean {
  return meeting.transcriptEdits[seq] !== undefined
}

function beginEdit(seq: number): void {
  meeting.beginTranscriptEdit(seq)
}

function saveEdit(seq: number): void {
  meeting.saveTranscriptEdit(seq)
}

function cancelEdit(seq: number): void {
  meeting.cancelTranscriptEdit(seq)
}

/* ---- 段级翻译 / 单段重转：LLM 未配置时「译」置灰可见（title 引导设置）；
 * 失败段出「重转」按钮（宿主重入 ASR 队列按 seq upsert） ---- */

function translateLabel(seq: number): string {
  return meeting.translateBusySeq === seq ? t('meeting.translating') : t('meeting.translate')
}

function translateTitle(): string {
  if (meeting.llmConfigured) return t('meeting.translateHint')
  return t(meeting.llmSupported ? 'meeting.llmNotConfigured' : 'meeting.llmUnsupported')
}

function canTranslate(): boolean {
  return meeting.llmConfigured && meeting.translateBusySeq === null
}

function doTranslate(seq: number): void {
  meeting.translateSeq(seq)
}

function doRetry(seq: number): void {
  meeting.retrySeq(seq)
}

/* ---- 说话人选人（M3 后迭代）：候选 = 参会人优先 + 转写中已出现的说话人，
 * 输入即过滤、点选回填；仍可自由输入不在候选中的名字。候选构建/过滤是
 * store.ts 纯函数（buildSpeakerCandidates/filterSpeakerCandidates），此处只接线。 ---- */

const speakerCandidates = computed<SpeakerCandidate[]>(() =>
  buildSpeakerCandidates(
    meeting.participants,
    meeting.transcripts.map((s) => s.speaker),
    t('meeting.speakerFromTranscript'),
  ),
)

/** 按当前草稿输入过滤（空 = 全量候选） */
function filteredCandidates(seq: number): SpeakerCandidate[] {
  return filterSpeakerCandidates(speakerCandidates.value, meeting.transcriptEdits[seq]?.speaker ?? '')
}

/** 当前展开候选菜单的段 seq（同一时刻至多一个）+ 键盘高亮位 */
const speakerMenuSeq = ref<number | null>(null)
const speakerNavIdx = ref(0)

function toggleSpeakerMenu(seq: number): void {
  speakerMenuSeq.value = speakerMenuSeq.value === seq ? null : seq
}

function pickSpeaker(seq: number, name: string): void {
  const draft = meeting.transcriptEdits[seq]
  if (draft !== undefined) draft.speaker = name
  speakerMenuSeq.value = null
}

/** 候选为空且输入非空 → 「新建为参会人」快捷项：档案入库 + 回填 */
function quickAddParticipant(seq: number): void {
  const draft = meeting.transcriptEdits[seq]
  const name = draft?.speaker.trim() ?? ''
  if (name === '') return
  void useMeetingConfig().saveProfile({ name, organization: '', title: '', contact: '' })
  pickSpeaker(seq, name)
}

function speakerKeydown(e: KeyboardEvent, seq: number): void {
  if (e.key === 'Escape' && speakerMenuSeq.value === seq) {
    speakerMenuSeq.value = null
    e.stopPropagation()
    return
  }
  if (speakerMenuSeq.value !== seq) return
  const list = filteredCandidates(seq)
  const creatable = list.length === 0 && (meeting.transcriptEdits[seq]?.speaker.trim() ?? '') !== ''
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    if (list.length > 0) {
      const delta = e.key === 'ArrowDown' ? 1 : -1
      speakerNavIdx.value = (speakerNavIdx.value + delta + list.length) % list.length
    }
    e.preventDefault()
  } else if (e.key === 'Enter') {
    if (list.length > 0) {
      const pick = list[speakerNavIdx.value] ?? list[0]
      if (pick !== undefined) {
        pickSpeaker(seq, pick.name)
        e.preventDefault()
      }
    } else if (creatable) {
      quickAddParticipant(seq)
      e.preventDefault()
    }
  }
}

/** 展开菜单时重置高亮；输入变化（过滤结果变化）也重置 */
watch(speakerMenuSeq, () => {
  speakerNavIdx.value = 0
})

/** 点在候选菜单/输入框组合之外时收起菜单（capture 捕获，先于菜单项 click） */
function onDocPointerDown(e: PointerEvent): void {
  if (speakerMenuSeq.value === null) return
  const inside = e.target instanceof Element && e.target.closest('.ts-combo') !== null
  if (!inside) speakerMenuSeq.value = null
}

onMounted(() => document.addEventListener('pointerdown', onDocPointerDown, true))
onBeforeUnmount(() => {
  document.removeEventListener('pointerdown', onDocPointerDown, true)
  wantFull.value = false
  meeting.closeAudio()
  if (noticeTimer !== undefined) window.clearTimeout(noticeTimer)
})

/** 编辑态说话人输入框自动聚焦（v-focus） */
const vFocus = { mounted: (el: HTMLInputElement) => el.focus() }</script>

<template>
  <div class="transcript-stream">
    <div class="ts-head">
      <span class="ts-title">{{ t('meeting.transcriptTitle') }}</span>
      <span class="ts-head-actions">
        <!-- 完整录音回放：甲板打开时收起（甲板自带播放/关闭），避免两套控件抢位 -->
        <AppButton v-if="canFullPlay && !deckVisible" :title="t('meeting.playAllHint')" @click="startFull" size="tiny">{{ t('meeting.playAll') }}</AppButton>
        <label class="ts-follow" :title="t('meeting.followHint')">
          <input
            type="checkbox"
            :checked="meeting.follow"
            @change="meeting.follow = !meeting.follow"
          />
          <span>{{ t('meeting.follow') }}</span>
        </label>
      </span>
    </div>
    <div v-if="notice !== ''" class="ts-notice">{{ notice }}</div>
    <!-- 回放甲板：统一承载分段/完整录音（播放暂停 / ±10s / 可拖进度 / 时间 / 关闭）。
         进度轨是拖拽面：宿主按下时记轨道矩形，移动中把 0..1 比例随事件下发。 -->
    <div v-if="deckVisible" class="ts-deck" :class="{ 'is-loading': fullPreparing }">
      <div class="ts-deck-row">
        <AppButton
          class="ts-deck-play"
          size="small"
          circle
          type="primary"
          :bordered="false"
          :disabled="fullPreparing"
          :title="fullPreparing ? t('meeting.playAllPreparing') : meeting.deckPlaying ? t('meeting.playerPause') : t('meeting.playerResume')"
          @click="toggleDeck"
        >
          <svg v-if="meeting.deckPlaying" class="ts-deck-ico" viewBox="0 0 24 24" fill="currentColor"><rect x="7" y="5" width="3.6" height="14" rx="1"/><rect x="13.4" y="5" width="3.6" height="14" rx="1"/></svg>
          <svg v-else class="ts-deck-ico" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5.5v13l11-6.5z"/></svg>
        </AppButton>
        <AppButton
          class="ts-deck-skip"
          size="tiny"
          :disabled="fullPreparing || meeting.deckTotal === 0"
          :title="t('meeting.playerBack10')"
          @click="skipBy(-SKIP_SECS)"
        >-10s</AppButton>
        <AppButton
          class="ts-deck-skip"
          size="tiny"
          :disabled="fullPreparing || meeting.deckTotal === 0"
          :title="t('meeting.playerForward10')"
          @click="skipBy(SKIP_SECS)"
        >+10s</AppButton>
        <span class="ts-deck-gap"></span>
        <span v-if="fullPreparing" class="ts-deck-state">{{ t('meeting.playAllPreparing') }}</span>
        <span v-else class="ts-deck-time">
          <span class="ts-deck-cur">{{ deckCurText }}</span>
          <span class="ts-deck-sep">/</span>
          <span class="ts-deck-total">{{ deckTotalText }}</span>
        </span>
        <AppButton
          class="ts-deck-close"
          size="tiny"
          circle
          quaternary
          :title="t('meeting.playerClose')"
          @click="closeDeck"
        >
          <svg class="ts-deck-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M6 6l12 12M18 6L6 18"/></svg>
        </AppButton>
      </div>
      <div
        class="ts-deck-track"
        :class="{ 'is-drag': dragging }"
        @mousedown="onTrackDown"
        @mousemove="onTrackMove"
        @mouseup="onTrackUp"
      >
        <div class="ts-deck-rail"></div>
        <div class="ts-deck-fill" :style="{ width: (fullPreparing ? 100 : deckPct) + '%' }"></div>
        <div v-if="!fullPreparing" class="ts-deck-thumb" :style="{ left: deckPct + '%' }"></div>
      </div>
    </div>
    <div
      ref="listEl"
      class="ts-list"
      @mouseenter="hovering = true"
      @mouseleave="hovering = false"
    >
      <div v-if="meeting.transcripts.length === 0" class="ts-empty">
        <p>{{ t('meeting.transcriptEmpty') }}</p>
        <p class="ts-empty-hint">{{ t('meeting.transcriptEmptyHint') }}</p>
      </div>
      <div
        v-for="seg in meeting.transcripts"
        :key="seg.seq"
        class="ts-seg"
        :class="{ pending: seg.pending, active: activeSeq === seg.seq }"
        :title="seg.pending ? '' : t('meeting.jumpHint')"
        @click="seg.pending || editing(seg.seq) ? undefined : jumpToSeg(seg)"
      >
        <span v-if="activeSeq === seg.seq && !seg.pending" class="ts-seg-now"></span>
        <!-- 准流式占位段（P7-M6）：切片已入队、转写未回——shimmer 占位卡 -->
        <div v-if="seg.pending" class="ts-pending-row">
          <span class="ts-pulse"></span>
          <span class="ts-pending-text">{{ t('meeting.transcribing') }}</span>
          <span class="ts-time">[{{ formatMMSS(seg.t0) }}]</span>
        </div>
        <template v-else>
        <div class="ts-meta">
          <span class="ts-avatar" :class="speakerClass(seg.speaker)">{{ seg.speaker === '' ? '?' : seg.speaker.slice(0, 1) }}</span>
          <span class="ts-time">[{{ formatMMSS(seg.t0) }}]</span>
          <span
            class="ts-speaker"
            :class="speakerClass(seg.speaker)"
            :title="t('meeting.editHint')"
            @click="beginEdit(seg.seq)"
          >{{ seg.speaker === '' ? '?' : seg.speaker }}</span>
          <span v-if="!seg.ok && !editing(seg.seq)" class="ts-failed">{{ t('meeting.segFailed') }}</span>
          <span class="ts-actions">
            <AppButton
              v-if="meeting.recordings.length > 0 || meeting.chunksTotal > 0"
              class="ts-play-btn"
              :class="{ 'is-playing': isPlayingSeq(seg.seq) }"
              size="tiny"
              circle
              :type="isPlayingSeq(seg.seq) ? 'primary' : 'default'"
              :bordered="!isPlayingSeq(seg.seq)"
              :title="isPlayingSeq(seg.seq) ? t('meeting.playerPause') : t('meeting.playHint')"
              @click="togglePlay(seg)"
            >
              <svg v-if="isPlayingSeq(seg.seq)" class="ts-play-ico" viewBox="0 0 24 24" fill="currentColor"><rect x="7" y="5" width="3.6" height="14" rx="1"/><rect x="13.4" y="5" width="3.6" height="14" rx="1"/></svg>
              <svg v-else class="ts-play-ico" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5.5v13l11-6.5z"/></svg>
            </AppButton>
            <AppButton v-if="!seg.ok && !editing(seg.seq)" :disabled="meeting.retryBusySeq !== null && meeting.retryBusySeq !== seg.seq" :title="t('meeting.retranscribeHint')" @click="doRetry(seg.seq)" size="tiny">{{ meeting.retryBusySeq === seg.seq ? t('meeting.retranscribing') : t('meeting.retranscribe') }}</AppButton>
            <AppButton v-else-if="seg.ok && seg.text.trim() !== ''" :disabled="!canTranslate()" :title="translateTitle()" @click="doTranslate(seg.seq)" size="tiny">{{ translateLabel(seg.seq) }}</AppButton>
            <AppButton :title="t('meeting.quoteHint')" @click="quote(seg)" size="tiny">
              {{ t('meeting.quote') }}
            </AppButton>
            <AppButton v-if="!editing(seg.seq)" :title="t('meeting.editHint')" @click="beginEdit(seg.seq)" size="tiny">
              {{ t('meeting.edit') }}
            </AppButton>
          </span>
        </div>
        <!-- 编辑草稿态：说话人选人组合框 + 文本输入，保存/取消；pending 期间锁定 -->
        <div v-if="editing(seg.seq)" class="ts-edit">
          <div class="ts-edit-row">
            <div class="ts-combo">
              <input
                v-model="meeting.transcriptEdits[seg.seq].speaker"
                v-focus
                class="ts-edit-speaker"
                type="text"
                :placeholder="t('meeting.speakerPlaceholder')"
                :title="t('meeting.speakerPick')"
                :disabled="meeting.transcriptEdits[seg.seq].pending"
                spellcheck="false"
                @focus="speakerMenuSeq = seg.seq"
                @click="speakerMenuSeq = seg.seq"
                @keydown="speakerKeydown($event, seg.seq)"
              />
              <button
                type="button"
                class="ts-combo-btn"
                tabindex="-1"
                :title="t('meeting.speakerPick')"
                :disabled="meeting.transcriptEdits[seg.seq].pending"
                @click="toggleSpeakerMenu(seg.seq)"
              >▾</button>
              <div v-if="speakerMenuSeq === seg.seq" class="ts-combo-menu" role="listbox">
                <button
                  v-for="(c, ci) in filteredCandidates(seg.seq)"
                  :key="c.name"
                  type="button"
                  class="ts-combo-item"
                  :class="{ hl: ci === speakerNavIdx }"
                  role="option"
                  :aria-selected="meeting.transcriptEdits[seg.seq].speaker === c.name"
                  @mousemove="speakerNavIdx = ci"
                  @mousedown.prevent
                  @click="pickSpeaker(seg.seq, c.name)"
                >
                  <span class="ts-combo-dot" :class="speakerClass(c.name)"></span>
                  <span class="ts-combo-name">{{ c.name }}</span>
                  <span v-if="c.sub !== ''" class="ts-combo-sub">{{ c.sub }}</span>
                </button>
                <button
                  v-if="filteredCandidates(seg.seq).length === 0 && meeting.transcriptEdits[seg.seq].speaker.trim() !== ''"
                  type="button"
                  class="ts-combo-item create"
                  role="option"
                  @mousedown.prevent
                  @click="quickAddParticipant(seg.seq)"
                >
                  <span class="ts-combo-dot" :class="speakerClass(meeting.transcriptEdits[seg.seq].speaker)"></span>
                  <span class="ts-combo-name">{{ t('meeting.speakerCreate').replace('{0}', meeting.transcriptEdits[seg.seq].speaker.trim()) }}</span>
                </button>
                <div v-if="filteredCandidates(seg.seq).length === 0 && meeting.transcriptEdits[seg.seq].speaker.trim() === ''" class="ts-combo-empty">
                  {{ t('meeting.speakerNoMatch') }}
                </div>
              </div>
            </div>
            <span class="ts-edit-actions">
              <AppButton :disabled="meeting.transcriptEdits[seg.seq].pending" @click="saveEdit(seg.seq)" size="tiny" type="primary">{{ t('common.save') }}</AppButton>
              <AppButton :disabled="meeting.transcriptEdits[seg.seq].pending" @click="cancelEdit(seg.seq)" size="tiny">{{ t('common.cancel') }}</AppButton>
            </span>
          </div>
          <textarea
            v-model="meeting.transcriptEdits[seg.seq].text"
            class="ts-edit-text"
            rows="3"
            :disabled="meeting.transcriptEdits[seg.seq].pending"
            spellcheck="false"
          ></textarea>
          <span v-if="meeting.transcriptEdits[seg.seq].error !== null" class="ts-failed">
            {{ meeting.transcriptEdits[seg.seq].error }}
          </span>
          <span v-else-if="meeting.transcriptEdits[seg.seq].pending" class="ts-pending">{{ t('meeting.saving') }}</span>
        </div>
        <div v-else class="ts-text">{{ seg.text }}</div>
        <div v-if="!editing(seg.seq) && seg.translation !== undefined" class="ts-translation">
          {{ seg.translation }}
        </div>
        </template>
      </div>
    </div>
  </div>
</template>

<style scoped>
.transcript-stream {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
.ts-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 6px 12px;
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}
.ts-title {
  font-size: var(--fs-m);
  color: var(--text);
}
/* 头部右侧动作组：完整录音回放（按钮+音频控件）+ 跟随开关 */
.ts-head-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
}
.ts-follow {
  display: flex;
  align-items: center;
  gap: 5px;
  cursor: pointer;
  color: var(--text2);
  font-size: var(--fs-s);
  user-select: none;
}
/* ---- 回放甲板：单一音源权威（宿主 WASAPI），进度轨可拖，分段跳转统一入口 ---- */
.ts-deck {
  margin: 8px 12px 4px;
  padding: 8px 10px 7px;
  border: 1px solid var(--border);
  border-radius: 10px;
  background: var(--surface);
  flex-shrink: 0;
}
.ts-deck-row {
  display: flex;
  align-items: center;
  gap: 8px;
}
/* 甲板三钮 = naive（主色圆片 / tiny 描边 / quaternary 圆片）：尺寸、配色、禁用态
   全由 naive 主题给。chrome 类名只作截图闸钩子——手搓规则留着就会盖掉 naive
   （权威层在 naive 层之后应用，同名属性后者胜，§6.8 血训①）。 */
.ts-deck-ico { width: 14px; height: 14px; flex-shrink: 0; }
/* naive 的描边画在子节点上且写 `border-radius: inherit`，本引擎不解析 inherit ⇒
   圆角钮会套一方框描边环，必须显式给同值（§6.14 同款坑）。 */
.ts-deck-skip .n-button__border,
.ts-deck-skip .n-button__state-border { border-radius: 3px; }
/* 时间推右缘（native 无 margin:auto，用弹性占位） */
.ts-deck-gap { flex: 1; min-width: 0; }
.ts-deck-time {
  display: flex; align-items: baseline; gap: 4px;
  font-size: var(--fs-s); font-variant-numeric: tabular-nums;
  color: var(--text2); flex-shrink: 0;
}
.ts-deck-cur { color: var(--text); font-weight: 600; }
.ts-deck-sep { opacity: .6; }
.ts-deck-state { font-size: var(--fs-s); color: var(--text2); flex-shrink: 0; }
.ts-deck-close .ts-deck-ico { width: 13px; height: 13px; }
/* 进度轨 = 拖拽面（mousedown+mousemove 被宿主识别为拖动通道）：
   命中区 18px 高，视觉轨 4px 居中，拇指 12px（悬停/拖动放大到 16px，绝对定位不动布局） */
.ts-deck-track {
  position: relative; height: 18px; margin-top: 5px;
  cursor: pointer;
}
.ts-deck-rail {
  position: absolute; left: 0; right: 0; top: 7px; height: 4px;
  border-radius: 2px; background: var(--border);
}
/* 已完成段与拇指用 naive 主色绿（#18a058 = naive 主题 common.primaryColor，
   light/dark 同值，chrome 的豆沙绿不参与 naive）——与主色圆片播放钮同一色系，
   不再用 chrome 的 accent 近黑。 */
.ts-deck-fill {
  position: absolute; left: 0; top: 7px; height: 4px;
  border-radius: 2px; background: #18a058;
}
.ts-deck-thumb {
  position: absolute; top: 3px; width: 12px; height: 12px;
  margin-left: -6px; border-radius: 6px;
  background: #18a058;
  border: 2px solid var(--surface);
  transition: width .12s ease, height .12s ease, top .12s ease, margin-left .12s ease;
}
.ts-deck-track:hover .ts-deck-thumb,
.ts-deck-track.is-drag .ts-deck-thumb {
  top: 1px; width: 16px; height: 16px; margin-left: -8px; border-radius: 8px;
}
/* 合并中：轨道呈骨架色（V 线无 keyframes，静态骨架不假装进度） */
.ts-deck.is-loading .ts-deck-fill { background: var(--border); }
.ts-deck.is-loading .ts-deck-track { cursor: default; }

/* 播放中的段：左缘色标 + 底色微亮（聚焦当前句；颜色全走主题令牌，无 color-mix） */
.ts-seg.active {
  background: var(--hover);
}
/* 当前播放段左侧强调条（引擎不绘制 inset box-shadow，用真实元素） */
.ts-seg-now {
  position: absolute; left: -1px; top: 7px; bottom: 7px; width: 3px;
  border-radius: 2px; background: var(--accent);
}
.ts-seg.active .ts-time {
  color: var(--text);
  font-weight: 600;
}
/* 卡片可点击跳转的手型（文字区；编辑态内部元素照常） */
.ts-seg { cursor: pointer; }
.ts-seg .ts-actions, .ts-seg .ts-edit, .ts-seg input, .ts-seg select {
  cursor: default;
}

.ts-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 8px 12px;
}
.ts-empty {
  height: 100%;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  color: var(--text2);
  font-size: var(--fs-m);
  text-align: center;
  padding: 0 24px;
}
.ts-empty-hint {
  font-size: var(--fs-s);
  opacity: 0.8;
}
.ts-seg {
  position: relative;
  padding: 7px 10px;
  border-radius: 8px;
  margin-bottom: 4px;
  border: 1px solid transparent;
}
.ts-seg:hover {
  background: var(--hover);
}
/* 准流式占位卡：微光扫过动画提示"正在识别" */
.ts-seg.pending {
  background: var(--hover);
  border-color: var(--border);
}
.ts-pending-row {
  display: flex;
  align-items: center;
  gap: 9px;
}
.ts-pending-text {
  color: var(--text2);
  font-size: var(--fs-s);
  animation: ts-pulse 1.6s ease-in-out infinite;
}
@keyframes ts-pulse {
  0%, 100% { opacity: 1; }
  50% { opacity: 0.45; }
}
.ts-pulse {
  width: 8px;
  height: 8px;
  border-radius: 4px;
  background: var(--accent, #5b8dd6);
  animation: ts-pulse 1.1s ease-in-out infinite;
  flex-shrink: 0;
}
@keyframes ts-pulse {
  0%, 100% { opacity: 1; transform: scale(1); }
  50% { opacity: 0.3; transform: scale(0.72); }
}
.ts-avatar {
  width: 20px;
  height: 20px;
  border-radius: 10px;
  color: #fff;
  font-size: 11px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  user-select: none;
}
.ts-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 3px;
  flex-wrap: wrap;
  row-gap: 2px;
}
.ts-time {
  color: var(--text2);
  font-size: var(--fs-s);
  font-variant-numeric: tabular-nums;
}
.ts-speaker {
  font-size: var(--fs-s);
  padding: 0 7px;
  border-radius: 999px;
  color: #fff;
  max-width: 140px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  cursor: pointer;
  user-select: none;
}
.spk-0 { background: #4f7cc9; }
.spk-1 { background: #5da05d; }
.spk-2 { background: #b8863e; }
.spk-3 { background: #9a6fb8; }
.spk-4 { background: #c46a6a; }
.ts-failed {
  color: #c46a6a;
  font-size: var(--fs-s);
}
.ts-actions {
  margin-left: auto;
  display: none;
  align-items: center;
  gap: 4px;
}
.ts-seg:hover .ts-actions {
  display: flex;
}
/* 段内回放钮 = naive tiny 圆片：在播 → `type="primary"` 实心绿无描边，未播 → default
   描边（配色/尺寸/悬停态全由 naive 主题给）。类名只作截图闸钩子
   （`.ts-play-btn.is-playing` 用来判在播态落在哪一行），不写手搓样式。
   描边子节点的 `border-radius: inherit` 本引擎不解析 ⇒ 按 tiny 高 22px 显式给半径。 */
.ts-play-btn .n-button__border,
.ts-play-btn .n-button__state-border { border-radius: 11px; }
.ts-play-ico { width: 11px; height: 11px; flex-shrink: 0; }
.ts-text {
  color: var(--text);
  font-size: var(--fs-m);
  line-height: 1.5;
  white-space: pre-wrap;
  word-break: break-word;
}
.ts-edit {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.ts-edit-row {
  display: flex;
  align-items: center;
  gap: 8px;
}
/* 说话人选人组合框：输入框 + ▾ 按钮 + 候选菜单 */
.ts-combo {
  position: relative;
  width: 230px;
  max-width: 60%;
  display: flex;
}
.ts-edit-speaker {
  border: 1px solid var(--border);
  border-right: none;
  border-radius: 4px 0 0 4px;
  background: var(--surface);
  color: var(--text);
  padding: 3px 8px;
  font-size: var(--fs-s);
  flex: 1;
  min-width: 0;
}
.ts-combo-btn {
  border: 1px solid var(--border);
  border-radius: 0 4px 4px 0;
  background: var(--chrome);
  color: var(--text2);
  font-size: 10px;
  padding: 0 8px;
  cursor: pointer;
}
.ts-combo-btn:hover:not(:disabled) {
  background: var(--hover2);
  color: var(--text);
}
.ts-combo-menu {
  position: absolute;
  top: calc(100% + 3px);
  left: 0;
  z-index: 30;
  width: max-content;
  min-width: 100%;
  max-width: 300px;
  max-height: 210px;
  overflow-y: auto;
  background: var(--chrome);
  border: 1px solid var(--border);
  border-radius: 6px;
  box-shadow: 0 6px 18px rgba(0, 0, 0, 0.18);
  padding: 3px;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.ts-combo-item {
  display: flex;
  align-items: center;
  gap: 7px;
  border: none;
  background: transparent;
  color: var(--text);
  border-radius: 4px;
  padding: 4px 7px;
  font-size: var(--fs-s);
  cursor: pointer;
  text-align: left;
}
.ts-combo-item:hover {
  background: var(--hover);
}
.ts-combo-dot {
  width: 8px;
  height: 8px;
  border-radius: 4px;
  flex-shrink: 0;
}
.ts-combo-name {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.ts-combo-sub {
  color: var(--text2);
  font-size: var(--fs-s);
  margin-left: auto;
  padding-left: 10px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  max-width: 160px;
}
.ts-combo-empty {
  color: var(--text2);
  font-size: var(--fs-s);
  padding: 5px 7px;
}
.ts-edit-text {
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--surface);
  color: var(--text);
  padding: 4px 8px;
  font-size: var(--fs-m);
  resize: vertical;
  font-family: inherit;
}
.ts-edit-speaker:focus,
.ts-edit-text:focus {
  outline: 1px solid var(--accent);
}
.ts-edit-speaker:disabled,
.ts-edit-text:disabled {
  opacity: 0.6;
}
.ts-pending {
  color: var(--text2);
  font-size: var(--fs-s);
}
.ts-edit-actions {
  display: flex;
  gap: 6px;
}
/* 回放失败等瞬时提示条 */
.ts-notice {
  padding: 4px 12px;
  font-size: var(--fs-s);
  color: var(--text2);
  background: var(--hover);
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}
/* LLM 译文副行：弱化展示于原文下方 */
.ts-translation {
  margin-top: 3px;
  padding-left: 8px;
  border-left: 2px solid var(--border);
  color: var(--text2);
  font-size: var(--fs-s);
  line-height: 1.5;
  white-space: pre-wrap;
  word-break: break-word;
}
/* 键盘高亮项与「新建为参会人」快捷项 */
.ts-combo-item.hl {
  background: var(--hover);
}
.ts-combo-item.create {
  color: var(--accent);
  border-top: 1px solid var(--border);
  border-radius: 0 0 4px 4px;
}
</style>
