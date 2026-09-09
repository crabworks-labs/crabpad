<script setup lang="ts">
/** 转写流（会议模式右栏，M1 占位）：只读段落流 + 跟随滚动开关 + 悬停暂停 + 悬停操作。
 * M2 起 transcript 事件驱动 store.transcripts 追加（本组件渲染逻辑已就绪）；
 * M1 无转写产出，展示占位空态。每段悬停出「引用到笔记」（以
 * > [MM:SS] 说话人: 内容 经 store.insertRequest 桥接进手工记录光标处）与
 * 「编辑」（M3 确认整理：转写段纠错/说话人改名，M1 置灰）。 */

import { computed, ref, watch } from 'vue'
import { useMeeting } from './store'
import { formatMMSS } from './store'
import { t } from '../i18n'

const meeting = useMeeting()
const listEl = ref<HTMLElement | null>(null)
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
          <span v-if="!seg.ok" class="ts-failed">{{ t('meeting.segFailed') }}</span>
          <span class="ts-actions">
            <button type="button" class="ts-btn" :title="t('meeting.quoteHint')" @click="quote(seg)">
              {{ t('meeting.quote') }}
            </button>
            <button type="button" class="ts-btn" disabled :title="t('meeting.editM3Hint')">
              {{ t('meeting.edit') }}
            </button>
          </span>
        </div>
        <div class="ts-text">{{ seg.text }}</div>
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
</style>
