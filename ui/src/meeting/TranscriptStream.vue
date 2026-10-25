<script setup lang="ts">
/** 转写流（会议模式右栏）：只读段落流 + 跟随滚动开关 + 悬停暂停 + 悬停操作。
 * transcript 事件驱动 store.transcripts（按 seq upsert，确认整理的宿主确认事件
 * 覆盖本地段）。每段悬停出「引用到笔记」（以 > [MM:SS] 说话人: 内容 经
 * store.insertRequest 桥接进手工记录光标处）与「编辑」（M3 确认整理：纠错/改名，
 * 草稿在 store.transcriptEdits，宿主确认事件到达才落正式段）。 */

import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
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

/* ---- 录音回放（2026-10-24 期二补丁：迁移到原生桥） ----
 * 旧实现走 WebView2 的 app.local/meeting-audio 虚拟通道，原生宿主从未实现：
 * 点播放静默失败。现在经 meetingPlayAudio/meetingStopAudio 桥命令由宿主 WASAPI
 * 渲染线程出声；播完/停止/失败由宿主 playbackFinished 事件复位按钮态。
 * 段 t0 落在哪片切片的时间窗内就播哪片。全程一段一音源，切段即换。 */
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

/** 2026-10-24 重设计：卡片 ▶ 与「点击转写文字」统一到**单一播放器条**——
 * 任何来源的播放（分段/完整）都显示同一条进度条（可拖），点击卡片文字 =
 * 跳到该句在录音里的起点（同文件 seek 不重播；不同文件先切源再 seek）。 */

/** 播放条与卡片统一消费当前文件的片内位置；宿主上报与拖动预览共用。 */
const playerPosition = computed(() =>
  Math.max(0, (meeting.playbackPreview ?? meeting.playbackPos?.positionSample ?? 0) - meeting.playingMeetingStart),
)

/** 当前在播文件对应的「焦点段」：播放位置落在其样本区间内则高亮 */
const activeSeq = computed(() => {
  const pos = meeting.playbackPos
  if (pos === null) return playingSeq.value
  const hit = meeting.transcripts.find(
    (seg) =>
      seg.startSample !== undefined &&
      seg.endSample !== undefined &&
      pos.positionSample >= seg.startSample &&
      pos.positionSample < seg.endSample,
  )
  return hit !== undefined ? hit.seq : null
})

/** 点击转写卡片（文字/时间）：跳到该句起点播放。同文件 seek 不重播。 */
function jumpToSeg(seg: { seq: number; t0: number; startSample?: number }): void {
  wantFull.value = false
  if (!meeting.jumpToTranscript(seg.seq)) {
    flashNotice(chunkNameFor(seg) === null ? t('meeting.segmentMissing') : t('meeting.audioPlayError'))
    return
  }
  playingSeq.value = seg.seq
}

function previewSeek(sample: number): void {
  if (meeting.playbackPos !== null) meeting.playbackPreview = sample + meeting.playingMeetingStart
}

function onSeek(sample: number): void {
  meeting.seekAudio(sample + meeting.playingMeetingStart)
}

function togglePlay(seg: { seq: number; t0: number; startSample?: number }): void {
  if (playingSeq.value === seg.seq && meeting.playingFile !== null) {
    stopPlay()
    return
  }
  jumpToSeg(seg)
}

function stopPlay(): void {
  meeting.stopAudio()
  playingSeq.value = null
}

function stopAllPlayback(): void {
  stopPlay()
  stopFull()
}

// 宿主收口（播完/停止/失败）→ 复位分段播放按钮态
watch(
  () => meeting.playingFile,
  (f) => {
    if (f === null) playingSeq.value = null
  },
)

/* ---- 完整录音回放（总录音按钮）：宿主后台把全部切片合并为 recording-full.wav
 * （meetingAudioMerge → meetingAudioMergeResult），经同一回放通道出文件；
 * 原生 audio 控件可拖进度/暂停。与分段回放互斥；切片集合变化时 store 失效重建。 ---- */
/** 完整回放在播 = store.playingFile 指向合并产物（宿主 WASAPI 单音源权威） */
const fullUrl = computed(() => (meeting.playingFile === FULL_RECORDING_FILE ? FULL_RECORDING_FILE : null))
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

function startFull(): void {
  stopPlay()
  wantFull.value = true
  if (meeting.fullAudioState === 'ready') playFull()
  else meeting.mergeFullAudio()
}

function playFull(): void {
  playingSeq.value = null
  meeting.playAudio(FULL_RECORDING_FILE)
}

function stopFull(): void {
  if (fullUrl.value !== null) meeting.stopAudio()
  wantFull.value = false
}

function toggleFull(): void {
  if (fullUrl.value !== null || wantFull.value) stopFull()
  else startFull()
}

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
  return meeting.llmConfigured ? t('meeting.translateHint') : t('meeting.llmNotConfigured')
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
  stopPlay()
  stopFull()
  if (noticeTimer !== undefined) window.clearTimeout(noticeTimer)
})

/** 编辑态说话人输入框自动聚焦（v-focus） */
const vFocus = { mounted: (el: HTMLInputElement) => el.focus() }</script>

<template>
  <div class="transcript-stream">
    <div class="ts-head">
      <span class="ts-title">{{ t('meeting.transcriptTitle') }}</span>
      <span class="ts-head-actions">
        <!-- 完整录音回放（总录音按钮） -->
        <button
          v-if="canFullPlay"
          type="button"
          class="ts-btn ts-full-btn"
          :title="fullUrl !== null ? t('meeting.playStop') : t('meeting.playAllHint')"
          :disabled="fullPreparing"
          @click="toggleFull"
        >{{ fullUrl !== null ? `⏹` : fullPreparing ? t('meeting.playAllPreparing') : `▶ ${t('meeting.playAll')}` }}</button>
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
    <!-- 播放器条：任何来源的回放统一在这里出进度条（可拖）+ 时间 + 停止 -->
    <div v-if="meeting.playingFile !== null" class="ts-player">
      <button type="button" class="ts-player-stop" :title="t('meeting.playStop')" @click="stopAllPlayback">⏹</button>
      <input
        class="ts-player-range"
        type="range"
        min="0"
        :max="meeting.playbackPos?.totalSamples ?? 1"
        :value="playerPosition"
        @input="previewSeek(($event.target as HTMLInputElement).valueAsNumber)"
        @change="onSeek(($event.target as HTMLInputElement).valueAsNumber)"
      />
      <span class="ts-player-time">
        {{ formatMMSS(Math.floor(playerPosition / 16000)) }}
        / {{ formatMMSS(Math.floor((meeting.playbackPos?.totalSamples ?? 0) / 16000)) }}
      </span>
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
            <button
              v-if="meeting.recordings.length > 0 || meeting.chunksTotal > 0"
              type="button"
              class="ts-btn"
              :title="playingSeq === seg.seq ? t('meeting.playStop') : t('meeting.playHint')"
              @click="togglePlay(seg)"
            >{{ playingSeq === seg.seq ? '⏹' : '▶' }}</button>
            <button
              v-if="!seg.ok && !editing(seg.seq)"
              type="button"
              class="ts-btn"
              :disabled="meeting.retryBusySeq !== null && meeting.retryBusySeq !== seg.seq"
              :title="t('meeting.retranscribeHint')"
              @click="doRetry(seg.seq)"
            >{{ meeting.retryBusySeq === seg.seq ? t('meeting.retranscribing') : t('meeting.retranscribe') }}</button>
            <button
              v-else-if="seg.ok && seg.text.trim() !== ''"
              type="button"
              class="ts-btn"
              :disabled="!canTranslate()"
              :title="translateTitle()"
              @click="doTranslate(seg.seq)"
            >{{ translateLabel(seg.seq) }}</button>
            <button type="button" class="ts-btn" :title="t('meeting.quoteHint')" @click="quote(seg)">
              {{ t('meeting.quote') }}
            </button>
            <button
              v-if="!editing(seg.seq)"
              type="button"
              class="ts-btn"
              :title="t('meeting.editHint')"
              @click="beginEdit(seg.seq)"
            >
              {{ t('meeting.edit') }}
            </button>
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
              <button
                type="button"
                class="ts-btn primary"
                :disabled="meeting.transcriptEdits[seg.seq].pending"
                @click="saveEdit(seg.seq)"
              >{{ t('common.save') }}</button>
              <button
                type="button"
                class="ts-btn"
                :disabled="meeting.transcriptEdits[seg.seq].pending"
                @click="cancelEdit(seg.seq)"
              >{{ t('common.cancel') }}</button>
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
.ts-full-btn { white-space: nowrap; }
.ts-follow {
  display: flex;
  align-items: center;
  gap: 5px;
  cursor: pointer;
  color: var(--text2);
  font-size: var(--fs-s);
  user-select: none;
}
/* 播放器条：单一音源权威（宿主 WASAPI），进度条可拖；苹果范：细轨 + 圆钮 */
.ts-player {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 12px;
  margin-bottom: 6px;
  background: var(--surface, #f5f5f5);
  border-radius: 12px;
}
.ts-player-stop {
  width: 28px;
  height: 28px;
  border: none;
  border-radius: 50%;
  background: var(--text, #222);
  color: var(--bg, #fff);
  font-size: 11px;
  cursor: pointer;
  flex: none;
}
.ts-player-range {
  flex: 1;
  height: 4px;
  accent-color: var(--accent, #2f6fed);
  cursor: pointer;
}
.ts-player-time {
  font-size: 11px;
  color: var(--text-2, #666);
  font-variant-numeric: tabular-nums;
  flex: none;
}

/* 播放中的段：左缘点标 + 底色微亮（聚焦当前句） */
.ts-seg.active {
  background: color-mix(in srgb, var(--accent, #2f6fed) 8%, transparent);
}
.ts-seg.active .ts-time {
  color: var(--accent, #2f6fed);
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
  gap: 4px;
}
.ts-seg:hover .ts-actions {
  display: flex;
}
.ts-btn {
  border: 1px solid var(--border);
  background: var(--chrome);
  color: var(--text);
  border-radius: 4px;
  font-size: var(--fs-s);
  padding: 1px 8px;
  cursor: pointer;
}
.ts-btn:hover:not(:disabled) {
  background: var(--hover2);
}
.ts-btn:disabled {
  color: var(--text2);
  cursor: default;
}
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
.ts-btn.primary {
  background: var(--accent);
  border-color: var(--accent);
  color: #fff;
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
