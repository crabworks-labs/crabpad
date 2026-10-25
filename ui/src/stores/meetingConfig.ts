/**
 * 会议域配置 store（P7-M6）：会议设置 + 参会人档案，权威在宿主
 * meeting.sqlite3（meetingSettingsGet/Set、meetingProfileSave/Delete 桥命令，
 * settings.json 仅作老数据一次性迁移的播种源）。
 * 保存即生效：宿主 meetingSettingsSet 直改权威缓存并广播全量回包，本 store
 * 以广播为准更新（不乐观改）；档案同模式（保存/删除成功后全量广播）。
 */

import { defineStore } from 'pinia'
import {
  sendMeetingProfileDelete,
  sendMeetingProfileSave,
  sendMeetingProfilesGet,
  sendMeetingSettingsGet,
  sendMeetingSettingsSet,
} from '../bridge/client'
import type {
  MeetingProfilePayload,
  MeetingProfilesResultMessage,
  MeetingSettingsPayload,
  MeetingSettingsResultMessage,
} from '../bridge/protocol'

/** 设置缺省值（形状兜底；宿主协议解析同样逐键兜底，双保险） */
/** 参会人档案按单位分组（纯函数，单测覆盖）：query 非空时先按姓名/单位/职务/联系方式
 * 大小写不敏感子串过滤；组按单位名 zh 序排列（空单位「未填写」组排最后），组内按姓名排序 */
export function groupProfilesByOrg(
  profiles: MeetingProfilePayload[],
  query = '',
): { organization: string; members: MeetingProfilePayload[] }[] {
  const q = query.trim().toLocaleLowerCase()
  const matched = q === ''
    ? profiles
    : profiles.filter((p) => [p.name, p.organization, p.title, p.contact]
      .some((text) => text.toLocaleLowerCase().includes(q)))
  const byOrg = new Map<string, MeetingProfilePayload[]>()
  for (const p of matched) {
    const key = p.organization.trim()
    const list = byOrg.get(key)
    if (list === undefined) byOrg.set(key, [p])
    else list.push(p)
  }
  return [...byOrg.entries()]
    .map(([organization, members]) => ({
      organization,
      members: members.slice().sort((a, b) => a.name.localeCompare(b.name, 'zh')),
    }))
    .sort((a, b) => {
      if (a.organization === '') return 1
      if (b.organization === '') return -1
      return a.organization.localeCompare(b.organization, 'zh')
    })
}

export const MEETING_SETTINGS_DEFAULTS: MeetingSettingsPayload = {
  asrUrl: '',
  asrKey: '',
  asrFormat: 'openai-audio',
  asrModel: 'whisper-1',
  llmUrl: '',
  llmKey: '',
  llmModel: '',
  speaker: false,
  asrLang: 'zh',
  translateLang: 'off',
  minutesNormalize: true,
  storageDir: '',
  local: { enabled: true, engine: 'sherpa', modelType: 'sense-voice', modelPackageId: 'sensevoice-small', hotwords: '', itn: true, exe: '', model: '', port: 18930 },
}

export const useMeetingConfig = defineStore('meetingConfig', {
  state: () => ({
    settings: JSON.parse(JSON.stringify(MEETING_SETTINGS_DEFAULTS)) as MeetingSettingsPayload,
    /** 参会人档案（最近使用优先，宿主排序） */
    profiles: [] as MeetingProfilePayload[],
    /** 宿主回包是否已到（首次打开弹窗前的加载态） */
    loaded: false,
  }),

  actions: {
    /** 拉取设置 + 档案（会议模式打开/设置弹窗打开时调用） */
    load(): void {
      sendMeetingSettingsGet()
      sendMeetingProfilesGet()
    },

    handleSettingsResult(msg: MeetingSettingsResultMessage): void {
      this.settings = msg.settings
      this.loaded = true
    },

    handleProfilesResult(msg: MeetingProfilesResultMessage): void {
      this.profiles = msg.profiles.map((p) => ({ ...p }))
    },

    /** 保存设置（部分补丁；宿主白名单清洗后广播全量） */
    update(patch: Partial<MeetingSettingsPayload>): void {
      sendMeetingSettingsSet(patch)
    },

    /** 参会人档案 upsert（按名唯一；成功后宿主广播全量）。姓名空白拒绝 */
    saveProfile(profile: MeetingProfilePayload): boolean {
      const name = profile.name.trim()
      if (name === '') return false
      sendMeetingProfileSave({
        name,
        organization: profile.organization.trim(),
        title: profile.title.trim(),
        contact: profile.contact.trim(),
      })
      return true
    },

    /** 参会人档案删除（宿主广播对账；不存在静默） */
    deleteProfile(name: string): void {
      sendMeetingProfileDelete(name)
    },

    /** 按名取档案（找不到返回 undefined） */
    profileByName(name: string): MeetingProfilePayload | undefined {
      return this.profiles.find((p) => p.name === name)
    },
  },
})
