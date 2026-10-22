<script setup lang="ts">
/** 会议设置弹窗（P7-M6）：会议域设置从编辑器设置面板独立出来，分类导航。
 * 数据权威 = 宿主 meeting.sqlite3（meetingConfig store ↔ meetingSettings* 桥命令），
 * 保存即生效（宿主直改权威缓存，无需重启）；存储目录变更同时镜像 settings.json
 * （沿用宿主 settingsPut 的历史迁移/记录机制），改动落库等待迁移回包后自动关闭。
 * 分类：语音识别（云端 ASR + 本地引擎 + 引擎状态）/ 纪要生成（大模型）/ 会议存储。 */

import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { onHostMessage, sendPickFolder } from '../bridge/client'
import type { HostMessage, MeetingSettingsPayload } from '../bridge/protocol'
import { t, tf } from '../i18n'
import { useMeeting } from '../meeting/store'
import { useMeetingConfig } from '../stores/meetingConfig'
import { useSettings } from '../stores/settings'

const emit = defineEmits<{ close: [] }>()

const meeting = useMeeting()
const config = useMeetingConfig()
const settings = useSettings()

type NavKey = 'asr' | 'minutes' | 'storage'
const nav = ref<NavKey>('asr')
const navItems: { key: NavKey; label: () => string }[] = [
  { key: 'asr', label: () => t('ms.navAsr') },
  { key: 'minutes', label: () => t('ms.navMinutes') },
  { key: 'storage', label: () => t('ms.navStorage') },
]

/** 草稿（打开瞬间快照；保存 = 差异补丁发宿主） */
function snapshotFrom(s: MeetingSettingsPayload): MeetingSettingsPayload {
  return JSON.parse(JSON.stringify(s)) as MeetingSettingsPayload
}
const snap = snapshotFrom(config.settings)
const draft = reactive(snapshotFrom(config.settings))

/** 宿主回包晚于弹窗打开（首次 load）时同步快照基线 */
watch(
  () => config.settings,
  (s) => {
    if (!snapSealed) {
      Object.assign(snap, snapshotFrom(s))
      Object.assign(draft, snapshotFrom(s))
    }
  },
  { deep: true },
)
let snapSealed = false

/* ---- 本地引擎端口 ---- */
function setLocalPort(v: string): void {
  const n = Math.floor(Number(v))
  draft.local.port = Number.isFinite(n) && n > 0 && n < 65536 ? n : 18930
}

/** 引擎状态行：whisper = 子进程运行中；sherpa = 按片调 CLI 无常驻进程，
 * 随包文件在位（bundled）即视为可用（转写时按需拉起） */
const isLocalEngineUp = computed(() => {
  const st = meeting.localEngine
  if (!st) return false
  const kind = st.kind ?? (draft.local.engine as 'whisper' | 'sherpa')
  return kind === 'sherpa' ? st.bundled : st.running
})

/* ---- 存储目录选择（pickFolder 原生对话框；广播回包按在途标记认领） ---- */
let picking = false
function browseDir(): void {
  if (picking) return
  picking = true
  sendPickFolder()
}
function resetDir(): void {
  draft.storageDir = ''
}
function onMessage(msg: HostMessage): void {
  if (msg.t === 'folderPicked') {
    if (!picking) return // 只认领本弹窗发起的目录选取（其他来源广播不落地）
    picking = false
    if (msg.path !== null) draft.storageDir = msg.path
  } else if (msg.t === 'meetingActionResult' && msg.action === 'settingsSet') {
    savedNotice.value = msg.ok ? null : msg.error ?? t('ms.saveFail')
    if (msg.ok) finishSave()
  }
}

/** 保存结果提示（错误保留展示；成功即关） */
const savedNotice = ref<string | null>(null)

/** 目录变更迁移等待：保存已受理、等宿主迁移回包后自动关闭（沿用 SettingsDialog 语义） */
const migrationPending = ref(false)
let migrationGen: unknown = null
/** 安全闸：宿主在「会议进行中」时会跳过自动迁移、不发任何回包，不能让弹窗死等 */
let migrationTimer: ReturnType<typeof setTimeout> | null = null

function clearMigrationWait(): void {
  if (migrationTimer !== null) {
    clearTimeout(migrationTimer)
    migrationTimer = null
  }
  migrationPending.value = false
}

watch(
  () => meeting.storageMigrationSources,
  (sources) => {
    if (migrationPending.value && sources !== migrationGen) {
      clearMigrationWait()
      closeDialog()
    }
  },
)

const dirty = computed(() => JSON.stringify(draft) !== JSON.stringify(snap))

function finishSave(): void {
  snapSealed = true
  Object.assign(snap, snapshotFrom(draft))
  // A.25 起宿主在**设置落库时自动发起**存储根迁移（老架构 apply_editor_settings
  // 的 changed 语义），所以这里不再以 busy 为前提：目录一变就进等待态，
  // 由迁移回包（成功或失败都会带回 sources）触发关闭。
  // 安全闸 15s：会议进行中宿主会跳过自动迁移且不回包，避免弹窗死等。
  if (dirChangedOnSave) {
    migrationGen = meeting.storageMigrationSources
    migrationPending.value = true
    if (migrationTimer !== null) clearTimeout(migrationTimer)
    migrationTimer = setTimeout(() => {
      migrationTimer = null
      migrationPending.value = false
      closeDialog()
    }, 15000)
    return
  }
  closeDialog()
}

let dirChangedOnSave = false

function save(): void {
  savedNotice.value = null
  const patch: Partial<MeetingSettingsPayload> = {}
  if (draft.asrUrl !== snap.asrUrl) patch.asrUrl = draft.asrUrl.trim()
  if (draft.asrKey !== snap.asrKey) patch.asrKey = draft.asrKey.trim()
  if (draft.asrFormat !== snap.asrFormat) patch.asrFormat = draft.asrFormat
  if (draft.asrModel !== snap.asrModel) patch.asrModel = draft.asrModel.trim()
  if (draft.llmUrl !== snap.llmUrl) patch.llmUrl = draft.llmUrl.trim()
  if (draft.llmKey !== snap.llmKey) patch.llmKey = draft.llmKey.trim()
  if (draft.llmModel !== snap.llmModel) patch.llmModel = draft.llmModel.trim()
  // speaker 开关摘除：openai-audio 无说话人分离、宿主无消费点——可设不生效是死配置
  if (draft.asrLang !== snap.asrLang) patch.asrLang = draft.asrLang
  if (draft.translateLang !== snap.translateLang) patch.translateLang = draft.translateLang
  if (draft.minutesNormalize !== snap.minutesNormalize) patch.minutesNormalize = draft.minutesNormalize
  if (
    draft.local.enabled !== snap.local.enabled || draft.local.engine !== snap.local.engine
    || draft.local.modelType !== snap.local.modelType || draft.local.hotwords !== snap.local.hotwords
    || draft.local.itn !== snap.local.itn
    || draft.local.exe !== snap.local.exe
    || draft.local.model !== snap.local.model || draft.local.port !== snap.local.port
  ) {
    patch.local = { ...draft.local }
  }
  dirChangedOnSave = draft.storageDir !== snap.storageDir
  if (dirChangedOnSave) {
    patch.storageDir = draft.storageDir
    // 镜像 settings.json：沿用宿主 settingsPut 的存储历史记录/自动迁移机制
    settings.applyEditor({ meetingStorageDir: draft.storageDir })
    settings.persistEditor()
  }
  if (Object.keys(patch).length > 0) config.update(patch)
  else finishSave()
}

function closeDialog(): void {
  emit('close')
}

function onKeydown(e: KeyboardEvent): void {
  if (e.key === 'Escape') {
    e.stopPropagation()
    closeDialog()
  }
}

onMounted(() => {
  meeting.pollStatus() // 引擎状态行即时点亮
  window.addEventListener('keydown', onKeydown, true)
  unsub = onHostMessage(onMessage)
})
let unsub: (() => void) | null = null
onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown, true)
  unsub?.()
})
</script>

<template>
  <div class="ms-mask" role="presentation" @mousedown.self="closeDialog">
    <section class="ms-dialog" role="dialog" aria-modal="true" :aria-label="t('ms.title')">
      <header class="ms-head"><strong>{{ t('ms.title') }}</strong></header>
      <div class="ms-body">
        <nav class="ms-nav">
          <button
            v-for="item in navItems"
            :key="item.key"
            type="button"
            class="ms-nav-item"
            :class="{ on: nav === item.key }"
            @click="nav = item.key"
          >{{ item.label() }}</button>
        </nav>

        <div class="ms-panel">
          <!-- 语音识别：云端 + 本地引擎 -->
          <template v-if="nav === 'asr'">
            <h4 class="ms-sub">{{ t('ms.cloudAsr') }}</h4>
            <label class="ms-row">
              <span class="ms-label">{{ t('st.asrUrl') }}</span>
              <input v-model="draft.asrUrl" type="text" placeholder="https://…/v1" spellcheck="false" />
            </label>
            <p class="ms-hint">{{ t('st.asrUrlHint') }}</p>
            <label class="ms-row">
              <span class="ms-label">{{ t('st.asrKey') }}</span>
              <input v-model="draft.asrKey" type="password" :placeholder="t('st.keyPlaceholder')" spellcheck="false" />
            </label>
            <label class="ms-row">
              <span class="ms-label">{{ t('st.asrModel') }}</span>
              <input v-model="draft.asrModel" type="text" placeholder="whisper-1" spellcheck="false" />
            </label>
            <label class="ms-row">
              <span class="ms-label">{{ t('st.asrFormat') }}</span>
              <select v-model="draft.asrFormat" class="ms-select">
                <option value="openai-audio">openai-audio</option>
                <option value="whisper-cpp">whisper-cpp</option>
              </select>
            </label>
            <p class="ms-hint">{{ t('st.asrFormatHint') }}</p>
            <label class="ms-row">
              <span class="ms-label">{{ t('st.asrLang') }}</span>
              <select v-model="draft.asrLang" class="ms-select">
                <option value="auto">{{ t('st.asrLangAuto') }}</option>
                <option value="zh">{{ t('st.asrLangZh') }}</option>
                <option value="en">{{ t('st.asrLangEn') }}</option>
              </select>
            </label>
            <p class="ms-hint">{{ t('st.asrLangHint') }}</p>

            <h4 class="ms-sub">{{ t('st.localAsr') }}</h4>
            <label class="ms-row">
              <span class="ms-label">{{ t('st.localEngine') }}</span>
              <select v-model="draft.local.engine" class="ms-select">
                <option value="whisper">{{ t('st.localEngineWhisper') }}</option>
                <option value="sherpa">{{ t('st.localEngineSherpa') }}</option>
              </select>
            </label>
            <p class="ms-hint">{{ draft.local.engine === 'sherpa' ? t('st.localEngineSherpaHint') : t('st.localEngineWhisperHint') }}</p>
            <template v-if="draft.local.engine === 'sherpa'">
              <label class="ms-row">
                <span class="ms-label">{{ t('st.sherpaModelType') }}</span>
                <select v-model="draft.local.modelType" class="ms-select">
                  <option value="sense-voice">{{ t('st.sherpaModelSenseVoice') }}</option>
                  <option value="fire-red-ctc">{{ t('st.sherpaModelFireRed') }}</option>
                  <option value="qwen3-asr">{{ t('st.sherpaModelQwen3') }}</option>
                </select>
              </label>
              <p class="ms-hint">{{ t('st.sherpaModelHint') }}</p>
              <label v-if="draft.local.modelType === 'qwen3-asr'" class="ms-row">
                <span class="ms-label">{{ t('st.sherpaHotwords') }}</span>
                <input v-model="draft.local.hotwords" type="text" :placeholder="t('st.sherpaHotwordsPh')" spellcheck="false" />
              </label>
              <p v-if="draft.local.modelType === 'qwen3-asr'" class="ms-hint">{{ t('st.sherpaHotwordsHint') }}</p>
              <div v-if="draft.local.modelType === 'sense-voice'" class="ms-row">
                <span class="ms-label">{{ t('st.sherpaItn') }}</span>
                <button
                  type="button"
                  class="toggle"
                  :class="{ on: draft.local.itn }"
                  :title="draft.local.itn ? t('st.on') : t('st.off')"
                  @click="draft.local.itn = !draft.local.itn"
                ></button>
              </div>
              <p v-if="draft.local.modelType === 'sense-voice'" class="ms-hint">{{ t('st.sherpaItnHint') }}</p>
            </template>
            <div class="ms-row">
              <span class="ms-label">{{ t('st.localAsrEnable') }}</span>
              <button
                type="button"
                class="toggle"
                :class="{ on: draft.local.enabled }"
                :title="draft.local.enabled ? t('st.on') : t('st.off')"
                @click="draft.local.enabled = !draft.local.enabled"
              ></button>
            </div>
            <p class="ms-hint">{{ t('st.localAsrEnableHint') }}</p>
            <div class="ms-row">
              <span class="ms-label">{{ t('st.localAsrStatus') }}</span>
              <span
                class="ms-engine"
                :class="{ ok: isLocalEngineUp, warn: !isLocalEngineUp }"
              >{{ isLocalEngineUp ? t('st.localAsrRunning') : meeting.localEngine?.bundled ? t('st.localAsrBundled') : t('st.localAsrMissing') }}</span>
            </div>
            <label class="ms-row">
              <span class="ms-label">{{ t('st.localAsrExe') }}</span>
              <input v-model="draft.local.exe" type="text" spellcheck="false" />
            </label>
            <label class="ms-row">
              <span class="ms-label">{{ t('st.localAsrModel') }}</span>
              <input v-model="draft.local.model" type="text" spellcheck="false" />
            </label>
            <label v-if="draft.local.engine === 'whisper'" class="ms-row">
              <span class="ms-label">{{ t('st.localAsrPort') }}</span>
              <input :value="draft.local.port" type="text" spellcheck="false" @change="setLocalPort(($event.target as HTMLInputElement).value)" />
            </label>
          </template>

          <!-- 纪要生成：大模型 + 说话人分离 -->
          <template v-else-if="nav === 'minutes'">
            <label class="ms-row">
              <span class="ms-label">{{ t('st.llmUrl') }}</span>
              <input v-model="draft.llmUrl" type="text" placeholder="https://…/v1" spellcheck="false" />
            </label>
            <p class="ms-hint">{{ t('st.llmUrlHint') }}</p>
            <label class="ms-row">
              <span class="ms-label">{{ t('st.llmKey') }}</span>
              <input v-model="draft.llmKey" type="password" :placeholder="t('st.keyPlaceholder')" spellcheck="false" />
            </label>
            <label class="ms-row">
              <span class="ms-label">{{ t('st.llmModel') }}</span>
              <input v-model="draft.llmModel" type="text" :placeholder="t('st.llmModelPlaceholder')" spellcheck="false" />
            </label>
            <label class="ms-row">
              <span class="ms-label">{{ t('st.translateLang') }}</span>
              <select v-model="draft.translateLang" class="ms-select">
                <option value="off">{{ t('st.translateLangOff') }}</option>
                <option value="zh">{{ t('st.translateLangZh') }}</option>
                <option value="en">{{ t('st.translateLangEn') }}</option>
              </select>
            </label>
            <p class="ms-hint">{{ t('st.translateLangHint') }}</p>
            <div class="ms-row">
              <span class="ms-label">{{ t('st.minutesNormalize') }}</span>
              <button
                type="button"
                class="toggle"
                :class="{ on: draft.minutesNormalize }"
                :title="draft.minutesNormalize ? t('st.on') : t('st.off')"
                @click="draft.minutesNormalize = !draft.minutesNormalize"
              ></button>
            </div>
            <p class="ms-hint">{{ t('st.minutesNormalizeHint') }}</p>
          </template>

          <!-- 会议存储：目录 + 档案管理 -->
          <template v-else>
            <label class="ms-row">
              <span class="ms-label">{{ t('st.meetingDir') }}</span>
              <input :value="draft.storageDir || t('st.default')" type="text" readonly :title="draft.storageDir || t('st.meetingDirHint')" />
              <button type="button" class="btn" @click="browseDir">{{ t('common.browse') }}</button>
              <button type="button" class="btn" :disabled="draft.storageDir === ''" @click="resetDir">{{ t('st.meetingDirReset') }}</button>
            </label>
            <p class="ms-hint">{{ t('st.meetingDirHint') }}</p>
            <template v-if="meeting.storageMigrationBusy || meeting.storageMigrationSources.length > 0">
              <div class="ms-row">
                <span class="ms-label"></span>
                <span class="ms-hint">{{ tf('st.migSources', meeting.storageMigrationSources.length) }}</span>
                <button
                  v-if="meeting.storageMigrationRetryable && !meeting.storageMigrationBusy"
                  type="button"
                  class="btn"
                  @click="meeting.migrateStorage()"
                >{{ t('st.migRetry') }}</button>
              </div>
              <div v-for="source in meeting.storageMigrationSources" :key="source.source" class="ms-row">
                <span class="ms-label"></span>
                <span class="ms-hint" :class="{ fail: source.error !== null }">{{ source.error ?? (source.deleted ? t('st.migSourceOk') : t('st.migSourceKept')) }}</span>
              </div>
            </template>

          </template>
        </div>
      </div>
      <footer class="ms-foot">
        <span v-if="savedNotice !== null" class="ms-error">{{ savedNotice }}</span>
        <span v-else-if="migrationPending" class="ms-hint">{{ t('st.migPendingNote') }}</span>
        <span class="ms-spacer"></span>
        <span v-if="dirty && savedNotice === null && !migrationPending" class="ms-hint">{{ t('ms.unsaved') }}</span>
        <button type="button" class="btn" @click="closeDialog">{{ t('common.cancel') }}</button>
        <button type="button" class="btn primary" :disabled="!dirty" @click="save">{{ t('common.save') }}</button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.ms-mask{position:absolute;inset:0;z-index:60;display:grid;place-items:start center;padding-top:var(--dialog-top);background:rgba(0,0,0,.34)}
.ms-dialog{width:min(760px,calc(100% - 40px));max-height:calc(100% - var(--dialog-top) - 20px);display:flex;flex-direction:column;border:1px solid var(--border);border-radius:8px;background:var(--surface);box-shadow:0 16px 48px rgba(0,0,0,.28);color:var(--text)}
.ms-head{padding:12px 16px;background:var(--chrome);border-bottom:1px solid var(--border)}
.ms-body{display:grid;grid-template-columns:150px 1fr;min-height:0;flex:1}
.ms-nav{border-right:1px solid var(--border);background:var(--chrome);padding:8px 6px;display:flex;flex-direction:column;gap:2px}
.ms-nav-item{border:0;background:transparent;color:var(--text2);text-align:left;padding:7px 12px;border-radius:5px;cursor:pointer;font-size:var(--fs-m)}
.ms-nav-item:hover{background:var(--hover);color:var(--text)}
.ms-nav-item.on{background:var(--hover2);color:var(--text);font-weight:600}
.ms-panel{padding:14px 16px;overflow:auto;display:flex;flex-direction:column;gap:9px;min-width:0}
/* 对话框限高时禁止行被压缩（shrink 会造成行间视觉重叠） */
.ms-panel>*{flex-shrink:0}
.ms-sub{margin:6px 0 0;font-size:var(--fs-m);color:var(--text);border-bottom:1px solid var(--border);padding-bottom:5px}
.ms-row{display:flex;align-items:center;gap:8px;min-height:28px;flex-wrap:wrap}
.ms-label{width:130px;flex-shrink:0;color:var(--text2);font-size:var(--fs-s)}
.ms-panel input,.ms-select{flex:1 1 200px;min-width:0;border:1px solid var(--border);border-radius:4px;background:var(--surface);color:var(--text);padding:5px 8px;font:inherit}
.ms-panel input:focus,.ms-select:focus{outline:1px solid var(--accent)}
.ms-hint{margin:0;color:var(--text2);font-size:var(--fs-s);line-height:1.5}
.ms-hint.fail{color:#c46a6a}
.ms-engine{font-size:var(--fs-s);color:var(--text2)}
.ms-engine.ok{color:#4f9d58}
.ms-engine.warn{color:#c9a13c}
.ms-foot{padding:10px 16px;background:var(--chrome);border-top:1px solid var(--border);display:flex;align-items:center;gap:8px}
.ms-spacer{flex:1}
.ms-error{color:#c46a6a;font-size:var(--fs-s)}
.toggle{width:34px;height:19px;border-radius:999px;border:1px solid var(--border);background:var(--hover);position:relative;cursor:pointer;padding:0}
.toggle::after{content:'';position:absolute;top:2px;left:2px;width:13px;height:13px;border-radius:50%;background:var(--text2);transition:left .15s}
.toggle.on{background:var(--accent);border-color:var(--accent)}
.toggle.on::after{left:17px;background:#fff}
@media(max-width:640px){.ms-body{grid-template-columns:1fr}.ms-nav{flex-direction:row;border-right:0;border-bottom:1px solid var(--border)}.ms-label{width:100%}}
</style>
