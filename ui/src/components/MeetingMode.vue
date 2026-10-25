<script setup lang="ts">
/** 会议纪要工作台（M1 起，M4 后迭代重排用户需求）。
 * 双视图：store.view = list（MeetingHome 首页）/ workbench（本组件主体）。
 * 布局约束（本平台原生渲染器）：flex/block only——媒体查询与关键帧动画会被
 * 丢弃，窄窗改由 flex 收缩；不使用网格列模板。 */
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import NotesPane from '../meeting/NotesPane.vue'
import TranscriptStream from '../meeting/TranscriptStream.vue'
import MeetingSettingsDialog from '../meeting/MeetingSettingsDialog.vue'
import MeetingHome from './MeetingHome.vue'
import { participantTooltip, useMeeting } from '../meeting/store'
import { renderMinutesMarkdown } from '../meeting/markdown'
import type { Participant } from '../bridge/protocol'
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

/** 转写累计字数 */
const transcriptChars = computed(() =>
  meeting.transcripts.reduce((n, seg) => n + seg.text.length, 0),
)

/* ---- 麦克风音量柱（P7-M6 准流式反馈）：audioLevel 事件驱动，录音中呼吸起舞 ---- */
const levelBars = computed(() => {
  const active = meeting.phase === 'recording' && meeting.recordOn
  const base = active ? 0.12 + meeting.level * 0.88 : 0.1
  return [0.45, 0.75, 1, 0.75, 0.45].map((k) => Math.max(active ? 0.15 : 0.1, Math.min(1, base * k)))
})

/* ---- 引擎状态胶囊（工作台直达，不再埋在设置面板） ---- */
const settingsOpen = ref(false)
const engineText = computed(() => {
  const engine = meeting.localEngine
  if (engine === null) return t('st.localAsrStatus')
  if (engine.running) return t('st.localAsrRunning')
  if (engine.bundled) return t('st.localAsrBundled')
  return t('st.localAsrMissing')
})

/** 转写作业在途（进度条/取消按钮显示判定）：终态后保留到下一次作业开始 */
const transcribeActive = computed(() => {
  const job = meeting.transcribeJob
  if (job === null) return false
  return ['importing', 'validating', 'loading', 'transcribing', 'cancelling'].includes(job.stage)
})

/** 转写进度文本：X/Y 片（含失败/静音计数）；无总数 = 阶段名 */
const transcribeText = computed(() => {
  const job = meeting.transcribeJob
  if (job === null) return ''
  const stageText = t(`meeting.asrStage.${job.stage}`)
  if (job.total > 0) {
    return `${stageText} ${job.processed}/${job.total}` +
      (job.failed > 0 ? ` · ${tf('meeting.asrFailedN', job.failed)}` : '') +
      (job.noSpeech > 0 ? ` · ${tf('meeting.asrNoSpeechN', job.noSpeech)}` : '')
  }
  return stageText
})

/** 纪要 Markdown 结构化渲染（先转义再转换，安全渲染器） */
const renderedMinutes = computed(() =>
  meeting.summaryResult === null ? '' : renderMinutesMarkdown(meeting.summaryResult.markdown),
)

const metaExpanded = ref(false)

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

/* ---- 参会人添加模式 ---- */

function onParticipantKeydown(e: KeyboardEvent): void {
  if (e.key === 'Enter') {
    e.preventDefault()
    meeting.commitParticipantInput()
    meeting.saveParticipants()
  }
}

/* ---- 参会人内联编辑（本地草稿副本；四字段 blur/change 统一经
 * updateParticipant 校验写回 store，拒绝（空名/重名）即回滚显示，
 * 不允许 v-model 直改 store） ---- */
const profileDrafts = ref<Participant[]>([])
watch(
  () => meeting.participants,
  (list) => { profileDrafts.value = list.map((p) => ({ ...p })) },
  { immediate: true, deep: true },
)

/** 提交第 index 行草稿：校验失败时以 store 权威值回滚该行显示 */
function commitProfile(index: number): void {
  const draft = profileDrafts.value[index]
  if (draft === undefined) return
  if (!meeting.updateParticipant(index, draft)) {
    profileDrafts.value[index] = { ...meeting.participants[index] }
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
        <!-- 行1：导航 + 标题 | 相位计时胶囊（签名元素：状态灯+相位+计时聚合） -->
        <div class="mm-primary">
          <button type="button" class="mm-back" @click="backToList">← {{ t('meeting.backToList') }}</button>
          <input
            v-model="meeting.title"
            class="mm-title"
            type="text"
            :placeholder="t('meeting.titlePlaceholder')"
            :title="t('meeting.titleRenameHint')"
          />
          <span class="mm-capsule" :class="phaseClass" :title="phaseText">
            <i class="mm-dot"></i>
            <span
              v-if="meeting.phase === 'recording'"
              class="mm-vu"
              :title="t('meeting.micLevel')"
            ><i
              v-for="(h, i) in levelBars"
              :key="i"
              :style="{ height: `${Math.round(h * 14) + 2}px` }"
            ></i></span>
            <span class="mm-phase-text">{{ phaseText }}</span>
            <span class="mm-timer">{{ meeting.elapsedText }}</span>
          </span>
        </div>

        <!-- 行2：控制组聚簇（录音组 | 纪要 | 取消），换行按组断行 -->
        <div class="mm-controls">
          <span class="mm-group">
            <button
              v-if="meeting.phase === 'draft'"
              type="button"
              class="mm-btn primary"
              @click="meeting.startDraft()"
            >{{ t('meeting.homeStart') }}</button>
            <button
              type="button"
              class="mm-btn"
              :disabled="!meeting.isActive"
              @click="toggleRecord"
            >{{ meeting.recordOn ? t('meeting.recordStop') : t('meeting.recordStart') }}</button>
            <button
              v-if="meeting.phase === 'recording'"
              type="button"
              class="mm-btn"
              @click="meeting.pauseMeeting()"
            >{{ t('meeting.pause') }}</button>
            <button
              v-else-if="meeting.phase === 'paused'"
              type="button"
              class="mm-btn"
              @click="meeting.resumeMeeting()"
            >{{ t('meeting.resume') }}</button>
            <button
              type="button"
              class="mm-btn"
              :disabled="meeting.phase !== 'recording' && meeting.phase !== 'paused'"
              @click="meeting.stopMeeting()"
            >{{ t('meeting.stop') }}</button>
          </span>
          <span class="mm-sep"></span>
          <span class="mm-group">
            <button
              type="button"
              class="mm-btn"
              :title="meeting.hasPendingEdits ? t('meeting.summaryPendingHint') : t('meeting.summaryHint')"
              :disabled="meeting.summaryBusy || meeting.meetingId === null || meeting.hasPendingEdits"
              @click="generateSummary"
            >{{ meeting.summaryBusy ? t('meeting.summarizing') : t('meeting.summary') }}</button>
            <button
              type="button"
              class="mm-btn"
              :disabled="!meeting.isActive"
              @click="doCancel"
            >{{ t('meeting.cancel') }}</button>
          </span>
          <button
            type="button"
            class="mm-meta-toggle"
            :title="t('meeting.metaToggle')"
            @click="metaExpanded = !metaExpanded"
          >{{ metaExpanded ? '▾' : '▸' }} {{ t('meeting.meta') }}</button>
        </div>

        <!-- 行3（可折叠）：项目 / 参会人 / 资料 -->
        <div v-if="metaExpanded" class="mm-meta">
          <div class="mm-field">
            <span class="mm-label">{{ t('meeting.project') }}</span>
            <input
              v-model="meeting.project"
              class="mm-input"
              type="text"
              :placeholder="t('meeting.projectPlaceholder')"
              :disabled="meeting.meetingId !== null"
              :title="t('meeting.projectFixedHint')"
            />
          </div>
          <div class="mm-field">
            <span class="mm-label">{{ t('meeting.participants') }}</span>
            <input
              v-model="meeting.participantInput"
              class="mm-input"
              type="text"
              :placeholder="t('meeting.participantInputHint')"
              @keydown="onParticipantKeydown"
            />
          </div>
          <button type="button" class="mm-btn" @click="meeting.commitParticipantInput(); meeting.saveParticipants()">{{ t('meeting.participantAdd') }}</button>
          <span class="mm-chips">
            <span v-for="p in meeting.participants" :key="p.name" class="mm-chip" :title="participantTooltip(p)">
              {{ p.name }}
              <button type="button" class="mm-chip-x" :title="t('meeting.participantRemove')" @click="meeting.removeParticipant(p.name); meeting.saveParticipants()">×</button>
            </span>
          </span>
          <button v-if="meeting.meetingId !== null" type="button" class="mm-btn" @click="meeting.saveParticipants()">{{ t('meeting.saveParticipants') }}</button>
          <span class="mm-history">
            <input v-model="meeting.participantSearch" class="mm-input" :placeholder="t('meeting.participantSearch')" />
            <span v-if="meeting.participantSearch.trim() !== ''" class="mm-history-menu">
              <button v-for="p in meeting.participantHistory" :key="p.name" type="button" :title="participantTooltip(p)" @click="meeting.addParticipantProfile(p); meeting.saveParticipants()">
                <strong>{{ p.name }}</strong><small>{{ [p.organization, p.title, p.contact].filter(Boolean).join(' · ') }}</small>
              </button>
            </span>
          </span>
          <span v-for="(_, index) in meeting.participants" :key="`profile-${index}`" class="mm-profile">
            <input v-model="profileDrafts[index].name" class="mm-input" :placeholder="t('meeting.participantName')" @change="commitProfile(index)" />
            <input v-model="profileDrafts[index].organization" class="mm-input" :placeholder="t('meeting.participantOrganization')" @change="commitProfile(index)" />
            <input v-model="profileDrafts[index].title" class="mm-input" :placeholder="t('meeting.participantTitle')" @change="commitProfile(index)" />
            <input v-model="profileDrafts[index].contact" class="mm-input" :placeholder="t('meeting.participantContact')" @change="commitProfile(index)" />
          </span>
        </div>
      </header>

      <!-- 双栏：手工记录 | 转写流（含回放）。窄窗由 flex-wrap 上下堆叠 -->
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
              class="mm-btn"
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
                <button type="button" class="mm-btn" @click="generateSummary">{{ t('meeting.retry') }}</button>
              </div>
              <div v-if="meeting.summaryResult !== null" class="mm-result-body">
                <!-- 安全 Markdown 渲染（先全文转义再转换，见 meeting/markdown.ts） -->
                <div class="mm-result-md" v-html="renderedMinutes"></div>
                <div class="mm-result-foot" :title="meeting.summaryResult.path ?? ''">
                  <span class="mm-result-path">{{ meeting.summaryResult.path }}</span>
                  <button
                    v-if="meeting.summaryResult.path !== null"
                    type="button"
                    class="mm-btn"
                    @click="meeting.requestReveal('minutes.md')"
                  >{{ t('meeting.revealDir') }}</button>
                  <button
                    type="button"
                    class="mm-btn"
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
        <span
          class="mm-engine"
          :class="{ ok: meeting.localEngine?.running, warn: meeting.localEngine !== null && !meeting.localEngine.running && !meeting.localEngine.bundled }"
          :title="meeting.localEngine?.missing ?? t('st.localAsrStatus')"
        >● {{ engineText }}</span>
        <span v-if="transcribeActive" class="mm-transcribing">
          {{ transcribeText }}
          <button type="button" class="mm-btn" @click="meeting.cancelTranscription()">{{ t('meeting.cancelTranscribe') }}</button>
        </span>
        <span v-else-if="meeting.transcribeJob !== null && meeting.transcribeJob.error !== null" class="mm-error">
          {{ meeting.transcribeJob.error }}
        </span>
        <span class="mm-spacer"></span>
        <button type="button" class="mm-btn" @click="settingsOpen = true">⚙ {{ t('ms.title') }}</button>
        <span v-if="meeting.lastError !== null" class="mm-error">
          {{ tf('meeting.sbError', meeting.lastError) }}
        </span>
      </footer>
      <MeetingSettingsDialog v-if="settingsOpen" @close="settingsOpen = false" />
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
  /* 整层兜底：滚动全部发生在内部面板（笔记/转写/列表），杜绝页面级横向滚动 */
  overflow: hidden;
}
.mm-topbar {
  border-bottom: 1px solid var(--border);
  padding: 10px 16px 8px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  flex-shrink: 0;
  background: var(--chrome);
}
.mm-primary {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 32px;
  flex-wrap: wrap;
  min-width: 0;
}
.mm-back {
  min-height: 28px;
  padding: 0 10px;
  border: 1px solid var(--border);
  border-radius: 7px;
  background: var(--surface);
  color: var(--text2);
  font-size: var(--fs-m);
  cursor: pointer;
  flex-shrink: 0;
}
.mm-back:hover { background: var(--hover2); color: var(--text); }
.mm-title {
  flex: 1 1 220px;
  min-width: 120px;
  min-height: 32px;
  padding: 0 10px;
  border: 1px solid transparent;
  border-radius: 8px;
  background: transparent;
  color: var(--text);
  font-size: calc(var(--ui-font-size) + 2px);
  font-weight: 600;
}
.mm-title:hover { border-color: var(--border); }
.mm-title:focus { background: var(--surface); border-color: var(--border); }

.mm-controls {
  display: flex;
  align-items: center;
  gap: var(--mm-group-gap);
  flex-wrap: wrap;
  min-height: 28px;
}
.mm-group { display: inline-flex; align-items: center; gap: 6px; }
.mm-sep { width: 1px; height: 18px; background: var(--border); flex-shrink: 0; }
.mm-btn {
  min-height: 28px;
  padding: 0 12px;
  border: 1px solid var(--border);
  border-radius: 7px;
  background: var(--surface);
  color: var(--text);
  font-size: var(--fs-m);
  cursor: pointer;
}
.mm-btn:hover:not(:disabled) { background: var(--hover2); }
.mm-btn:disabled { color: var(--text2); cursor: default; }
.mm-btn.primary { background: var(--accent); border-color: var(--accent); color: var(--accent-fg); }
.mm-btn.primary:hover:not(:disabled) { background: var(--accent-hover); }
.mm-btn.primary:disabled { opacity: 0.45; }
.mm-meta-toggle {
  margin-left: auto;
  min-height: 26px;
  padding: 0 10px;
  border: 1px solid transparent;
  border-radius: 7px;
  background: transparent;
  color: var(--text2);
  font-size: var(--fs-s);
  cursor: pointer;
}
.mm-meta-toggle:hover { background: var(--hover2); color: var(--text); }

.mm-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 12px;
  padding: 10px 12px;
  border: 1px solid var(--border);
  border-radius: 10px;
  background: var(--surface);
  min-width: 0;
}
.mm-field { display: flex; flex-direction: column; gap: 4px; flex: 1 1 200px; min-width: 0; }
.mm-label { color: var(--text2); font-size: var(--fs-s); white-space: nowrap; }
.mm-input {
  min-height: 28px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface);
  color: var(--text);
  padding: 0 9px;
  font-size: var(--fs-m);
  min-width: 0;
}
.mm-input:disabled { background: var(--hover2); color: var(--text2); }
.mm-chips { display: flex; gap: 6px; flex-wrap: wrap; min-width: 0; }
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
/* 参会人资料行：弹性换行（宽 4 列 → 窄 1 列），任意窗宽无横滚 */
.mm-profile {
  width: 100%;
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}
.mm-profile .mm-input { flex: 1 1 150px; }
.mm-history { position: relative; }
.mm-history-menu { position: absolute; z-index: 5; top: 100%; left: 0; width: min(320px, 80vw); max-height: 150px; overflow: auto; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); box-shadow: var(--shadow-modal, 0 8px 20px rgba(0,0,0,.18)); }
.mm-history-menu button { width: 100%; display: flex; gap: 8px; border: 0; border-bottom: 1px solid var(--border); padding: 7px 10px; background: transparent; color: var(--text); text-align: left; cursor: pointer; }
.mm-history-menu button:hover { background: var(--hover); }
.mm-history-menu small { color: var(--text2); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

.mm-body {
  flex: 1;
  min-height: 0;
  display: flex;
  overflow: hidden;
}
.mm-notes {
  flex: 1 1 0;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
.mm-pane-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 8px 16px;
  border-bottom: 1px solid var(--border);
  color: var(--text);
  font-size: var(--fs-m);
  flex-shrink: 0;
  gap: 8px;
  flex-wrap: wrap;
}
.mm-tabs { display: flex; gap: 4px; }
.mm-tab {
  border: none;
  background: transparent;
  color: var(--text2);
  font-size: var(--fs-m);
  padding: 4px 10px;
  border-radius: 6px;
  cursor: pointer;
}
.mm-tab:hover:not(:disabled) { background: var(--hover); }
.mm-tab.on { color: var(--text); background: var(--hover2); font-weight: 600; }
.mm-tab:disabled { color: var(--text2); opacity: 0.5; cursor: default; }
.mm-transcript {
  flex: 1 1 0;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  border-left: 1px solid var(--border);
  background: var(--surface);
}
.mm-status {
  border-top: 1px solid var(--border);
  padding: 5px 16px;
  display: flex;
  align-items: center;
  gap: 16px;
  color: var(--text2);
  font-size: var(--fs-s);
  flex-shrink: 0;
  background: var(--chrome);
  flex-wrap: wrap;
}
.mm-transcribing { display: inline-flex; align-items: center; gap: 6px; }
.mm-spacer { flex: 1; }
.mm-engine { font-size: var(--fs-s); color: var(--text2); white-space: nowrap; }
.mm-engine.ok { color: #4f9d58; }
.mm-engine.warn { color: #c9a13c; }
.mm-error { color: #c46a6a; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

/* 相位计时胶囊（签名元素）：状态灯+相位+计时聚合锚定行1右缘 */
.mm-capsule {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 4px 12px;
  border-radius: 999px;
  background: var(--hover);
  flex-shrink: 0;
  white-space: nowrap;
}
.mm-phase-text { color: var(--text2); font-size: var(--fs-s); }
.mm-dot {
  width: 8px;
  height: 8px;
  border-radius: 4px;
  background: var(--text2);
  flex-shrink: 0;
}
.mm-capsule.rec .mm-dot { background: #d5474a; }
.mm-capsule.live .mm-dot { background: #d5883a; }
.mm-capsule.paused .mm-dot { background: #c9b13c; }
.mm-capsule.stopping .mm-dot { background: #7a7ad0; }
.mm-capsule.done .mm-dot { background: #4f9d58; }
.mm-capsule.cancelled .mm-dot { background: var(--text2); }
.mm-timer {
  font-size: 17px;
  font-variant-numeric: tabular-nums;
  color: var(--text);
  min-width: 62px;
  text-align: center;
}
/* 麦克风音量柱：5 根细柱随 audioLevel 起伏（录音中可见） */
.mm-vu {
  display: inline-flex;
  align-items: flex-end;
  gap: 2px;
  height: 16px;
}
.mm-vu i {
  width: 3px;
  border-radius: 2px;
  background: #d5474a;
  display: inline-block;
}

.mm-result {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 12px 16px;
  gap: 10px;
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
  color: #e06c75;
  font-size: var(--fs-s);
  padding: 8px 10px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--chrome);
  flex-wrap: wrap;
}
.mm-result-body { display: flex; flex-direction: column; gap: 8px; min-height: 0; }
.mm-result-md {
  margin: 0;
  color: var(--text);
  font-size: var(--fs-m);
  line-height: 1.65;
}
.mm-result-md :deep(h1), .mm-result-md :deep(h2), .mm-result-md :deep(h3) {
  margin: 14px 0 8px;
  line-height: 1.3;
}
.mm-result-md :deep(h1) { font-size: 1.3em; }
.mm-result-md :deep(h2) { font-size: 1.15em; border-bottom: 1px solid var(--border); padding-bottom: 4px; }
.mm-result-md :deep(h3) { font-size: 1.05em; }
.mm-result-md :deep(p) { margin: 6px 0; }
.mm-result-md :deep(ul), .mm-result-md :deep(ol) { margin: 6px 0; padding-left: 22px; }
.mm-result-md :deep(blockquote) {
  margin: 8px 0;
  padding: 4px 12px;
  border-left: 3px solid var(--accent, #5b8dd6);
  background: var(--hover);
  border-radius: 0 5px 5px 0;
  color: var(--text2);
}
.mm-result-md :deep(table) { border-collapse: collapse; margin: 10px 0; width: 100%; }
.mm-result-md :deep(th), .mm-result-md :deep(td) {
  border: 1px solid var(--border);
  padding: 5px 10px;
  font-size: var(--fs-s);
  text-align: left;
}
.mm-result-md :deep(th) { background: var(--chrome); }
.mm-result-md :deep(hr) { border: 0; border-top: 1px solid var(--border); margin: 12px 0; }
.mm-result-md :deep(code) {
  background: var(--hover2);
  border-radius: 3px;
  padding: 1px 5px;
  font-family: inherit;
  font-size: 0.95em;
}
.mm-result-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding-top: 6px;
  border-top: 1px solid var(--border);
  flex-wrap: wrap;
}
.mm-result-path {
  color: var(--text2);
  font-size: var(--fs-s);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
  flex: 1 1 200px;
}
</style>
