<script setup lang="ts">
import { computed, ref } from 'vue'
import MeetingCreateDialog from './MeetingCreateDialog.vue'
import { groupMeetingsByProject, useMeeting } from '../meeting/store'
import { t, tf } from '../i18n'
import { confirmBox } from '../msgbox'

const emit = defineEmits<{ close: [] }>()
const meeting = useMeeting()
const collapsed = ref(new Set<string>())
const groups = computed(() => groupMeetingsByProject(meeting.history))

function timeText(phase: string, unix: number, ended: number | null): string {
  // 草稿未开始计时：显示「尚未开始」而非建会时刻区间
  if (phase === 'draft' || unix <= 0) return t('meeting.notStarted')
  const d = new Date(unix * 1000)
  const p = (n: number): string => String(n).padStart(2, '0')
  const start = `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`
  if (ended === null) return `${start} ~`
  const e = new Date(ended * 1000)
  return `${start} ~ ${p(e.getHours())}:${p(e.getMinutes())}`
}
function durationText(unix: number, ended: number | null): string {
  if (ended === null || ended <= unix) return ''
  const mins = Math.max(1, Math.round((ended - unix) / 60))
  return mins >= 60
    ? `${tf('meeting.durationH', Math.floor(mins / 60))} ${tf('meeting.durationM', mins % 60)}`
    : tf('meeting.durationM', mins)
}
function titleOf(id: string, title: string, project: string): string {
  return title || (project ? `${project} ${t('meeting.meetingNoun')}` : id)
}
function toggleProject(project: string): void {
  const next = new Set(collapsed.value)
  if (next.has(project)) next.delete(project); else next.add(project)
  collapsed.value = next
}
function actionText(phase: string): string {
  if (phase === 'draft') return t('meeting.homeStart')
  return ['recording', 'paused', 'stopping'].includes(phase) ? t('meeting.homeResume') : t('meeting.homeView')
}
async function archiveRow(id: string): Promise<void> {
  if (await confirmBox(t('meeting.recoveryArchiveConfirm'), { kind: 'warn', danger: true })) meeting.archive(id)
}
</script>

<template>
  <div class="meeting-home">
    <header class="mh-head"><span class="mh-title">{{ t('meeting.homeTitle') }}</span><span class="mh-flex"></span><span v-if="meeting.lastError" class="mh-error">{{ meeting.lastError }}</span><button class="btn" type="button" @click="meeting.refreshHistory()">{{ t('meeting.homeRefresh') }}</button><button class="btn primary" type="button" @click="meeting.openCreateDialog()">{{ t('meeting.homeNew') }}</button><button class="btn" type="button" @click="emit('close')">{{ t('meeting.homeExit') }}</button></header>
    <div class="mh-list">
      <div v-if="groups.length === 0" class="mh-empty"><p>{{ t('meeting.homeEmpty') }}</p><p class="mh-empty-hint">{{ t('meeting.homeEmptyHint') }}</p></div>
      <section v-for="group in groups" :key="group.project" class="mh-project">
        <button class="mh-project-head" type="button" @click="toggleProject(group.project)"><span>{{ collapsed.has(group.project) ? '▸' : '▾' }}</span><strong>{{ group.project || t('meeting.defaultProject') }}</strong><span class="mh-count">{{ tf('meeting.projectCount', group.meetings.length) }}</span><span v-if="group.meetings.some((item) => item.phase === 'draft')" class="mh-badge">{{ t('meeting.hasDraft') }}</span><span v-if="group.meetings.some((item) => ['recording','paused','stopping'].includes(item.phase))" class="mh-badge active">{{ t('meeting.hasActive') }}</span></button>
        <div v-if="!collapsed.has(group.project)" class="mh-project-items">
          <div v-for="s in group.meetings" :key="s.id" class="mh-row" :title="s.dir">
            <span class="mh-phase" :class="s.phase">{{ t(`meeting.phase.${s.phase}`) }}</span><span class="mh-name">{{ titleOf(s.id,s.title,s.project) }}</span><span class="mh-meta">{{ timeText(s.phase,s.startedUnix,s.endedUnix) }}</span><span class="mh-meta">{{ durationText(s.startedUnix,s.endedUnix) }}</span><span v-if="s.hasMinutes" class="mh-badge">{{ t('meeting.homeHasMinutes') }}</span><span v-if="s.recordings?.length || s.chunksTotal" class="mh-badge">{{ tf('meeting.homeChunks', s.recordings?.length || s.chunksTotal) }}</span><span class="mh-flex"></span><button class="btn primary" type="button" @click="meeting.openMeeting(s.id)">{{ actionText(s.phase) }}</button><button v-if="['recording','paused','stopping'].includes(s.phase)" class="btn" type="button" @click="archiveRow(s.id)">{{ t('meeting.recoveryArchive') }}</button>
          </div>
        </div>
      </section>
    </div>
    <MeetingCreateDialog v-if="meeting.createDialogOpen" />
  </div>
</template>

<style scoped>
.meeting-home{position:absolute;inset:0;z-index:30;background:var(--surface);display:flex;flex-direction:column;min-height:0}.mh-head{display:flex;align-items:center;gap:10px;padding:8px 14px;border-bottom:1px solid var(--border);background:var(--chrome);flex-shrink:0}.mh-title{font-size:16px;font-weight:600;color:var(--text)}.mh-flex{flex:1}.mh-error{color:#c46a6a;font-size:var(--fs-s)}.mh-list{flex:1;min-height:0;overflow:auto;padding:10px 14px}.mh-empty{height:100%;display:grid;place-content:center;text-align:center;color:var(--text2)}.mh-empty-hint{font-size:var(--fs-s)}.mh-project{border:1px solid var(--border);border-radius:7px;margin-bottom:8px;overflow:hidden}.mh-project-head{width:100%;display:flex;align-items:center;gap:8px;padding:8px 11px;border:0;background:var(--chrome);color:var(--text);cursor:pointer;text-align:left}.mh-project-head:hover{background:var(--hover)}.mh-count,.mh-meta{color:var(--text2);font-size:var(--fs-s)}.mh-project-items{border-top:1px solid var(--border)}.mh-row{display:flex;align-items:center;gap:10px;padding:7px 10px 7px 30px}.mh-row:hover{background:var(--hover)}.mh-phase,.mh-badge{font-size:var(--fs-s);padding:1px 7px;border-radius:999px;white-space:nowrap}.mh-phase{color:#fff}.mh-phase.draft{background:#6c7a89}.mh-phase.recording{background:#d5474a}.mh-phase.paused{background:#c9b13c}.mh-phase.stopping{background:#7a7ad0}.mh-phase.done{background:#4f9d58}.mh-phase.cancelled{background:#888}.mh-name{color:var(--text);font-weight:600;max-width:320px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}.mh-badge{border:1px solid var(--border);color:var(--text2)}.mh-badge.active{color:#c46a6a}
</style>
