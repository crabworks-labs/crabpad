<script setup lang="ts">
import { computed, ref } from 'vue'
import MeetingCreateDialog from './MeetingCreateDialog.vue'
import ParticipantManagerDialog from './ParticipantManagerDialog.vue'
import MeetingSettingsDialog from '../meeting/MeetingSettingsDialog.vue'
import { formatMMSS, groupMeetingsByProject, useMeeting } from '../meeting/store'
import type { MeetingSearchItem } from '../bridge/protocol'
import { t, tf } from '../i18n'
import { confirmBox } from '../msgbox'

const emit = defineEmits<{ close: [] }>()
const meeting = useMeeting()
const settingsOpen = ref(false)
/** 独立参会人管理弹窗（档案库分单位管理） */
const participantsOpen = ref(false)
const collapsed = ref(new Set<string>())
const groups = computed(() => groupMeetingsByProject(meeting.history))
/** 搜索输入框（Enter/按钮触发 store.searchMeetings；结果显示于列表上方） */
const searchInput = ref('')
const searchActive = computed(() => meeting.searchQuery !== '')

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
function resultTime(unix: number): string {
  if (unix <= 0) return ''
  return timeText('done', unix, null)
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
/** 检索命中种类文案（i18n 键 miss 时回退原始 kind） */
function kindText(kind: string): string {
  const key = `meeting.searchKind.${kind}`
  const label = t(key)
  return label === key ? kind : label
}
function runSearch(): void {
  if (searchInput.value.trim() === '') return
  meeting.searchMeetings(searchInput.value)
}
function clearSearch(): void {
  searchInput.value = ''
  meeting.clearSearch()
}
function resultKey(item: MeetingSearchItem): string {
  return `${item.meetingId}:${item.kind}:${item.t0 ?? -1}`
}
</script>

<template>
  <div class="meeting-home">
    <header class="mh-head"><span class="mh-title">{{ t('meeting.homeTitle') }}</span><span class="mh-flex"></span><template v-if="meeting.lastError"><span class="mh-error">{{ meeting.lastError }}</span><button class="btn" type="button" :title="t('common.close')" @click="meeting.clearLastError()">✕</button></template><button class="btn" type="button" :title="t('ms.title')" @click="settingsOpen = true">⚙ {{ t('ms.title') }}</button><button class="btn" type="button" @click="participantsOpen = true">{{ t('meeting.participantManage') }}</button><button class="btn" type="button" @click="meeting.refreshHistory()">{{ t('meeting.homeRefresh') }}</button><button class="btn primary" type="button" @click="meeting.openCreateDialog()">{{ t('meeting.homeNew') }}</button><button class="btn" type="button" @click="emit('close')">{{ t('meeting.homeExit') }}</button></header>
    <div class="mh-search">
      <input
        v-model="searchInput"
        class="mh-search-input"
        type="text"
        :placeholder="t('meeting.searchPlaceholder')"
        spellcheck="false"
        @keydown.enter="runSearch"
      />
      <button class="btn" type="button" :disabled="searchInput.trim() === ''" @click="runSearch">{{ t('meeting.searchGo') }}</button>
      <button v-if="searchActive" class="btn" type="button" @click="clearSearch">{{ t('meeting.searchClear') }}</button>
    </div>
    <div class="mh-list">
      <div v-if="searchActive" class="mh-results">
        <p v-if="meeting.searchBusy" class="mh-result-note">{{ t('meeting.searchBusy') }}</p>
        <template v-else>
          <p v-if="meeting.searchDegraded && meeting.searchError" class="mh-result-note degraded">{{ meeting.searchError }}</p>
          <p v-if="meeting.searchItems.length === 0" class="mh-result-note">{{ t('meeting.searchNoResults') }}</p>
          <div v-for="item in meeting.searchItems" :key="resultKey(item)" class="mh-row" :title="item.dir">
            <span class="mh-kind">{{ kindText(item.kind) }}</span><span class="mh-name">{{ titleOf(item.meetingId, item.title, item.project) }}</span><span v-if="item.t0 !== null" class="mh-meta">{{ item.t1 !== null ? `${formatMMSS(item.t0)} – ${formatMMSS(item.t1)}` : formatMMSS(item.t0) }}</span><span class="mh-snippet">{{ item.snippet }}</span><span class="mh-meta">{{ resultTime(item.createdAt) }}</span><span class="mh-flex"></span><button class="btn primary" type="button" @click="meeting.openMeeting(item.meetingId)">{{ t('meeting.homeView') }}</button>
          </div>
        </template>
      </div>
      <div v-if="groups.length === 0 && !searchActive" class="mh-empty"><p>{{ t('meeting.homeEmpty') }}</p><p class="mh-empty-hint">{{ t('meeting.homeEmptyHint') }}</p></div>
      <section v-for="group in groups" :key="group.project" class="mh-project">
        <!-- 分组头改为 div 承载折叠 + 组内「新建会议」按钮（按钮不可嵌套于按钮）；预填项目名锁定 -->
        <div class="mh-project-head" role="button" tabindex="0" @click="toggleProject(group.project)" @keydown.enter.prevent="toggleProject(group.project)" @keydown.space.prevent="toggleProject(group.project)"><span>{{ collapsed.has(group.project) ? '▸' : '▾' }}</span><strong>{{ group.project || t('meeting.defaultProject') }}</strong><span class="mh-count">{{ tf('meeting.projectCount', group.meetings.length) }}</span><span v-if="group.meetings.some((item) => item.phase === 'draft')" class="mh-badge">{{ t('meeting.hasDraft') }}</span><span v-if="group.meetings.some((item) => ['recording','paused','stopping'].includes(item.phase))" class="mh-badge active">{{ t('meeting.hasActive') }}</span><span class="mh-flex"></span><button class="btn" type="button" @click.stop="group.project ? meeting.openCreateDialog(group.project) : meeting.openCreateDialog()">{{ t('meeting.homeNew') }}</button></div>
        <div v-if="!collapsed.has(group.project)" class="mh-project-items">
          <div v-for="s in group.meetings" :key="s.id" class="mh-row" :title="s.dir">
            <span class="mh-phase" :class="s.phase">{{ t(`meeting.phase.${s.phase}`) }}</span><span class="mh-name">{{ titleOf(s.id,s.title,s.project) }}</span><span class="mh-meta">{{ timeText(s.phase,s.startedUnix,s.endedUnix) }}</span><span class="mh-meta">{{ durationText(s.startedUnix,s.endedUnix) }}</span><span v-if="s.hasMinutes" class="mh-badge">{{ t('meeting.homeHasMinutes') }}</span><span v-if="s.recordings?.length || s.chunksTotal" class="mh-badge">{{ tf('meeting.homeChunks', s.recordings?.length || s.chunksTotal) }}</span><span class="mh-flex"></span><button class="btn primary" type="button" @click="meeting.openMeeting(s.id)">{{ actionText(s.phase) }}</button><button v-if="['recording','paused','stopping'].includes(s.phase)" class="btn" type="button" @click="archiveRow(s.id)">{{ t('meeting.recoveryArchive') }}</button>
          </div>
        </div>
      </section>
    </div>
    <MeetingCreateDialog v-if="meeting.createDialogOpen" />
    <ParticipantManagerDialog v-if="participantsOpen" @close="participantsOpen = false" />
    <MeetingSettingsDialog v-if="settingsOpen" @close="settingsOpen = false" />
  </div>
</template>

<style scoped>
.meeting-home{position:absolute;inset:0;z-index:30;background:var(--surface);display:flex;flex-direction:column;min-height:0;overflow:hidden}.mh-head{display:flex;align-items:center;gap:10px;padding:8px 14px;border-bottom:1px solid var(--border);background:var(--chrome);flex-shrink:0;flex-wrap:wrap;row-gap:4px}.mh-title{font-size:16px;font-weight:600;color:var(--text)}.mh-flex{flex:1}.mh-error{color:#c46a6a;font-size:var(--fs-s);min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}.mh-search{display:flex;align-items:center;gap:8px;padding:8px 14px;border-bottom:1px solid var(--border);flex-shrink:0;flex-wrap:wrap}.mh-search-input{flex:1 1 220px;min-width:0;min-height:26px;padding:2px 8px;border:1px solid var(--border);border-radius:5px;background:var(--surface);color:var(--text)}.mh-search-input:focus{outline:1px solid var(--border);border-color:var(--text2)}.mh-list{flex:1;min-height:0;overflow:auto;overflow-x:hidden;padding:10px 14px}.mh-results{border:1px solid var(--border);border-radius:7px;margin-bottom:8px;overflow:hidden;background:var(--chrome)}.mh-result-note{padding:7px 11px;color:var(--text2);font-size:var(--fs-s)}.mh-result-note.degraded{color:#c9b13c}.mh-kind{font-size:var(--fs-s);padding:1px 7px;border-radius:999px;border:1px solid var(--border);color:var(--text2);white-space:nowrap}.mh-snippet{color:var(--text2);font-size:var(--fs-s);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;flex:1 1 200px;min-width:0}.mh-empty{height:100%;display:grid;place-content:center;text-align:center;color:var(--text2)}.mh-empty-hint{font-size:var(--fs-s)}.mh-project{border:1px solid var(--border);border-radius:7px;margin-bottom:8px;overflow:hidden}.mh-project-head{width:100%;display:flex;align-items:center;gap:8px;padding:8px 11px;border:0;background:var(--chrome);color:var(--text);cursor:pointer;text-align:left}.mh-project-head:hover{background:var(--hover)}.mh-count,.mh-meta{color:var(--text2);font-size:var(--fs-s)}.mh-project-items{border-top:1px solid var(--border)}.mh-row{display:flex;align-items:center;gap:10px;padding:7px 10px 7px 30px;flex-wrap:wrap;row-gap:4px;min-width:0}.mh-row:hover{background:var(--hover)}.mh-phase,.mh-badge{font-size:var(--fs-s);padding:1px 7px;border-radius:999px;white-space:nowrap}.mh-phase{color:#fff}.mh-phase.draft{background:#6c7a89}.mh-phase.recording{background:#d5474a}.mh-phase.paused{background:#c9b13c}.mh-phase.stopping{background:#7a7ad0}.mh-phase.done{background:#4f9d58}.mh-phase.cancelled{background:#888}.mh-name{color:var(--text);font-weight:600;max-width:100%;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}.mh-badge{border:1px solid var(--border);color:var(--text2)}.mh-badge.active{color:#c46a6a}
</style>
