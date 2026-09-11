<script setup lang="ts">
/** 会议模式首页（M4 后迭代，用户需求重排）：会议历史列表 + 新建会议表单。
 * 列表全阶段（进行中/已暂停/收尾中可继续；已结束可查看纪要/回放；未完结可归档）。
 * 新建表单：项目 / 会议主题 / 参会人（chips 添加模式 + 历史人员下拉可选）。 */

import { computed, ref } from 'vue'
import { useMeeting } from '../meeting/store'
import { useSettings } from '../stores/settings'
import { t, tf } from '../i18n'
import { confirmBox } from '../msgbox'

const emit = defineEmits<{ close: [] }>()
const meeting = useMeeting()

const formOpen = ref(false)

/** 列表时间显示（开始时间；未结束加「~」） */
function timeText(unix: number, ended: number | null): string {
  const d = new Date(unix * 1000)
  const p = (n: number): string => String(n).padStart(2, '0')
  const start = `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`
  if (ended === null) return `${start} ~`
  const e = new Date(ended * 1000)
  return `${start} ~ ${p(e.getHours())}:${p(e.getMinutes())}`
}

/** 时长文本（分/小时） */
function durationText(unix: number, ended: number | null): string {
  if (ended === null || ended <= unix) return ''
  const mins = Math.max(1, Math.round((ended - unix) / 60))
  return mins >= 60 ? `${Math.floor(mins / 60)}时${mins % 60}分` : `${mins}分`
}

function titleOf(id: string, title: string, project: string): string {
  if (title !== '') return title
  return project !== '' ? `${project}会议` : id
}

/** 行动作：未完结 → 继续（=meetingOpen 重转）；已结束 → 查看 */
const actionText = computed(() => (phase: string): string =>
  ['recording', 'paused', 'stopping'].includes(phase) ? t('meeting.homeResume') : t('meeting.homeView'),
)

async function openRow(id: string): Promise<void> {
  await meeting.openMeeting(id)
}

async function archiveRow(id: string): Promise<void> {
  const ok = await confirmBox(t('meeting.recoveryArchiveConfirm'), { kind: 'warn', danger: true })
  if (!ok) return
  meeting.archive(id)
}

/** 参会人历史下拉（settings 沉淀；排除已在表单中的） */
const settings = useSettings()
const historyOptions = computed(() =>
  settings.meeting.participantHistory.filter((h) => !meeting.participants.some((p) => p.name === h)),
)

function onParticipantInputKeydown(e: KeyboardEvent): void {
  if (e.key === 'Enter') {
    e.preventDefault()
    meeting.commitParticipantInput()
  }
}

function newMeeting(): void {
  formOpen.value = true
}

function submitNew(): void {
  if (meeting.title.trim() === '') return
  meeting.newMeeting()
}

function close(): void {
  emit('close')
}
</script>

<template>
  <div class="meeting-home">
    <header class="mh-head">
      <span class="mh-title">{{ t('meeting.homeTitle') }}</span>
      <span class="mh-flex"></span>
      <span v-if="meeting.lastError !== null" class="mh-error">{{ meeting.lastError }}</span>
      <button type="button" class="btn" @click="meeting.refreshHistory()">{{ t('meeting.homeRefresh') }}</button>
      <button type="button" class="btn primary" @click="newMeeting">{{ t('meeting.homeNew') }}</button>
      <button type="button" class="btn" @click="close">{{ t('meeting.homeExit') }}</button>
    </header>

    <!-- 新建会议表单（项目/主题/参会人 chips） -->
    <section v-if="formOpen" class="mh-form">
      <div class="mh-form-row">
        <label>{{ t('meeting.project') }}</label>
        <input v-model="meeting.project" class="mh-input" type="text" :placeholder="t('meeting.projectPlaceholder')" />
        <label>{{ t('meeting.title') }}</label>
        <input
          v-model="meeting.title"
          class="mh-input mh-form-title"
          type="text"
          :placeholder="t('meeting.titlePlaceholder')"
          @keydown.enter="submitNew"
        />
      </div>
      <div class="mh-form-row">
        <label>{{ t('meeting.participants') }}</label>
        <input
          v-model="meeting.participantInput"
          class="mh-input"
          type="text"
          list="participant-history"
          :placeholder="t('meeting.participantInputHint')"
          @keydown="onParticipantInputKeydown"
          @blur="meeting.commitParticipantInput()"
        />
        <datalist id="participant-history">
          <option v-for="h in historyOptions" :key="h" :value="h" />
        </datalist>
        <button type="button" class="btn" @click="meeting.commitParticipantInput()">{{ t('meeting.participantAdd') }}</button>
        <span class="mh-chips">
          <span v-for="p in meeting.participants" :key="p.name" class="mh-chip">
            {{ p.name }}
            <button type="button" class="mh-chip-x" :title="t('meeting.participantRemove')" @click="meeting.removeParticipant(p.name)">×</button>
          </span>
        </span>
      </div>
      <div class="mh-form-row">
        <span class="mh-hint">{{ t('meeting.formHint') }}</span>
        <span class="mh-flex"></span>
        <button type="button" class="btn" @click="formOpen = false">{{ t('common.cancel') }}</button>
        <button type="button" class="btn primary" :disabled="meeting.title.trim() === ''" @click="submitNew">
          {{ t('meeting.homeStart') }}
        </button>
      </div>
    </section>

    <!-- 历史列表 -->
    <div class="mh-list">
      <div v-if="meeting.history.length === 0" class="mh-empty">
        <p>{{ t('meeting.homeEmpty') }}</p>
        <p class="mh-empty-hint">{{ t('meeting.homeEmptyHint') }}</p>
      </div>
      <div v-for="s in meeting.history" :key="s.dir" class="mh-row" :title="s.dir">
        <span class="mh-phase" :class="s.phase">{{ t(`meeting.phase.${s.phase}`) }}</span>
        <span class="mh-name">{{ titleOf(s.id, s.title, s.project) }}</span>
        <span class="mh-meta">{{ s.project }}</span>
        <span class="mh-meta">{{ timeText(s.startedUnix, s.endedUnix) }}</span>
        <span class="mh-meta">{{ durationText(s.startedUnix, s.endedUnix) }}</span>
        <span v-if="s.hasMinutes" class="mh-badge">{{ t('meeting.homeHasMinutes') }}</span>
        <span v-if="s.chunksTotal > 0" class="mh-badge">{{ tf('meeting.homeChunks', s.chunksTotal) }}</span>
        <span class="mh-flex"></span>
        <button type="button" class="btn primary" @click="openRow(s.id)">{{ actionText(s.phase) }}</button>
        <button
          v-if="['recording', 'paused', 'stopping'].includes(s.phase)"
          type="button"
          class="btn"
          @click="archiveRow(s.id)"
        >{{ t('meeting.recoveryArchive') }}</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.meeting-home {
  position: absolute;
  inset: 0;
  z-index: 30;
  background: var(--surface);
  display: flex;
  flex-direction: column;
  min-height: 0;
}
.mh-head {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 14px;
  border-bottom: 1px solid var(--border);
  background: var(--chrome);
  flex-shrink: 0;
}
.mh-title {
  font-size: 16px;
  font-weight: 600;
  color: var(--text);
}
.mh-flex { flex: 1; }
.mh-error { color: #c46a6a; font-size: var(--fs-s); }
.mh-form {
  border-bottom: 1px solid var(--border);
  padding: 10px 14px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  background: var(--chrome);
  flex-shrink: 0;
}
.mh-form-row {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.mh-form-row label { color: var(--text2); font-size: var(--fs-s); white-space: nowrap; }
.mh-form-title { flex: 0 1 280px; min-width: 200px; }
.mh-input {
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--surface);
  color: var(--text);
  padding: 3px 8px;
  font-size: var(--fs-m);
  min-width: 120px;
}
.mh-input:focus { outline: 1px solid var(--accent); }
.mh-chips { display: flex; gap: 6px; flex-wrap: wrap; }
.mh-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  background: var(--hover2);
  border-radius: 999px;
  padding: 1px 10px;
  font-size: var(--fs-s);
  color: var(--text);
}
.mh-chip-x {
  border: none;
  background: transparent;
  color: var(--text2);
  cursor: pointer;
  font-size: var(--fs-m);
  padding: 0;
}
.mh-chip-x:hover { color: #c46a6a; }
.mh-hint { color: var(--text2); font-size: var(--fs-s); }
.mh-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 8px 14px;
}
.mh-empty {
  height: 100%;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  color: var(--text2);
}
.mh-empty-hint { font-size: var(--fs-s); opacity: 0.8; }
.mh-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 7px 10px;
  border-radius: 6px;
  margin-bottom: 2px;
}
.mh-row:hover { background: var(--hover); }
.mh-phase {
  font-size: var(--fs-s);
  padding: 0 8px;
  border-radius: 999px;
  color: #fff;
  white-space: nowrap;
}
.mh-phase.recording { background: #d5474a; }
.mh-phase.paused { background: #c9b13c; }
.mh-phase.stopping { background: #7a7ad0; }
.mh-phase.done { background: #4f9d58; }
.mh-phase.cancelled { background: #888; }
.mh-name { color: var(--text); font-weight: 600; max-width: 320px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mh-meta { color: var(--text2); font-size: var(--fs-s); white-space: nowrap; }
.mh-badge {
  color: var(--text2);
  font-size: var(--fs-s);
  border: 1px solid var(--border);
  border-radius: 4px;
  padding: 0 6px;
  white-space: nowrap;
}
</style>
