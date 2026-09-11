<script setup lang="ts">
/** 转写流（会议模式右栏）：只读段落流 + 跟随滚动开关 + 悬停暂停 + 悬停操作。
 * transcript 事件驱动 store.transcripts（按 seq upsert，确认整理的宿主确认事件
 * 覆盖本地段）。每段悬停出「引用到笔记」（以 > [MM:SS] 说话人: 内容 经
 * store.insertRequest 桥接进手工记录光标处）与「编辑」（M3 确认整理：纠错/改名，
 * 草稿在 store.transcriptEdits，宿主确认事件到达才落正式段）。 */

import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { useMeeting } from './store'
import { formatMMSS } from './store'
import { t } from '../i18n'

const meeting = useMeeting()
const listEl = ref<HTMLElement | null>(null)

/* ---- 录音回放（M4 后迭代，用户需求：结束的会议可回放录音） ----
 * 段 t0 落在哪片切片的时间窗内就播哪片（app.local/meeting-audio/chunk-NNN.wav，
 * 宿主资源拦截按当前打开会话目录出文件）。全程一段一音源，切段即换。 */
const playingSeq = ref<number | null>(null)
const audioEl = ref<HTMLAudioElement | null>(null)

function chunkNameFor(t0: number): string | null {
  // 时间窗 = 每片 30~60s；以 30s 粒度估算片序（与 PcmChunker 满片节奏一致，
  // 静音切导致的偏移以最近片兜底；宿主按文件名严格校验，越界 404 静默）
  if (meeting.chunksTotal === 0) return null
  const idx = Math.min(meeting.chunksTotal, Math.max(1, Math.floor(t0 / 30) + 1))
  return `chunk-${String(idx).padStart(3, '0')}.wav`
}

function togglePlay(seg: { seq: number; t0: number }): void {
  if (playingSeq.value === seg.seq) {
    stopPlay()
    return
  }
  const name = chunkNameFor(seg.t0)
  if (name === null) return
  stopPlay()
  const audio = new Audio(`https://app.local/meeting-audio/${name}`)
  audioEl.value = audio
  playingSeq.value = seg.seq
  audio.onended = () => stopPlay()
  audio.onerror = () => stopPlay()
  void audio.play().catch(() => stopPlay())
}

function stopPlay(): void {
  if (audioEl.value !== null) {
    audioEl.value.pause()
    audioEl.value.src = ''
    audioEl.value = null
  }
  playingSeq.value = null
}

onBeforeUnmount(stopPlay)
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
</script>

<template>
  <div class="transcript-stream">
    <div class="ts-head">
      <span class="ts-title">{{ t('meeting.transcriptTitle') }}</span>
      <label class="ts-follow" :title="t('meeting.followHint')">
        <input
          type="checkbox"
          :checked="meeting.follow"
          @change="meeting.follow = !meeting.follow"
        />
        <span>{{ t('meeting.follow') }}</span>
      </label>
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
      >
        <div class="ts-meta">
          <span class="ts-time">[{{ formatMMSS(seg.t0) }}]</span>
          <span class="ts-speaker" :class="speakerClass(seg.speaker)">{{ seg.speaker === '' ? '?' : seg.speaker }}</span>
          <span v-if="!seg.ok && !editing(seg.seq)" class="ts-failed">{{ t('meeting.segFailed') }}</span>
          <span class="ts-actions">
            <button
              v-if="meeting.recordings.length > 0 || meeting.chunksTotal > 0"
              type="button"
              class="ts-btn"
              :title="playingSeq === seg.seq ? t('meeting.playStop') : t('meeting.playHint')"
              @click="togglePlay(seg)"
            >{{ playingSeq === seg.seq ? '⏹' : '▶' }}</button>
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
        <!-- 编辑草稿态：说话人 + 文本双输入，保存/取消；pending 期间锁定 -->
        <div v-if="editing(seg.seq)" class="ts-edit">
          <input
            v-model="meeting.transcriptEdits[seg.seq].speaker"
            class="ts-edit-speaker"
            type="text"
            :placeholder="t('meeting.speakerPlaceholder')"
            :disabled="meeting.transcriptEdits[seg.seq].pending"
            spellcheck="false"
          />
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
        <div v-else class="ts-text">{{ seg.text }}</div>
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
.ts-follow {
  display: flex;
  align-items: center;
  gap: 5px;
  cursor: pointer;
  color: var(--text2);
  font-size: var(--fs-s);
  user-select: none;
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
  border-radius: 6px;
  margin-bottom: 4px;
}
.ts-seg:hover {
  background: var(--hover);
}
.ts-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 3px;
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
  gap: 5px;
}
.ts-edit-speaker {
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--surface);
  color: var(--text);
  padding: 2px 8px;
  font-size: var(--fs-s);
  width: 180px;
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
</style>
