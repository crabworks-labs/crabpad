<script setup lang="ts">
/** 新建会议弹窗：项目/标题 + 参会人 chips（添加经 ParticipantAddDialog 弹窗：
 * 档案库分单位点选或新建入库）。项目名由首页项目分组入口预填时锁定只读。
 * 布局只用 flex 纵向字段栈（V 线不支持 grid 列模板与 place-items 居中）。 */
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
      <header class="mcd-head">
        <div class="mcd-head-text">
          <strong class="mcd-title">{{ t('meeting.homeNew') }}</strong>
          <span class="mcd-sub">{{ t('meeting.project') }} · {{ t('meeting.participants') }}</span>
        </div>
      </header>

      <div class="mcd-body">
        <label class="mcd-field">
          <span class="mcd-label">{{ t('meeting.project') }}</span>
          <input v-model="meeting.project" class="mcd-project-input" :placeholder="t('meeting.projectPlaceholder')" :readonly="meeting.projectLocked" :class="{ locked: meeting.projectLocked }" />
        </label>
        <label class="mcd-field">
          <span class="mcd-label">{{ t('meeting.title') }}</span>
          <input v-model="meeting.title" class="mcd-title-input" autofocus :placeholder="t('meeting.titlePlaceholder')" />
        </label>

        <div class="mcd-section">
          <div class="mcd-section-head">
            <span class="mcd-label">{{ t('meeting.participants') }}<span v-if="meeting.participants.length" class="mcd-count">{{ meeting.participants.length }}</span></span>
            <button class="mcd-add" type="button" @click="addOpen = true">＋ {{ t('meeting.participantAdd') }}</button>
          </div>
          <div v-if="meeting.participants.length" class="mcd-chips">
            <button v-for="p in meeting.participants" :key="p.name" type="button" class="mcd-chip" :title="participantTooltip(p)" @click="addOpen = true">{{ p.name }}<span class="mcd-chip-x" @click.stop="meeting.removeParticipant(p.name)">×</span></button>
          </div>
          <p v-else class="mcd-muted">{{ t('meeting.pmEmpty') }}</p>
        </div>

        <div v-if="meeting.lastError" class="mcd-error">{{ meeting.lastError }}</div>
      </div>

      <footer class="mcd-foot">
        <button class="mcd-btn" type="button" :disabled="meeting.createBusy" @click="meeting.closeCreateDialog()">{{ t('common.cancel') }}</button>
        <button class="mcd-btn" type="button" :disabled="meeting.createBusy || meeting.title.trim() === ''" @click="meeting.createDraft(false)">{{ t('meeting.saveDraft') }}</button>
        <button class="mcd-btn primary" type="button" :disabled="meeting.createBusy || meeting.title.trim() === ''" @click="meeting.createDraft(true)">{{ t('meeting.saveAndStart') }}</button>
      </footer>
    </section>
    <ParticipantAddDialog v-if="addOpen" @close="addOpen = false" />
  </div>
</template>

<style scoped>
.mcd-mask{position:absolute;inset:0;z-index:60;display:flex;align-items:flex-start;justify-content:center;padding-top:var(--dialog-top);background:rgba(0,0,0,.34)}
.mcd-dialog{width:640px;max-width:calc(100vw - 48px);max-height:calc(100vh - var(--dialog-top) - 20px);display:flex;flex-direction:column;border:1px solid var(--border);border-radius:12px;background:var(--surface);box-shadow:var(--shadow-modal,0 16px 48px rgba(0,0,0,.28));color:var(--text);overflow:hidden}

.mcd-head{padding:16px 20px 12px;border-bottom:1px solid var(--border);background:var(--chrome);display:flex;align-items:center}
.mcd-head-text{display:flex;flex-direction:column;gap:3px;min-width:0}
.mcd-title{font-size:calc(var(--ui-font-size) + 2px);font-weight:600}
.mcd-sub{color:var(--text2);font-size:var(--fs-s)}

.mcd-body{padding:16px 20px 8px;display:flex;flex-direction:column;gap:14px;overflow-y:auto;min-height:0}
.mcd-field{display:flex;flex-direction:column;gap:6px;min-width:0}
.mcd-label{color:var(--text2);font-size:var(--fs-s);font-weight:600;letter-spacing:.2px}
.mcd-field input{width:100%;min-width:0;min-height:32px;padding:0 10px;border:1px solid var(--border);border-radius:8px;background:var(--surface);color:var(--text);font-size:var(--ui-font-size)}
.mcd-field input.locked{background:var(--hover2);color:var(--text2)}

.mcd-section{display:flex;flex-direction:column;gap:8px;min-width:0}
.mcd-section-head{display:flex;align-items:center;justify-content:space-between;gap:10px;min-width:0}
.mcd-count{margin-left:7px;color:var(--text2);font-weight:400}
.mcd-add{min-height:26px;padding:0 12px;border:1px solid var(--border);border-radius:7px;background:var(--surface);color:var(--text);font-size:var(--fs-m);cursor:pointer}
.mcd-add:hover{background:var(--hover2)}
.mcd-chips{display:flex;gap:6px;flex-wrap:wrap}
.mcd-chip{min-height:26px;padding:0 4px 0 12px;border:1px solid var(--border);border-radius:999px;background:var(--hover2);color:var(--text);font-size:var(--fs-m);cursor:pointer;display:inline-flex;align-items:center}
.mcd-chip-x{margin-left:6px;width:20px;min-height:20px;display:inline-flex;align-items:center;justify-content:center;border-radius:999px;color:var(--text2)}
.mcd-chip-x:hover{background:var(--hover);color:var(--text)}
.mcd-muted{margin:0;color:var(--text2);font-size:var(--fs-s)}
.mcd-error{color:#e06c75;font-size:var(--fs-s)}

.mcd-foot{padding:12px 20px;border-top:1px solid var(--border);background:var(--chrome);display:flex;align-items:center;justify-content:flex-end;gap:8px}
.mcd-btn{min-height:30px;padding:0 14px;border:1px solid var(--border);border-radius:8px;background:var(--surface);color:var(--text);font-size:var(--fs-m);cursor:pointer}
.mcd-btn:hover:not(:disabled){background:var(--hover2)}
.mcd-btn:disabled{color:var(--text2);cursor:default}
.mcd-btn.primary{background:var(--accent);border-color:var(--accent);color:var(--accent-fg)}
.mcd-btn.primary:hover:not(:disabled){background:var(--accent-hover)}
.mcd-btn.primary:disabled{opacity:.45}
</style>
