<script setup lang="ts">
import { reactive, ref } from 'vue'
import type { Participant } from '../bridge/protocol'
import { participantTooltip, useMeeting } from '../meeting/store'
import { t } from '../i18n'

const meeting = useMeeting()
const editor = reactive<Participant>({ name: '', organization: '', title: '', contact: '' })
/** 正在编辑的芯片（按原姓名稳定标识，删除其他芯片不致索引错位；null = 新增模式） */
const editingName = ref<string | null>(null)

function resetEditor(): void {
  editingName.value = null
  Object.assign(editor, { name: '', organization: '', title: '', contact: '' })
}
function choose(profile: Participant): void {
  meeting.addParticipantProfile(profile)
}
function edit(index: number): void {
  editingName.value = meeting.participants[index]?.name ?? null
  Object.assign(editor, meeting.participants[index])
}
function saveProfile(): void {
  // 以进入编辑时的原姓名定位行：编辑途中删除其他芯片（索引移位）不影响目标
  const index = editingName.value !== null
    ? meeting.participants.findIndex((p) => p.name === editingName.value)
    : -1
  const ok = index >= 0
    ? meeting.updateParticipant(index, editor)
    : meeting.addParticipantProfile(editor)
  if (ok) resetEditor()
}
</script>

<template>
  <div class="mcd-mask" role="presentation" @mousedown.self="meeting.closeCreateDialog()">
    <section class="mcd-dialog" role="dialog" aria-modal="true" :aria-label="t('meeting.homeNew')">
      <header class="mcd-head"><strong>{{ t('meeting.homeNew') }}</strong></header>
      <div class="mcd-body">
        <label>{{ t('meeting.project') }}<input v-model="meeting.project" :placeholder="t('meeting.projectPlaceholder')" :readonly="meeting.projectLocked" :class="{ locked: meeting.projectLocked }" /></label>
        <label>{{ t('meeting.title') }}<input v-model="meeting.title" autofocus :placeholder="t('meeting.titlePlaceholder')" /></label>
        <div class="mcd-section-head"><span>{{ t('meeting.participants') }}</span><button class="btn" type="button" @click="resetEditor">{{ t('meeting.participantAdd') }}</button></div>
        <div v-if="meeting.participants.length" class="mcd-chips">
          <button v-for="(p, index) in meeting.participants" :key="p.name" type="button" class="mcd-chip" :title="participantTooltip(p)" @click="edit(index)">{{ p.name }}<span @click.stop="meeting.removeParticipant(p.name)">×</span></button>
        </div>
        <div class="mcd-profile">
          <input v-model="editor.name" :placeholder="t('meeting.participantName')" />
          <input v-model="editor.organization" :placeholder="t('meeting.participantOrganization')" />
          <input v-model="editor.title" :placeholder="t('meeting.participantTitle')" />
          <input v-model="editor.contact" :placeholder="t('meeting.participantContact')" @keydown.enter="saveProfile" />
          <button class="btn" type="button" :disabled="editor.name.trim() === ''" @click="saveProfile">{{ editingName !== null ? t('common.save') : t('meeting.participantAdd') }}</button>
        </div>
        <div class="mcd-history">
          <input v-model="meeting.participantSearch" :placeholder="t('meeting.participantSearch')" />
          <div class="mcd-history-list">
            <button v-for="p in meeting.participantHistory" :key="p.name" type="button" :title="participantTooltip(p)" @click="choose(p)"><strong>{{ p.name }}</strong><small>{{ [p.organization, p.title, p.contact].filter(Boolean).join(' · ') }}</small></button>
            <span v-if="meeting.participantHistory.length === 0" class="mcd-muted">{{ t('meeting.participantHistoryEmpty') }}</span>
          </div>
        </div>
        <div v-if="meeting.lastError" class="mcd-error">{{ meeting.lastError }}</div>
      </div>
      <footer class="mcd-foot">
        <button class="btn" type="button" :disabled="meeting.createBusy" @click="meeting.closeCreateDialog()">{{ t('common.cancel') }}</button>
        <button class="btn" type="button" :disabled="meeting.createBusy || meeting.title.trim() === ''" @click="meeting.createDraft(false)">{{ t('meeting.saveDraft') }}</button>
        <button class="btn primary" type="button" :disabled="meeting.createBusy || meeting.title.trim() === ''" @click="meeting.createDraft(true)">{{ t('meeting.saveAndStart') }}</button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.mcd-mask{position:absolute;inset:0;z-index:60;display:grid;place-items:start center;padding-top:var(--dialog-top);background:rgba(0,0,0,.34)}
.mcd-dialog{width:min(720px,calc(100% - 40px));max-height:calc(100% - var(--dialog-top) - 20px);display:flex;flex-direction:column;border:1px solid var(--border);border-radius:8px;background:var(--surface);box-shadow:0 16px 48px rgba(0,0,0,.28);color:var(--text)}
.mcd-head,.mcd-foot{padding:12px 16px;background:var(--chrome);display:flex;align-items:center}.mcd-head{border-bottom:1px solid var(--border)}.mcd-foot{border-top:1px solid var(--border);justify-content:flex-end;gap:8px}
.mcd-body{padding:14px 16px;display:grid;gap:12px;overflow:auto}.mcd-body>label{display:grid;grid-template-columns:90px 1fr;align-items:center;color:var(--text2);font-size:var(--fs-s)}
input{border:1px solid var(--border);border-radius:4px;background:var(--surface);color:var(--text);padding:6px 8px;font:inherit}input:focus{outline:1px solid var(--accent)}input.locked{background:var(--hover2);color:var(--text2);cursor:not-allowed}
.mcd-section-head{display:flex;justify-content:space-between;align-items:center}.mcd-chips{display:flex;gap:6px;flex-wrap:wrap}.mcd-chip{border:0;border-radius:999px;padding:3px 10px;background:var(--hover2);color:var(--text);cursor:pointer}.mcd-chip span{margin-left:7px;color:var(--text2)}
.mcd-profile{display:flex;flex-wrap:wrap;gap:6px}.mcd-profile input{flex:1 1 130px;min-width:0}.mcd-profile .btn{flex-shrink:0}.mcd-history{display:grid;grid-template-columns:180px 1fr;gap:8px;min-width:0}.mcd-history-list{max-height:130px;overflow:auto;border:1px solid var(--border);border-radius:4px;min-width:0}.mcd-history-list button{width:100%;display:flex;align-items:center;gap:10px;border:0;border-bottom:1px solid var(--border);padding:6px 9px;background:transparent;color:var(--text);text-align:left;cursor:pointer}.mcd-history-list button:hover{background:var(--hover)}.mcd-history-list small{color:var(--text2);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}.mcd-muted{display:block;padding:9px;color:var(--text2);font-size:var(--fs-s)}.mcd-error{color:#c46a6a;font-size:var(--fs-s)}
@media(max-width:760px){.mcd-history{grid-template-columns:1fr}}
</style>
