<script setup lang="ts">
/** 添加参会人弹窗（新建会议流程）：从会议首页档案库按单位分组点选加入本场会议，
 * 或填写表单新建参会人（入库档案 + 加入本场会议一步完成）。
 * 权威 = 宿主 meeting.sqlite3（meetingConfig store 广播对账）；本场会议已选
 * 名单在 meeting store participants（按名去重由 addParticipantProfile 把关）。 */

import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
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
  if (profile.name.trim() === '') return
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
        <input v-model="query" class="pad-search" type="text" :placeholder="t('meeting.pmSearch')" spellcheck="false" />
        <p v-if="groups.length === 0" class="pad-empty">{{ query.trim() === '' ? t('meeting.pmEmpty') : t('meeting.participantHistoryEmpty') }}</p>
        <section v-for="group in groups" :key="group.organization" class="pad-group">
          <div class="pad-group-head"><strong>{{ orgLabel(group.organization) }}</strong><span class="pad-count">{{ group.members.length }}</span></div>
          <div class="pad-members">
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
          </div>
        </section>
        <div class="pad-new">
          <div class="pad-new-head">{{ t('meeting.pickNew') }}</div>
          <div class="pad-new-row">
            <input v-model="form.name" type="text" :placeholder="t('meeting.participantName')" spellcheck="false" />
            <input v-model="form.organization" type="text" :placeholder="t('meeting.participantOrganization')" spellcheck="false" />
            <input v-model="form.title" type="text" :placeholder="t('meeting.participantTitle')" spellcheck="false" />
            <input v-model="form.contact" type="text" :placeholder="t('meeting.participantContact')" spellcheck="false" @keydown.enter="addNew" />
            <button class="btn primary" type="button" :disabled="form.name.trim() === ''" @click="addNew">{{ t('meeting.participantAdd') }}</button>
          </div>
        </div>
      </div>
      <footer class="pad-foot">
        <button class="btn primary" type="button" @click="emit('close')">{{ t('common.close') }}</button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.pad-mask{position:absolute;inset:0;z-index:70;display:grid;place-items:start center;padding-top:var(--dialog-top);background:rgba(0,0,0,.34)}
.pad-dialog{width:min(560px,calc(100% - 40px));max-height:calc(100% - var(--dialog-top) - 20px);display:flex;flex-direction:column;border:1px solid var(--border);border-radius:8px;background:var(--surface);box-shadow:0 16px 48px rgba(0,0,0,.28);color:var(--text)}
.pad-head,.pad-foot{padding:12px 16px;background:var(--chrome);display:flex;align-items:center;gap:10px}.pad-head{border-bottom:1px solid var(--border)}.pad-foot{border-top:1px solid var(--border);justify-content:flex-end}
.pad-total{color:var(--text2);font-size:var(--fs-s);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;min-width:0}
.pad-body{padding:12px 16px;display:flex;flex-direction:column;gap:10px;overflow:auto;min-height:0}
.pad-body>*{flex-shrink:0}
.pad-search{border:1px solid var(--border);border-radius:5px;background:var(--surface);color:var(--text);padding:6px 9px;font:inherit}
.pad-search:focus{outline:1px solid var(--accent)}
.pad-empty{margin:6px 0;color:var(--text2);text-align:center}
.pad-group{border:1px solid var(--border);border-radius:7px;overflow:hidden}
.pad-group-head{display:flex;align-items:center;gap:8px;padding:6px 10px;background:var(--chrome)}
.pad-count{color:var(--text2);font-size:var(--fs-s)}
.pad-members{display:flex;flex-direction:column}
.pad-member{display:flex;align-items:center;gap:10px;border:0;border-top:1px solid var(--border);padding:7px 10px;background:transparent;color:var(--text);text-align:left;cursor:pointer}
.pad-group-head+.pad-members .pad-member:first-child{border-top:0}
.pad-member:hover{background:var(--hover)}
.pad-member.on{cursor:default;color:var(--text2)}
.pad-member:not(.on):hover{background:var(--hover)}
.pad-member strong{flex-shrink:0;min-width:64px}
.pad-member small{color:var(--text2);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;flex:1;min-width:0}
.pad-added{flex-shrink:0;color:var(--text2);font-size:var(--fs-s)}
.pad-new{border-top:1px dashed var(--border);padding-top:8px}
.pad-new-head{color:var(--text2);font-size:var(--fs-s);margin-bottom:6px}
.pad-new-row{display:flex;gap:6px;flex-wrap:wrap}
.pad-new-row input{flex:1 1 110px;min-width:0;border:1px solid var(--border);border-radius:4px;background:var(--surface);color:var(--text);padding:6px 8px;font:inherit}
.pad-new-row input:focus{outline:1px solid var(--accent)}
</style>
