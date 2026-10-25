<script setup lang="ts">
/** 会议纪要首页：搜索 + 按项目分组的历史会议列表。
 * 设计约束（本平台原生渲染器）：只用 flex/block 布局，禁 grid 模板列/伪元素/
 * 动画/媒体查询——宿主丢弃这些声明后会把弹窗与列表排散。 */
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
/** 概览：总会数 + 进行中会议数 */
const totalMeetings = computed(() => groups.value.reduce((n, g) => n + g.meetings.length, 0))
const activeMeetings = computed(
  () =>
    groups.value.reduce(
      (n, g) =>
        n + g.meetings.filter((m) => ['recording', 'paused', 'stopping'].includes(m.phase)).length,
      0,
    ),
)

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
    <header class="mh-head">
      <div class="mh-head-titles">
        <span class="mh-title">{{ t('meeting.homeTitle') }}</span>
        <span class="mh-sub">
          {{ tf('meeting.projectCount', totalMeetings) }}
          <span v-if="activeMeetings > 0" class="mh-live">· {{ tf('meeting.homeActiveCount', activeMeetings) }}</span>
        </span>
      </div>
      <span class="mh-flex"></span>
      <button class="btn mh-quiet" type="button" @click="meeting.refreshHistory()">{{ t('meeting.homeRefresh') }}</button>
      <button class="btn mh-quiet" type="button" @click="participantsOpen = true">{{ t('meeting.participantManage') }}</button>
      <button class="btn mh-quiet mh-settings" type="button" @click="settingsOpen = true">{{ t('ms.title') }}</button>
      <button class="btn mh-quiet" type="button" @click="emit('close')">{{ t('meeting.homeExit') }}</button>
      <button class="btn primary mh-import" type="button" :disabled="meeting.importBusy" @click="meeting.importAudio()">{{ meeting.importBusy ? t('meeting.importBusy') : t('meeting.importAudio') }}</button>
      <button class="btn primary mh-new" type="button" @click="meeting.openCreateDialog()">＋ {{ t('meeting.homeNew') }}</button>
    </header>

    <div v-if="meeting.lastError" class="mh-error-bar">
      <span class="mh-error">{{ meeting.lastError }}</span>
      <button class="btn mh-quiet" type="button" :title="t('common.close')" @click="meeting.clearLastError()">✕</button>
    </div>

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
      <button v-if="searchActive" class="btn mh-quiet" type="button" @click="clearSearch">{{ t('meeting.searchClear') }}</button>
    </div>

    <div class="mh-list">
      <div v-if="searchActive" class="mh-results">
        <div class="mh-results-head">{{ t('meeting.searchResults') }}</div>
        <p v-if="meeting.searchBusy" class="mh-result-note">{{ t('meeting.searchBusy') }}</p>
        <template v-else>
          <p v-if="meeting.searchDegraded && meeting.searchError" class="mh-result-note degraded">{{ meeting.searchError }}</p>
          <p v-if="meeting.searchItems.length === 0" class="mh-result-note">{{ t('meeting.searchNoResults') }}</p>
          <div v-for="item in meeting.searchItems" :key="resultKey(item)" class="mh-row" :title="item.dir">
            <span class="mh-kind">{{ kindText(item.kind) }}</span>
            <div class="mh-row-main">
              <span class="mh-name">{{ titleOf(item.meetingId, item.title, item.project) }}</span>
              <span class="mh-snippet">{{ item.snippet }}</span>
            </div>
            <span v-if="item.t0 !== null" class="mh-meta">{{ item.t1 !== null ? `${formatMMSS(item.t0)} – ${formatMMSS(item.t1)}` : formatMMSS(item.t0) }}</span>
            <span class="mh-meta">{{ resultTime(item.createdAt) }}</span>
            <button class="btn primary" type="button" @click="meeting.openMeeting(item.meetingId)">{{ t('meeting.homeView') }}</button>
          </div>
        </template>
      </div>

      <div v-if="groups.length === 0 && !searchActive" class="mh-empty">
        <div class="mh-empty-mark">＋</div>
        <p class="mh-empty-title">{{ t('meeting.homeEmpty') }}</p>
        <p class="mh-empty-hint">{{ t('meeting.homeEmptyHint') }}</p>
        <button class="btn primary mh-new" type="button" @click="meeting.openCreateDialog()">＋ {{ t('meeting.homeNew') }}</button>
      </div>

      <section v-for="group in groups" :key="group.project" class="mh-group">
        <!-- 分组头用 div 承载折叠 + 组内「新建会议」（按钮不可嵌套） -->
        <div
          class="mh-group-head"
          role="button"
          tabindex="0"
          @click="toggleProject(group.project)"
          @keydown.enter.prevent="toggleProject(group.project)"
          @keydown.space.prevent="toggleProject(group.project)"
        >
          <span class="mh-caret">{{ collapsed.has(group.project) ? '▸' : '▾' }}</span>
          <span class="mh-group-name">{{ group.project || t('meeting.defaultProject') }}</span>
          <span class="mh-count">{{ tf('meeting.projectCount', group.meetings.length) }}</span>
          <span v-if="group.meetings.some((item) => item.phase === 'draft')" class="mh-badge">{{ t('meeting.hasDraft') }}</span>
          <span v-if="group.meetings.some((item) => ['recording','paused','stopping'].includes(item.phase))" class="mh-badge active">{{ t('meeting.hasActive') }}</span>
          <span class="mh-flex"></span>
          <button class="btn mh-quiet" type="button" @click.stop="group.project ? meeting.openCreateDialog(group.project) : meeting.openCreateDialog()">{{ t('meeting.homeNew') }}</button>
        </div>
        <div v-if="!collapsed.has(group.project)" class="mh-rows">
          <div v-for="s in group.meetings" :key="s.id" class="mh-row" :title="s.dir">
            <span class="mh-phase-dot" :class="s.phase"></span>
            <div class="mh-row-main">
              <span class="mh-name">{{ titleOf(s.id,s.title,s.project) }}</span>
              <span class="mh-meta">
                {{ timeText(s.phase,s.startedUnix,s.endedUnix) }}
                <template v-if="durationText(s.startedUnix,s.endedUnix)"> · {{ durationText(s.startedUnix,s.endedUnix) }}</template>
              </span>
            </div>
            <span class="mh-phase-text" :class="s.phase">{{ t(`meeting.phase.${s.phase}`) }}</span>
            <span v-if="s.hasMinutes" class="mh-badge">{{ t('meeting.homeHasMinutes') }}</span>
            <span v-if="s.recordings?.length || s.chunksTotal" class="mh-badge">{{ tf('meeting.homeChunks', s.recordings?.length || s.chunksTotal) }}</span>
            <span class="mh-row-actions">
              <button class="btn primary" type="button" @click="meeting.openMeeting(s.id)">{{ actionText(s.phase) }}</button>
              <button v-if="['recording','paused','stopping'].includes(s.phase)" class="btn mh-quiet" type="button" @click="archiveRow(s.id)">{{ t('meeting.recoveryArchive') }}</button>
            </span>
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
.meeting-home {
  position: absolute;
  inset: 0;
  z-index: 30;
  background: var(--surface);
  display: flex;
  flex-direction: column;
  min-height: 0;
  overflow: hidden;
}
/* 页头：品牌珊瑚短竖条 + 标题/概览；操作按钮收在右侧 */
.mh-head {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 14px 20px 12px;
  border-bottom: 1px solid var(--border);
  background: var(--surface);
  flex-shrink: 0;
  flex-wrap: wrap;
  row-gap: 8px;
}
.mh-head-titles {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding-left: 11px;
  border-left: 3px solid #ff6b45;
  min-width: 0;
}
.mh-title {
  font-size: 18px;
  font-weight: 600;
  color: var(--text);
  line-height: 1.2;
}
.mh-sub {
  color: var(--text2);
  font-size: var(--fs-s);
}
.mh-live { color: #d5474a; }
.mh-flex { flex: 1; }
.mh-new { white-space: nowrap; }
.mh-import { white-space: nowrap; }
.mh-quiet { background: transparent; }
.mh-error-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 20px;
  background: var(--chrome);
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}
.mh-error {
  color: #c46a6a;
  font-size: var(--fs-s);
  min-width: 0;
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
/* 搜索条：与列表同宽，输入框吃掉剩余宽度 */
.mh-search {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 12px 20px;
  flex-shrink: 0;
  flex-wrap: wrap;
}
.mh-search-input {
  flex: 1 1 220px;
  min-width: 0;
  min-height: 30px;
  padding: 0 10px;
  border: 1px solid var(--border);
  border-radius: 7px;
  background: var(--surface);
  color: var(--text);
  font-size: var(--ui-font-size);
}
.mh-search-input:focus { border-color: var(--accent); }
.mh-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  padding: 0 20px 18px;
  display: flex;
  flex-direction: column;
}
.mh-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  flex: 1;
  min-height: 320px;
  text-align: center;
  color: var(--text2);
}
.mh-empty-mark {
  width: 52px;
  height: 52px;
  border-radius: 16px;
  border: 1px solid var(--border);
  background: var(--chrome);
  color: var(--text2);
  font-size: 24px;
  line-height: 50px;
  text-align: center;
  margin-bottom: 4px;
}
.mh-empty-title {
  color: var(--text);
  font-size: 15px;
  font-weight: 600;
}
.mh-empty-hint {
  font-size: var(--fs-s);
  max-width: 360px;
  line-height: 1.6;
}
.mh-empty .mh-new { margin-top: 8px; }
.mh-results {
  border: 1px solid var(--border);
  border-radius: 10px;
  margin-bottom: 14px;
  overflow: hidden;
  background: var(--surface);
}
.mh-results-head {
  padding: 8px 12px;
  border-bottom: 1px solid var(--border);
  background: var(--chrome);
  color: var(--text2);
  font-size: var(--fs-s);
}
.mh-result-note {
  padding: 9px 12px;
  color: var(--text2);
  font-size: var(--fs-s);
}
.mh-result-note.degraded { color: #c9a13c; }
.mh-kind {
  font-size: var(--fs-s);
  padding: 2px 9px;
  border-radius: 999px;
  border: 1px solid var(--border);
  color: var(--text2);
  white-space: nowrap;
  flex-shrink: 0;
}
/* 项目分组：细边框卡片 + 组头浅底，组内行用分隔线而非重卡片 */
.mh-group {
  border: 1px solid var(--border);
  border-radius: 10px;
  margin-bottom: 12px;
  overflow: hidden;
  background: var(--surface);
}
.mh-group-head {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 9px 12px;
  background: var(--chrome);
  color: var(--text);
  flex-wrap: wrap;
  row-gap: 4px;
}
.mh-group-head:hover { background: var(--hover); }
.mh-caret { color: var(--text2); font-size: 10px; width: 10px; flex-shrink: 0; }
.mh-group-name { font-weight: 600; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mh-count { color: var(--text2); font-size: var(--fs-s); }
.mh-rows { display: flex; flex-direction: column; }
.mh-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 10px 12px;
  border-top: 1px solid var(--border);
  flex-wrap: wrap;
  row-gap: 6px;
  min-width: 0;
}
.mh-row:hover { background: var(--hover); }
.mh-row-main {
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex: 1 1 240px;
  min-width: 0;
}
.mh-name {
  color: var(--text);
  font-weight: 600;
  min-width: 0;
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.mh-meta {
  color: var(--text2);
  font-size: var(--fs-s);
  white-space: nowrap;
}
.mh-snippet {
  color: var(--text2);
  font-size: var(--fs-s);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}
.mh-row-actions {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  margin-left: auto;
  flex-shrink: 0;
}
.mh-phase-dot {
  width: 7px;
  height: 7px;
  border-radius: 3.5px;
  background: var(--text2);
  flex-shrink: 0;
}
.mh-phase-dot.recording { background: #d5474a; }
.mh-phase-dot.paused { background: #c9a13c; }
.mh-phase-dot.stopping { background: #7a7ad0; }
.mh-phase-dot.done { background: #4f9d58; }
.mh-phase-dot.cancelled { background: var(--text2); }
.mh-phase-dot.draft { background: #6c7a89; }
.mh-phase-text {
  color: var(--text2);
  font-size: var(--fs-s);
  white-space: nowrap;
}
.mh-phase-text.recording { color: #d5474a; }
.mh-phase-text.paused { color: #c9a13c; }
.mh-phase-text.stopping { color: #7a7ad0; }
.mh-phase-text.done { color: #4f9d58; }
.mh-badge {
  font-size: var(--fs-s);
  padding: 1px 8px;
  border-radius: 999px;
  border: 1px solid var(--border);
  color: var(--text2);
  white-space: nowrap;
}
.mh-badge.active { color: #d5474a; border-color: #d5474a; }
</style>
