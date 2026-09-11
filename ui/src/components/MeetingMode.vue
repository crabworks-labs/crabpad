<script setup lang="ts">
/** 会议模式工作台（M1 起，M4 后迭代重排用户需求）。
 * 双视图：store.view = list（MeetingHome 首页）/ workbench（本组件主体）。
 * 进入工作台 = 新建（entryNew → meetingStart 全字段表单值）或历史打开
 * （meetingOpen 全量快照）。主题输入即重命名会话目录（防抖）；结束后
 * 工作台保留可生成纪要/回放，返回列表落盘复位。计时秒针与 5s 状态兜底
 * 轮询在 App.vue 常驻，最小化期间照常运转。 */

import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import NotesPane from '../meeting/NotesPane.vue'
import TranscriptStream from '../meeting/TranscriptStream.vue'
import MeetingHome from './MeetingHome.vue'
import { useMeeting } from '../meeting/store'
import { t, tf } from '../i18n'
import { confirmBox } from '../msgbox'
import { useSettings } from '../stores/settings'

const emit = defineEmits<{ close: [] }>()

const meeting = useMeeting()
const settings = useSettings()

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

/** 转写累计字数 */
const transcriptChars = computed(() =>
  meeting.transcripts.reduce((n, seg) => n + seg.text.length, 0),
)

const metaExpanded = ref(true)

/** 主题 → 会话目录重命名（防抖 800ms；空标题不发） */
let renameTimer: number | undefined
watch(
  () => meeting.title,
  () => {
    if (meeting.meetingId === null) return
    if (renameTimer !== undefined) window.clearTimeout(renameTimer)
    renameTimer = window.setTimeout(() => {
      renameTimer = undefined
      meeting.renameByTitle()
    }, 800)
  },
)

/* ---- 参会人添加模式（chips + 历史 datalist） ---- */

const historyOptions = computed(() =>
  settings.meeting.participantHistory.filter((h) => !meeting.participants.some((p) => p.name === h)),
)

function onParticipantKeydown(e: KeyboardEvent): void {
  if (e.key === 'Enter') {
    e.preventDefault()
    meeting.commitParticipantInput()
  }
}

function toggleRecord(): void {
  meeting.toggleRecord()
}

/** 生成纪要（M3）：store 前置校验（在途/无会话/有编辑草稿不发） */
function generateSummary(): void {
  meeting.summarize()
}

/** 返回列表：活跃会话 = 确认后最小化（管线不中断）；已结束 = 落盘复位回列表 */
async function backToList(): Promise<void> {
  if (meeting.isActive) {
    const ok = await confirmBox(t('meeting.confirmExit'), {
      kind: 'info',
      confirmLabel: t('meeting.minimize'),
      cancelLabel: t('common.cancel'),
    })
    if (!ok) return
  }
  meeting.flushNotes()
  meeting.backToList()
  if (meeting.minimized) emit('close')
}

async function doCancel(): Promise<void> {
  const ok = await confirmBox(t('meeting.confirmCancel'), { kind: 'warn', danger: true })
  if (!ok) return
  meeting.flushNotes()
  meeting.cancelMeeting()
}

onMounted(() => {
  // 新建：表单值已在 MeetingHome 填进 store，这里才建会（「进入即建会」语义
  // 收敛到显式新建路径；历史打开/最小化返回不重复建会）
  if (meeting.entryNew && meeting.phase === 'idle' && meeting.meetingId === null) {
    meeting.startMeeting()
  }
  meeting.entryNew = false
  meeting.pollStatus()
})

onBeforeUnmount(() => {
  if (renameTimer !== undefined) {
    window.clearTimeout(renameTimer)
    renameTimer = undefined
  }
  // 兜底冲刷（正常退出路径已在 backToList flush；意外卸载防尾差丢失）
  meeting.flushNotes()
})
</script>

<template>
  <div class="meeting-mode">
    <!-- 首页：会议列表 + 新建 -->
    <MeetingHome v-if="meeting.view === 'list'" @close="emit('close')" />

    <!-- 工作台 -->
    <template v-else>
      <header class="mm-topbar">
        <div class="mm-row">
          <button type="button" class="btn" @click="backToList">{{ t('meeting.backToList') }}</button>
          <input
            v-model="meeting.title"
            class="mm-input mm-title"
            type="text"
            :placeholder="t('meeting.titlePlaceholder')"
            :title="t('meeting.titleRenameHint')"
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
            :disabled="meeting.summaryBusy || meeting.meetingId === null || meeting.hasPendingEdits"
            @click="generateSummary"
          >{{ meeting.summaryBusy ? t('meeting.summarizing') : t('meeting.summary') }}</button>
          <button
            type="button"
            class="btn"
            :disabled="!meeting.isActive"
            @click="doCancel"
          >{{ t('meeting.cancel') }}</button>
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
            :disabled="meeting.meetingId !== null"
            :title="t('meeting.projectFixedHint')"
          />
          <label class="mm-label">{{ t('meeting.participants') }}</label>
          <input
            v-model="meeting.participantInput"
            class="mm-input"
            type="text"
            list="participant-history-wb"
            :placeholder="t('meeting.participantInputHint')"
            @keydown="onParticipantKeydown"
            @blur="meeting.commitParticipantInput()"
          />
          <datalist id="participant-history-wb">
            <option v-for="h in historyOptions" :key="h" :value="h" />
          </datalist>
          <button type="button" class="btn" @click="meeting.commitParticipantInput()">{{ t('meeting.participantAdd') }}</button>
          <span class="mm-chips">
            <span v-for="p in meeting.participants" :key="p.name" class="mm-chip">
              {{ p.name }}
              <button type="button" class="mm-chip-x" :title="t('meeting.participantRemove')" @click="meeting.removeParticipant(p.name)">×</button>
            </span>
          </span>
        </div>
      </header>

      <!-- 双栏：手工记录（Monaco 第二实例） | 转写流（含回放） -->
      <div class="mm-body">
        <section class="mm-notes">
          <div class="mm-pane-head">
            <span class="mm-tabs">
              <button
                type="button"
                class="mm-tab"
                :class="{ on: meeting.summaryView === 'notes' }"
                @click="meeting.summaryView = 'notes'"
              >{{ t('meeting.notesTitle') }}</button>
              <button
                type="button"
                class="mm-tab"
                :class="{ on: meeting.summaryView === 'result' }"
                :disabled="meeting.summaryResult === null && !meeting.summaryBusy"
                @click="meeting.summaryView = 'result'"
              >{{ t('meeting.minutesTitle') }}</button>
            </span>
            <button
              v-if="meeting.summaryView === 'notes'"
              type="button"
              class="btn"
              :title="t('meeting.markHint')"
              :disabled="!meeting.isActive && meeting.phase !== 'done'"
              @click="meeting.markHighlight()"
            >{{ t('meeting.mark') }}</button>
          </div>
          <NotesPane v-show="meeting.summaryView === 'notes'" />
          <div v-if="meeting.summaryView === 'result'" class="mm-result">
            <div v-if="meeting.summaryBusy" class="mm-result-busy">{{ t('meeting.summarizing') }}</div>
            <template v-else>
              <div v-if="meeting.summaryError !== null" class="mm-result-error">
                <span>{{ tf('meeting.summaryFail', meeting.summaryError) }}</span>
                <button type="button" class="btn" @click="generateSummary">{{ t('meeting.retry') }}</button>
              </div>
              <div v-if="meeting.summaryResult !== null" class="mm-result-body">
                <pre class="mm-result-md">{{ meeting.summaryResult.markdown }}</pre>
                <div class="mm-result-foot" :title="meeting.summaryResult.path ?? ''">
                  <span class="mm-result-path">{{ meeting.summaryResult.path }}</span>
                  <button
                    v-if="meeting.summaryResult.path !== null"
                    type="button"
                    class="btn"
                    @click="meeting.requestReveal('minutes.md')"
                  >{{ t('meeting.revealDir') }}</button>
                  <button
                    type="button"
                    class="btn"
                    :disabled="meeting.summaryBusy || meeting.hasPendingEdits"
                    @click="generateSummary"
                  >{{ t('meeting.regenerate') }}</button>
                </div>
              </div>
            </template>
          </div>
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
    </template>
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
.mm-meta { padding-left: 2px; }
.mm-input {
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--surface);
  color: var(--text);
  padding: 3px 8px;
  font-size: var(--fs-m);
  min-width: 120px;
}
.mm-input:focus { outline: 1px solid var(--accent); }
.mm-input:disabled { opacity: 0.6; }
.mm-title { min-width: 220px; flex: 0 1 280px; font-weight: 600; }
.mm-label { color: var(--text2); font-size: var(--fs-s); white-space: nowrap; }
.mm-flex { flex: 1; }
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
.mm-dot.rec { background: #d5474a; animation: mm-blink 1.2s ease-in-out infinite; }
.mm-dot.live { background: #d5883a; }
.mm-dot.paused { background: #c9b13c; }
.mm-dot.stopping { background: #7a7ad0; }
.mm-dot.done { background: #4f9d58; }
.mm-dot.cancelled { background: var(--text2); }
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
.mm-meta-toggle { margin-left: auto; font-size: var(--fs-s); }
.mm-chips { display: flex; gap: 6px; flex-wrap: wrap; }
.mm-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  background: var(--hover2);
  border-radius: 999px;
  padding: 1px 10px;
  font-size: var(--fs-s);
  color: var(--text);
}
.mm-chip-x {
  border: none;
  background: transparent;
  color: var(--text2);
  cursor: pointer;
  font-size: var(--fs-m);
  padding: 0;
}
.mm-chip-x:hover { color: #c46a6a; }
.mm-body { flex: 1; min-height: 0; display: flex; }
.mm-notes { flex: 1; min-width: 0; display: flex; flex-direction: column; }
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
.mm-tabs { display: flex; gap: 4px; }
.mm-tab {
  border: none;
  background: transparent;
  color: var(--text2);
  font-size: var(--fs-m);
  padding: 3px 10px;
  border-radius: 4px;
  cursor: pointer;
}
.mm-tab:hover:not(:disabled) { background: var(--hover); }
.mm-tab.on { color: var(--text); background: var(--hover2); font-weight: 600; }
.mm-tab:disabled { color: var(--text2); opacity: 0.5; cursor: default; }
.mm-transcript { flex: 1; min-width: 0; border-left: 1px solid var(--border); }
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
.mm-error { color: #c46a6a; }
.mm-result {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 10px 14px;
  gap: 8px;
  overflow-y: auto;
}
.mm-result-busy {
  color: var(--text2);
  font-size: var(--fs-m);
  padding: 24px 0;
  text-align: center;
}
.mm-result-error {
  display: flex;
  align-items: center;
  gap: 10px;
  color: #c46a6a;
  font-size: var(--fs-s);
  padding: 8px 10px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--chrome);
}
.mm-result-body { display: flex; flex-direction: column; gap: 8px; min-height: 0; }
.mm-result-md {
  margin: 0;
  white-space: pre-wrap;
  word-break: break-word;
  color: var(--text);
  font-size: var(--fs-m);
  line-height: 1.6;
  font-family: inherit;
}
.mm-result-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding-top: 6px;
  border-top: 1px solid var(--border);
}
.mm-result-path {
  color: var(--text2);
  font-size: var(--fs-s);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
