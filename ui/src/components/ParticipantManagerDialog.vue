<script setup lang="ts">
/** 参会人管理弹窗（独立界面）：档案库按单位分组管理（新增/编辑/删除）。
 * 权威 = 宿主 meeting.sqlite3（meetingConfig store ↔ meetingProfile* 桥命令，
 * 保存/删除后宿主广播全量，本组件响应式读 store 不持本地副本）；分组/过滤为
 * meetingConfig.groupProfilesByOrg 纯函数。入口 = 会议首页「参会人管理」。 */

import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import AppInput from './AppInput.vue'
import { InputRules } from './appInputRules'
import type { MeetingProfilePayload } from '../bridge/protocol'
import { t, tf } from '../i18n'
import { groupProfilesByOrg, useMeetingConfig } from '../stores/meetingConfig'

const emit = defineEmits<{ close: [] }>()
const config = useMeetingConfig()

const groups = computed(() => groupProfilesByOrg(config.profiles))
/** 新建表单默认收起（头部「+ 新建参会人」/分组头「添加」展开；后者预填单位便于连续录入） */
const showNew = ref(false)

/** 行内编辑草稿（姓名为档案唯一键，编辑态只改单位/职务/联系方式） */
const drafts = reactive(new Map<string, { organization: string; title: string; contact: string }>())
/** 新增表单（单位可由分组头 [+] 预填，便于连续录入同单位成员） */
const form = reactive({ name: '', organization: '', title: '', contact: '' })

function toggleNew(): void {
  showNew.value = !showNew.value
}
function groupAdd(organization: string): void {
  form.organization = organization
  showNew.value = true
}

function editProfile(name: string): void {
  const p = config.profiles.find((x) => x.name === name)
  if (p !== undefined) drafts.set(name, { organization: p.organization, title: p.title, contact: p.contact })
}
function saveRow(name: string): void {
  const row = drafts.get(name)
  if (row === undefined) return
  if (InputRules.phone.validate(row.contact) !== true) return
  if (config.saveProfile({ name, organization: row.organization, title: row.title, contact: row.contact })) {
    drafts.delete(name)
  }
}
function removeProfile(name: string): void {
  drafts.delete(name)
  config.deleteProfile(name)
}
function addProfile(): void {
  if (form.name.trim() === '') return
  if (InputRules.phone.validate(form.contact) !== true) return
  if (!config.saveProfile({ ...form })) return
  form.name = ''
  form.title = ''
  form.contact = ''
}
function orgLabel(organization: string): string {
  return organization === '' ? t('meeting.pmNoOrg') : organization
}
function subText(p: MeetingProfilePayload): string {
  return [p.title, p.contact].filter(Boolean).join(' · ') || t('ms.profileEmpty')
}

function onKeydown(e: KeyboardEvent): void {
  if (e.key === 'Escape') {
    e.stopPropagation()
    emit('close')
  }
}
onMounted(() => window.addEventListener('keydown', onKeydown, true))
onBeforeUnmount(() => window.removeEventListener('keydown', onKeydown, true))
</script>

<template>
  <div class="pmd-mask" role="presentation" @mousedown.self="emit('close')">
    <section class="pmd-dialog" role="dialog" aria-modal="true" :aria-label="t('meeting.participantManage')">
      <header class="pmd-head"><strong>{{ t('meeting.participantManage') }}</strong><span v-if="config.profiles.length" class="pmd-total">{{ tf('meeting.pmCount', config.profiles.length) }}</span><span class="pmd-flex"></span><button class="btn" type="button" :title="t('meeting.pmGroupAddTip')" @click="toggleNew">{{ t('meeting.pickNew') }}</button></header>
      <div class="pmd-body">
        <p v-if="groups.length === 0" class="pmd-empty">{{ t('meeting.pmEmpty') }}</p>
        <section v-for="group in groups" :key="group.organization" class="pmd-group">
          <div class="pmd-group-head">
            <strong>{{ orgLabel(group.organization) }}</strong>
            <span class="pmd-count">{{ tf('meeting.pmCount', group.members.length) }}</span>
            <span class="pmd-flex"></span>
            <button class="btn" type="button" :title="t('meeting.pmGroupAddTip')" @click="groupAdd(group.organization)">{{ t('meeting.participantAdd') }}</button>
          </div>
          <div v-for="p in group.members" :key="p.name" class="pmd-row">
            <template v-if="drafts.has(p.name)">
              <strong class="pmd-name">{{ p.name }}</strong>
              <AppInput v-model="drafts.get(p.name)!.organization" class="ai-grow" :placeholder="t('meeting.participantOrganization')" />
              <AppInput v-model="drafts.get(p.name)!.title" class="ai-grow" :placeholder="t('meeting.participantTitle')" />
              <AppInput v-model="drafts.get(p.name)!.contact" class="ai-grow" :placeholder="t('meeting.participantContact')" :rule="InputRules.phone" @enter="saveRow(p.name)" />
              <button class="btn primary" type="button" @click="saveRow(p.name)">{{ t('common.save') }}</button>
            </template>
            <template v-else>
              <strong class="pmd-name">{{ p.name }}</strong>
              <span class="pmd-sub">{{ subText(p) }}</span>
              <button class="btn" type="button" @click="editProfile(p.name)">{{ t('meeting.edit') }}</button>
              <button class="btn" type="button" @click="removeProfile(p.name)">{{ t('meeting.participantRemove') }}</button>
            </template>
          </div>
        </section>
        <div v-if="showNew" class="pmd-new">
          <div class="pmd-new-head">{{ t('meeting.pickNew') }}</div>
          <div class="pmd-new-row">
            <AppInput v-model="form.name" class="ai-grow" :placeholder="t('meeting.participantName')" :rule="InputRules.required" @enter="addProfile" />
            <button class="btn primary" type="button" :disabled="form.name.trim() === ''" @click="addProfile">{{ t('meeting.participantAdd') }}</button>
          </div>
          <div class="pmd-new-row">
            <AppInput v-model="form.organization" class="ai-grow" :placeholder="t('meeting.participantOrganization')" />
            <AppInput v-model="form.title" class="ai-grow" :placeholder="t('meeting.participantTitle')" />
            <AppInput v-model="form.contact" class="ai-grow" :placeholder="t('meeting.participantContact')" :rule="InputRules.phone" @enter="addProfile" />
          </div>
        </div>
      </div>
      <footer class="pmd-foot">
        <button class="btn primary" type="button" @click="emit('close')">{{ t('common.close') }}</button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.pmd-mask{position:absolute;inset:0;z-index:60;display:flex;align-items:flex-start;justify-content:center;padding-top:var(--dialog-top);background:rgba(0,0,0,.34)}
.pmd-dialog{width:720px;max-width:calc(100vw - 48px);max-height:calc(100vh - var(--dialog-top) - 20px);display:flex;flex-direction:column;border:1px solid var(--border);border-radius:12px;background:var(--surface);box-shadow:var(--shadow-modal,0 16px 48px rgba(0,0,0,.28));color:var(--text);overflow:hidden}
.pmd-head,.pmd-foot{padding:12px 16px;background:var(--chrome);display:flex;align-items:center;gap:10px}.pmd-head{border-bottom:1px solid var(--border)}.pmd-foot{border-top:1px solid var(--border);justify-content:flex-end}
.pmd-total{color:var(--text2);font-size:var(--fs-s)}
.pmd-body{padding:12px 16px;display:flex;flex-direction:column;gap:10px;overflow:auto;min-height:0}
.pmd-body>*{flex-shrink:0}
.pmd-empty{margin:6px 0;color:var(--text2);text-align:center}
.pmd-group{border:1px solid var(--border);border-radius:7px;overflow:hidden}
.pmd-group-head{display:flex;align-items:center;gap:8px;padding:6px 10px;background:var(--chrome)}
.pmd-count,.pmd-sub{color:var(--text2);font-size:var(--fs-s)}
.pmd-flex{flex:1}
.pmd-row{display:flex;align-items:center;gap:6px;padding:6px 10px;border-top:1px solid var(--border);flex-wrap:wrap;min-width:0}
.pmd-name{flex-shrink:0;min-width:64px}
.pmd-sub{flex:1 1 160px;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.pmd-new{border-top:1px dashed var(--border);padding-top:10px;display:flex;flex-direction:column;gap:8px}
.pmd-new-head{color:var(--text2);font-size:var(--fs-s)}
.pmd-new-row{display:flex;gap:8px;flex-wrap:wrap}
.pmd-new-row .btn{flex-shrink:0}
</style>
