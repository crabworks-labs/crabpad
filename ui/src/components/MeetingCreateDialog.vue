<script setup lang="ts">
/** 新建会议弹窗：项目/标题 + 参会人 chips（添加经 ParticipantAddDialog 弹窗：
 * 档案库分单位点选或新建入库）。项目名由首页项目分组入口预填时锁定只读。 */
import { ref } from 'vue'
import { participantTooltip, useMeeting } from '../meeting/store'
import { t } from '../i18n'
import ParticipantAddDialog from './ParticipantAddDialog.vue'

const meeting = useMeeting()
/** 添加参会人子弹窗（档案库点选 / 新建入库） */
const addOpen = ref(false)
</script>

<template>
  <div class="mcd-mask" role="presentation" @mousedown.self="meeting.closeCreateDialog()">
    <section class="mcd-dialog" role="dialog" aria-modal="true" :aria-label="t('meeting.homeNew')">
      <header class="mcd-head"><strong>{{ t('meeting.homeNew') }}</strong></header>
      <div class="mcd-body">
        <label>{{ t('meeting.project') }}<input v-model="meeting.project" :placeholder="t('meeting.projectPlaceholder')" :readonly="meeting.projectLocked" :class="{ locked: meeting.projectLocked }" /></label>
        <label>{{ t('meeting.title') }}<input v-model="meeting.title" autofocus :placeholder="t('meeting.titlePlaceholder')" /></label>
        <div class="mcd-section-head"><span>{{ t('meeting.participants') }}<span v-if="meeting.participants.length" class="mcd-count">{{ meeting.participants.length }}</span></span><button class="btn" type="button" @click="addOpen = true">{{ t('meeting.participantAdd') }}</button></div>
        <div v-if="meeting.participants.length" class="mcd-chips">
          <button v-for="p in meeting.participants" :key="p.name" type="button" class="mcd-chip" :title="participantTooltip(p)" @click="addOpen = true">{{ p.name }}<span @click.stop="meeting.removeParticipant(p.name)">×</span></button>
        </div>
        <p v-else class="mcd-muted">{{ t('meeting.pmEmpty') }}</p>
        <div v-if="meeting.lastError" class="mcd-error">{{ meeting.lastError }}</div>
      </div>
      <footer class="mcd-foot">
        <button class="btn" type="button" :disabled="meeting.createBusy" @click="meeting.closeCreateDialog()">{{ t('common.cancel') }}</button>
        <button class="btn" type="button" :disabled="meeting.createBusy || meeting.title.trim() === ''" @click="meeting.createDraft(false)">{{ t('meeting.saveDraft') }}</button>
        <button class="btn primary" type="button" :disabled="meeting.createBusy || meeting.title.trim() === ''" @click="meeting.createDraft(true)">{{ t('meeting.saveAndStart') }}</button>
      </footer>
    </section>
    <ParticipantAddDialog v-if="addOpen" @close="addOpen = false" />
  </div>
</template>

<style scoped>
.mcd-mask{position:absolute;inset:0;z-index:60;display:grid;place-items:start center;padding-top:var(--dialog-top);background:rgba(0,0,0,.34)}
.mcd-dialog{width:min(720px,calc(100% - 40px));max-height:calc(100% - var(--dialog-top) - 20px);display:flex;flex-direction:column;border:1px solid var(--border);border-radius:8px;background:var(--surface);box-shadow:0 16px 48px rgba(0,0,0,.28);color:var(--text)}
.mcd-head,.mcd-foot{padding:12px 16px;background:var(--chrome);display:flex;align-items:center}.mcd-head{border-bottom:1px solid var(--border)}.mcd-foot{border-top:1px solid var(--border);justify-content:flex-end;gap:8px}
.mcd-body{padding:14px 16px;display:grid;gap:12px;overflow:auto;align-content:start}.mcd-body>label{display:grid;grid-template-columns:90px 1fr;align-items:center;color:var(--text2);font-size:var(--fs-s)}
input{border:1px solid var(--border);border-radius:4px;background:var(--surface);color:var(--text);padding:6px 8px;font:inherit}input:focus{outline:1px solid var(--accent)}input.locked{background:var(--hover2);color:var(--text2);cursor:not-allowed}
.mcd-section-head{display:flex;justify-content:space-between;align-items:center}.mcd-count{margin-left:7px;color:var(--text2);font-size:var(--fs-s)}.mcd-chips{display:flex;gap:6px;flex-wrap:wrap}.mcd-chip{border:0;border-radius:999px;padding:3px 10px;background:var(--hover2);color:var(--text);cursor:pointer}.mcd-chip span{margin-left:7px;color:var(--text2)}
.mcd-muted{margin:0;color:var(--text2);font-size:var(--fs-s)}.mcd-error{color:#c46a6a;font-size:var(--fs-s)}
</style>
