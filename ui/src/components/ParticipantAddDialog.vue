<script setup lang="ts">
/** 添加参会人弹窗（新建会议流程）：从会议首页档案库按单位分组点选加入本场会议，
 * 或填写表单新建参会人（入库档案 + 加入本场会议一步完成）。
 * 权威 = 宿主 meeting.sqlite3（meetingConfig store 广播对账）；本场会议已选
 * 名单在 meeting store participants（按名去重由 addParticipantProfile 把关）。
 * 「添加」= naive `AppButton`；档案条目（`.pad-member` 姓名+副行+已添加角标）
 * 是列表项控件，不套 `n-button` 的等高单行壳，仍走 chrome 样式。 */

import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import AppInput from './AppInput.vue'
import { AppButton } from './native'
import { InputRules } from './appInputRules'
import type { MeetingProfilePayload } from '../bridge/protocol'
import { participantTooltip, useMeeting } from '../meeting/store'
import { groupProfilesByOrg, useMeetingConfig } from '../stores/meetingConfig'
import { confirmBox } from '../msgbox'
import { t } from '../i18n'

const emit = defineEmits<{ close: [] }>()
const meeting = useMeeting()
const config = useMeetingConfig()

const query = ref('')
const groups = computed(() => groupProfilesByOrg(config.profiles, query.value))
type InputHandle = { validate: () => boolean }
const nameInput = ref<InputHandle | null>(null)
const contactInput = ref<InputHandle | null>(null)
/** 新建表单（保存入库 + 加入本场会议；成功后保留弹窗便于连续录入） */
const form = reactive({ name: '', organization: '', title: '', contact: '' })

function inMeeting(name: string): boolean {
  return meeting.participants.some((p) => p.name === name)
}
function pick(profile: MeetingProfilePayload): void {
  meeting.addParticipantProfile(profile)
}
async function addNew(): Promise<void> {
  const profile = { ...form }
  const nameOk = nameInput.value?.validate() ?? profile.name.trim() !== ''
  const contactOk = contactInput.value?.validate() ?? InputRules.phone.validate(profile.contact) === true
  if (!nameOk || !contactOk) return
  // 同名档案按名唯一 upsert：覆盖前确认（此前旧单位/职务/联系方式被静默清掉）
  const existing = config.profiles.find((p) => p.name === profile.name.trim())
  if (existing !== undefined) {
    const ok = await confirmBox(t('meeting.pmOverwriteConfirm').replace('{0}', existing.name), {
      kind: 'warn',
    })
    if (!ok) return
  }
  if (!config.saveProfile(profile)) return
  meeting.addParticipantProfile(profile)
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
  <div class="pad-mask" role="presentation" @mousedown.self="emit('close')">
    <section class="pad-dialog" role="dialog" aria-modal="true" :aria-label="t('meeting.pickTitle')">
      <header class="pad-head"><strong>{{ t('meeting.pickTitle') }}</strong><span v-if="meeting.participants.length" class="pad-total">{{ meeting.participants.map((p) => p.name).join('、') }}</span></header>
      <div class="pad-body">
        <AppInput v-model="query" class="ai-block" :placeholder="t('meeting.pmSearch')" />
        <p v-if="groups.length === 0" class="pad-empty">{{ query.trim() === '' ? t('meeting.pmEmpty') : t('meeting.participantHistoryEmpty') }}</p>
        <section v-for="group in groups" :key="group.organization" class="pad-group">
          <div class="pad-group-head">{{ orgLabel(group.organization) }}</div>
          <button
            v-for="p in group.members"
            :key="p.name"
            type="button"
            class="pad-member"
            :class="{ on: inMeeting(p.name) }"
            :title="participantTooltip(p)"
            :disabled="inMeeting(p.name)"
            @click="pick(p)"
          ><strong>{{ p.name }}</strong><small>{{ subText(p) }}</small><span v-if="inMeeting(p.name)" class="pad-added">{{ t('meeting.pickAdded') }}</span></button>
        </section>
        <div class="pad-new">
          <div class="pad-new-head">{{ t('meeting.pickNew') }}</div>
          <div class="pad-new-row">
            <AppInput ref="nameInput" v-model="form.name" class="ai-grow" :placeholder="t('meeting.participantName')" :rule="InputRules.required" @enter="addNew" />
            <AppButton class="pad-add" type="primary" :disabled="form.name.trim() === ''" @click="addNew">{{ t('meeting.participantAdd') }}</AppButton>
          </div>
          <div class="pad-new-row">
            <AppInput v-model="form.organization" class="ai-grow" :placeholder="t('meeting.participantOrganization')" />
            <AppInput v-model="form.title" class="ai-grow" :placeholder="t('meeting.participantTitle')" />
            <AppInput ref="contactInput" v-model="form.contact" class="ai-grow" :placeholder="t('meeting.participantContact')" :rule="InputRules.phone" />
          </div>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.pad-mask{position:absolute;inset:0;z-index:70;display:flex;align-items:flex-start;justify-content:center;padding-top:var(--dialog-top);background:rgba(0,0,0,.34)}
.pad-dialog{width:520px;max-width:calc(100vw - 48px);max-height:calc(100vh - var(--dialog-top) - 20px);display:flex;flex-direction:column;border:1px solid var(--border);border-radius:12px;background:var(--surface);box-shadow:var(--shadow-modal,0 16px 48px rgba(0,0,0,.28));color:var(--text);overflow:hidden}
.pad-head{padding:14px 16px 4px;display:flex;align-items:baseline;gap:10px}
.pad-total{color:var(--text2);font-size:var(--fs-s);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;min-width:0;margin-left:auto}
.pad-body{padding:8px 16px 14px;display:flex;flex-direction:column;gap:10px;overflow:auto;min-height:0}
.pad-body>*{flex-shrink:0}
.pad-empty{margin:6px 0;color:var(--text2);text-align:center}
.pad-group{display:flex;flex-direction:column}
.pad-group-head{padding:2px 2px;color:var(--text2);font-size:var(--fs-s)}
.pad-member{display:flex;align-items:center;gap:10px;border:0;border-radius:6px;padding:7px 8px;background:transparent;color:var(--text);text-align:left;cursor:pointer}
.pad-member:hover{background:var(--hover)}
.pad-member.on{cursor:default;color:var(--text2)}
.pad-member:not(.on):hover{background:var(--hover)}
.pad-member strong{flex-shrink:0;min-width:64px}
.pad-member small{color:var(--text2);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;flex:1;min-width:0}
.pad-added{flex-shrink:0;color:var(--text2);font-size:var(--fs-s)}
.pad-new{border-top:1px solid var(--border);padding-top:10px;display:flex;flex-direction:column;gap:8px}
.pad-new-head{color:var(--text2);font-size:var(--fs-s)}
.pad-new-row{display:flex;gap:8px;flex-wrap:wrap}
.pad-new-row .pad-add{flex-shrink:0}
</style>
