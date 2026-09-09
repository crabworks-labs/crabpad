<script setup lang="ts">
/** 会议模式全屏工作台（M1，设计 v1.1：替代四步向导）。
 * 三段布局：顶部控制条（主题/项目/参会人 + 状态灯 + 计时 + 录音/暂停/继续/结束/取消/
 * 生成纪要/退出）+ 左栏 Monaco 手工记录（NotesPane，全程可编辑）+ 右栏转写流
 * （TranscriptStream，M1 占位）+ 底部状态行（切片/已转字数/上次错误）。
 * 进入模式即建会（meetingStart 不带录音开关，纯手工记录可用）；结束会议 ≠ 退出模式
 * （结束后工作台保留，可继续编辑/生成纪要）；进行中退出 = 确认后最小化到状态栏
 * （宿主管线自治，录音/计时/落盘不中断）。计时秒针与 5s 状态兜底轮询在 App.vue 常驻，
 * 最小化期间照常运转。 */

import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import NotesPane from '../meeting/NotesPane.vue'
import TranscriptStream from '../meeting/TranscriptStream.vue'
import { useMeeting } from '../meeting/store'
import { t, tf } from '../i18n'
import { confirmBox } from '../msgbox'

const emit = defineEmits<{ close: [] }>()

const meeting = useMeeting()

/** 相位状态灯文案与配色键 */
const phaseText = computed(() => t(`meeting.phase.${meeting.phase}`))
const phaseClass = computed(() => {
  switch (meeting.phase) {
    case 'recording':
      return meeting.recordOn ? 'rec' : 'live'
    case 'paused':
      return 'paused'
    case 'stopping':
      return 'stopping'
    case 'done':
      return 'done'
    case 'cancelled':
      return 'cancelled'
    default:
      return 'idle'
  }
})

/** 转写累计字数（M1 恒 0；M2 随段落增长） */
const transcriptChars = computed(() =>
  meeting.transcripts.reduce((n, seg) => n + seg.text.length, 0),
)

const metaExpanded = ref(true)

function toggleRecord(): void {
  meeting.toggleRecord()
}

async function doCancel(): Promise<void> {
  const ok = await confirmBox(t('meeting.confirmCancel'), { kind: 'warn', danger: true })
  if (!ok) return
  meeting.flushNotes()
  meeting.cancelMeeting()
}

/** 退出模式：进行中 → 确认后最小化（管线不中断）；已结束/未开始 → 落盘复位退出 */
async function exitMode(): Promise<void> {
  if (meeting.isActive) {
    const ok = await confirmBox(t('meeting.confirmExit'), {
      kind: 'info',
      confirmLabel: t('meeting.minimize'),
      cancelLabel: t('common.cancel'),
    })
    if (!ok) return
    meeting.flushNotes()
    meeting.minimized = true
    emit('close')
    return
  }
  meeting.flushNotes()
  meeting.reset()
  emit('close')
}

onMounted(() => {
  // 进入即建会（恢复/最小化返回时 phase 已非 idle，不重复建会）
  if (meeting.phase === 'idle' && meeting.meetingId === null) {
    meeting.startMeeting()
  }
  meeting.pollStatus()
})

onBeforeUnmount(() => {
  // 兜底冲刷（正常退出路径已在 exitMode flush；意外卸载防尾差丢失）
  meeting.flushNotes()
})
</script>

<template>
  <div class="meeting-mode">
    <!-- 控制条 -->
    <header class="mm-topbar">
      <div class="mm-row">
        <input
          v-model="meeting.title"
          class="mm-input mm-title"
          type="text"
          :placeholder="t('meeting.titlePlaceholder')"
          :title="t('meeting.title')"
        />
        <span class="mm-phase" :class="phaseClass" :title="phaseText">
          <i class="mm-dot"></i>{{ phaseText }}
        </span>
        <span class="mm-timer">{{ meeting.elapsedText }}</span>
        <span class="mm-flex"></span>
        <button
          type="button"
          class="btn"
          :class="{ on: meeting.recordOn }"
          :disabled="!meeting.isActive"
          @click="toggleRecord"
        >{{ meeting.recordOn ? t('meeting.recordStop') : t('meeting.recordStart') }}</button>
        <button
          type="button"
          class="btn"
          :disabled="meeting.phase !== 'recording'"
          @click="meeting.pauseMeeting()"
        >{{ t('meeting.pause') }}</button>
        <button
          type="button"
          class="btn"
          :disabled="meeting.phase !== 'paused'"
          @click="meeting.resumeMeeting()"
        >{{ t('meeting.resume') }}</button>
        <button
          type="button"
          class="btn primary"
          :disabled="meeting.phase !== 'recording' && meeting.phase !== 'paused'"
          @click="meeting.stopMeeting()"
        >{{ t('meeting.stop') }}</button>
        <button
          type="button"
          class="btn"
          :title="t('meeting.summaryHint')"
          :disabled="true"
        >{{ t('meeting.summary') }}</button>
        <button
          type="button"
          class="btn"
          :disabled="!meeting.isActive"
          @click="doCancel"
        >{{ t('meeting.cancel') }}</button>
        <button type="button" class="btn" @click="exitMode">{{ t('meeting.exit') }}</button>
        <button
          type="button"
          class="btn mm-meta-toggle"
          :title="t('meeting.metaToggle')"
          @click="metaExpanded = !metaExpanded"
        >{{ metaExpanded ? '▾' : '▸' }}{{ t('meeting.meta') }}</button>
      </div>
      <div v-if="metaExpanded" class="mm-row mm-meta">
        <label class="mm-label">{{ t('meeting.project') }}</label>
        <input
          v-model="meeting.project"
          class="mm-input"
          type="text"
          :placeholder="t('meeting.projectPlaceholder')"
        />
        <label class="mm-label">{{ t('meeting.participants') }}</label>
        <input
          v-model="meeting.participantsText"
          class="mm-input mm-participants"
          type="text"
          :placeholder="t('meeting.participantsPlaceholder')"
        />
      </div>
    </header>

    <!-- 双栏：手工记录（Monaco 第二实例） | 转写流 -->
    <div class="mm-body">
      <section class="mm-notes">
        <div class="mm-pane-head">
          <span>{{ t('meeting.notesTitle') }}</span>
          <button
            type="button"
            class="btn"
            :title="t('meeting.markHint')"
            :disabled="!meeting.isActive && meeting.phase !== 'done'"
            @click="meeting.markHighlight()"
          >{{ t('meeting.mark') }}</button>
        </div>
        <NotesPane />
      </section>
      <section class="mm-transcript">
        <TranscriptStream />
      </section>
    </div>

    <!-- 状态行 -->
    <footer class="mm-status" :title="meeting.dir ?? ''">
      <span>{{ tf('meeting.sbChunks', meeting.chunksTotal) }}</span>
      <span>{{ tf('meeting.sbChars', transcriptChars) }}</span>
      <span v-if="meeting.lastError !== null" class="mm-error">
        {{ tf('meeting.sbError', meeting.lastError) }}
      </span>
    </footer>
  </div>
</template>

<style scoped>
.meeting-mode {
  position: absolute;
  inset: 0;
  z-index: 30;
  background: var(--surface);
  display: flex;
  flex-direction: column;
  min-height: 0;
}
.mm-topbar {
  border-bottom: 1px solid var(--border);
  padding: 6px 12px;
  display: flex;
  flex-direction: column;
  gap: 6px;
  flex-shrink: 0;
  background: var(--chrome);
}
.mm-row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 30px;
  flex-wrap: wrap;
}
.mm-meta {
  padding-left: 2px;
}
.mm-input {
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--surface);
  color: var(--text);
  padding: 3px 8px;
  font-size: var(--fs-m);
  min-width: 120px;
}
.mm-input:focus {
  outline: 1px solid var(--accent);
}
.mm-title {
  min-width: 220px;
  flex: 0 1 280px;
  font-weight: 600;
}
.mm-participants {
  flex: 1;
  min-width: 200px;
}
.mm-label {
  color: var(--text2);
  font-size: var(--fs-s);
  white-space: nowrap;
}
.mm-flex {
  flex: 1;
}
.mm-phase {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text2);
  font-size: var(--fs-s);
  white-space: nowrap;
}
.mm-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--text2);
  flex-shrink: 0;
}
.mm-dot.rec {
  background: #d5474a;
  animation: mm-blink 1.2s ease-in-out infinite;
}
.mm-dot.live {
  background: #d5883a;
}
.mm-dot.paused {
  background: #c9b13c;
}
.mm-dot.stopping {
  background: #7a7ad0;
}
.mm-dot.done {
  background: #4f9d58;
}
.mm-dot.cancelled {
  background: var(--text2);
}
@keyframes mm-blink {
  0%, 100% { opacity: 1; }
  50% { opacity: 0.35; }
}
.mm-timer {
  font-size: 18px;
  font-variant-numeric: tabular-nums;
  color: var(--text);
  min-width: 64px;
  text-align: center;
}
.mm-meta-toggle {
  margin-left: auto;
  font-size: var(--fs-s);
}
.mm-body {
  flex: 1;
  min-height: 0;
  display: flex;
}
.mm-notes {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
}
.mm-pane-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 6px 12px;
  border-bottom: 1px solid var(--border);
  color: var(--text);
  font-size: var(--fs-m);
  flex-shrink: 0;
}
.mm-transcript {
  flex: 1;
  min-width: 0;
  border-left: 1px solid var(--border);
}
.mm-status {
  border-top: 1px solid var(--border);
  padding: 3px 12px;
  display: flex;
  gap: 16px;
  color: var(--text2);
  font-size: var(--fs-s);
  flex-shrink: 0;
  background: var(--chrome);
}
.mm-error {
  color: #c46a6a;
}
</style>
