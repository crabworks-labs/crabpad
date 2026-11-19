<script setup lang="ts">
/** 会议设置弹窗（P7-M6）：会议域设置从编辑器设置面板独立出来，分类导航。
 * 数据权威 = 宿主 meeting.sqlite3（meetingConfig store ↔ meetingSettings* 桥命令），
 * 保存即生效（宿主直改权威缓存，无需重启）；存储目录变更同时镜像 settings.json
 * （沿用宿主 settingsPut 的历史迁移/记录机制），改动落库等待迁移回包后自动关闭。
 * 分类：语音识别（云端 ASR + 本地引擎 + 引擎状态）/ 纪要生成（大模型）/ 会议存储。
 * 开关为 naive `AppSwitch`（`n-switch`，取值经 `v-model:value`），动作/页脚按钮
 * 为 naive `AppButton`（着色取 `n-button` 规则）；分类导航仍是 chrome 样式。 */

import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import AppInput from '../components/AppInput.vue'
import { AppButton, AppSelect, AppSwitch } from '../components/native'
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

/** 识别引擎格式下拉（naive NSelect options 形态；与后端引擎键一致，不走 i18n） */
const ASR_FORMAT_OPTIONS = [
  { value: 'openai-audio', label: 'openai-audio' },
  { value: 'whisper-cpp', label: 'whisper-cpp' },
]
/** 识别语种下拉（label 走 i18n，随语言切换重算） */
const asrLangOptions = computed(() => [
  { value: 'auto', label: t('st.asrLangAuto') },
  { value: 'zh', label: t('st.asrLangZh') },
  { value: 'en', label: t('st.asrLangEn') },
])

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

/** 引擎状态行（2026-10-24 内嵌引擎语义）：running = 实例就绪/作业在途；
 * bundled 仅表示随包资产在场（stat 级），不等于哈希校验通过或已装载 */
const isLocalEngineUp = computed(() => {
  const st = meeting.localEngine
  return st !== null && st.running
})

/** 当前包 id 展示（localEngine 上报优先，其次草稿配置） */
const enginePackageText = computed(() => {
  const st = meeting.localEngine
  const id = st?.packageId ?? draft.local.modelPackageId
  return id === '' ? '' : ` · ${id}`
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

/** 本构建能力（宿主上报；缺位 = 旧宿主，按包含处理）。
 * 没有 ASR/LLM 运行时，这两页的字段全是死配置——整页收起只留说明，绝不显示
 * 「未检测到引擎，将回退云端/手填路径」这类本构建兑现不了的承诺。 */
const asrSupported = computed(() => meeting.localEngine?.supported !== false)
const llmSupported = computed(() => meeting.llmSupported)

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
            <template v-if="asrSupported">
              <h4 class="ms-sub">{{ t('ms.cloudAsr') }}</h4>
              <label class="ms-row">
                <span class="ms-label">{{ t('st.asrUrl') }}</span>
                <AppInput v-model="draft.asrUrl" class="ai-grow" placeholder="https://…/v1" />
              </label>
              <p class="ms-hint">{{ t('st.asrUrlHint') }}</p>
              <label class="ms-row">
                <span class="ms-label">{{ t('st.asrKey') }}</span>
                <AppInput v-model="draft.asrKey" class="ai-grow" type="password" :placeholder="t('st.keyPlaceholder')" />
              </label>
              <label class="ms-row">
                <span class="ms-label">{{ t('st.asrModel') }}</span>
                <AppInput v-model="draft.asrModel" class="ai-grow" placeholder="whisper-1" />
              </label>
              <label class="ms-row">
                <span class="ms-label">{{ t('st.asrFormat') }}</span>
                <AppSelect v-model:value="draft.asrFormat" class="ai-grow" :options="ASR_FORMAT_OPTIONS" />
              </label>
              <p class="ms-hint">{{ t('st.asrFormatHint') }}</p>
              <label class="ms-row">
                <span class="ms-label">{{ t('st.asrLang') }}</span>
                <AppSelect v-model:value="draft.asrLang" class="ai-grow" :options="asrLangOptions" />
              </label>
              <p class="ms-hint">{{ t('st.asrLangHint') }}</p>

              <h4 class="ms-sub">{{ t('st.localAsr') }}</h4>
              <label class="ms-row">
                <span class="ms-label">{{ t('st.localEngine') }}</span>
                <AppSelect v-model="draft.local.engine" class="ai-grow">
                  <option value="whisper">{{ t('st.localEngineWhisper') }}</option>
                  <option value="sherpa">{{ t('st.localEngineSherpa') }}</option>
                </AppSelect>
              </label>
              <p class="ms-hint">{{ draft.local.engine === 'sherpa' ? t('st.localEngineSherpaHint') : t('st.localEngineWhisperHint') }}</p>
              <template v-if="draft.local.engine === 'sherpa'">
                <label class="ms-row">
                  <span class="ms-label">{{ t('st.sherpaModelType') }}</span>
                  <AppSelect v-model="draft.local.modelType" class="ai-grow">
                    <option value="sense-voice">{{ t('st.sherpaModelSenseVoice') }}</option>
                    <option value="fire-red-ctc">{{ t('st.sherpaModelFireRed') }}</option>
                    <option value="qwen3-asr">{{ t('st.sherpaModelQwen3') }}</option>
                  </AppSelect>
                </label>
                <p class="ms-hint">{{ t('st.sherpaModelHint') }}</p>
                <label v-if="draft.local.modelType === 'qwen3-asr'" class="ms-row">
                  <span class="ms-label">{{ t('st.sherpaHotwords') }}</span>
                  <AppInput v-model="draft.local.hotwords" class="ai-grow" :placeholder="t('st.sherpaHotwordsPh')" />
                </label>
                <p v-if="draft.local.modelType === 'qwen3-asr'" class="ms-hint">{{ t('st.sherpaHotwordsHint') }}</p>
                <div v-if="draft.local.modelType === 'sense-voice'" class="ms-row">
                  <span class="ms-label">{{ t('st.sherpaItn') }}</span>
                  <AppSwitch
                    v-model:value="draft.local.itn"
                    :title="draft.local.itn ? t('st.on') : t('st.off')"
                  />
                </div>
                <p v-if="draft.local.modelType === 'sense-voice'" class="ms-hint">{{ t('st.sherpaItnHint') }}</p>
              </template>
              <div class="ms-row">
                <span class="ms-label">{{ t('st.localAsrEnable') }}</span>
                <AppSwitch
                  v-model:value="draft.local.enabled"
                  :title="draft.local.enabled ? t('st.on') : t('st.off')"
                />
              </div>
              <p class="ms-hint">{{ t('st.localAsrEnableHint') }}</p>
              <p v-if="draft.local.engine === 'whisper'" class="ms-hint">{{ t('st.localEngineWhisperUnsupported') }}</p>
              <div class="ms-row">
                <span class="ms-label">{{ t('st.localAsrStatus') }}</span>
                <span
                  class="ms-engine"
                  :class="{ ok: isLocalEngineUp, warn: !isLocalEngineUp }"
                >{{ isLocalEngineUp ? t('st.localAsrRunning') : meeting.localEngine?.bundled ? t('st.localAsrBundled') : t('st.localAsrMissing') }}{{ enginePackageText }}</span>
              </div>
              <p v-if="!isLocalEngineUp && meeting.localEngine?.missing" class="ms-hint">{{ meeting.localEngine.missing }}</p>
              <label class="ms-row">
                <span class="ms-label">{{ t('st.localAsrExe') }}</span>
                <AppInput v-model="draft.local.exe" class="ai-grow" />
              </label>
              <label class="ms-row">
                <span class="ms-label">{{ t('st.localAsrModel') }}</span>
                <AppInput v-model="draft.local.model" class="ai-grow" />
              </label>
              <label v-if="draft.local.engine === 'whisper'" class="ms-row">
                <span class="ms-label">{{ t('st.localAsrPort') }}</span>
                <input class="ms-legacy-input" :value="draft.local.port" type="text" spellcheck="false" @change="setLocalPort(($event.target as HTMLInputElement).value)" />
              </label>
            </template>
            <template v-else>
              <h4 class="ms-sub">{{ t('ms.navAsr') }}</h4>
              <p class="ms-hint">{{ t('ms.asrUnsupported') }}</p>
            </template>
          </template>

          <!-- 纪要生成：大模型 + 说话人分离 -->
          <template v-else-if="nav === 'minutes'">
            <template v-if="llmSupported">
              <label class="ms-row">
                <span class="ms-label">{{ t('st.llmUrl') }}</span>
                <AppInput v-model="draft.llmUrl" class="ai-grow" placeholder="https://…/v1" />
              </label>
              <p class="ms-hint">{{ t('st.llmUrlHint') }}</p>
              <label class="ms-row">
                <span class="ms-label">{{ t('st.llmKey') }}</span>
                <AppInput v-model="draft.llmKey" class="ai-grow" type="password" :placeholder="t('st.keyPlaceholder')" />
              </label>
              <label class="ms-row">
                <span class="ms-label">{{ t('st.llmModel') }}</span>
                <AppInput v-model="draft.llmModel" class="ai-grow" :placeholder="t('st.llmModelPlaceholder')" />
              </label>
              <label class="ms-row">
                <span class="ms-label">{{ t('st.translateLang') }}</span>
                <AppSelect v-model="draft.translateLang" class="ai-grow">
                  <option value="off">{{ t('st.translateLangOff') }}</option>
                  <option value="zh">{{ t('st.translateLangZh') }}</option>
                  <option value="en">{{ t('st.translateLangEn') }}</option>
                </AppSelect>
              </label>
              <p class="ms-hint">{{ t('st.translateLangHint') }}</p>
              <div class="ms-row">
                <span class="ms-label">{{ t('st.minutesNormalize') }}</span>
                <AppSwitch
                  v-model:value="draft.minutesNormalize"
                  :title="draft.minutesNormalize ? t('st.on') : t('st.off')"
                />
              </div>
              <p class="ms-hint">{{ t('st.minutesNormalizeHint') }}</p>
            </template>
            <template v-else>
              <p class="ms-hint">{{ t('ms.llmUnsupported') }}</p>
            </template>
          </template>

          <!-- 会议存储：目录 + 档案管理 -->
          <template v-else>
            <label class="ms-row">
              <span class="ms-label">{{ t('st.meetingDir') }}</span>
              <input class="ms-legacy-input" :value="draft.storageDir || t('st.default')" type="text" readonly :title="draft.storageDir || t('st.meetingDirHint')" />
              <AppButton @click="browseDir">{{ t('common.browse') }}</AppButton>
              <AppButton :disabled="draft.storageDir === ''" @click="resetDir">{{ t('st.meetingDirReset') }}</AppButton>
            </label>
            <p class="ms-hint">{{ t('st.meetingDirHint') }}</p>
            <template v-if="meeting.storageMigrationBusy || meeting.storageMigrationSources.length > 0">
              <div class="ms-row">
                <span class="ms-label"></span>
                <span class="ms-hint">{{ tf('st.migSources', meeting.storageMigrationSources.length) }}</span>
                <AppButton
                  v-if="meeting.storageMigrationRetryable && !meeting.storageMigrationBusy"
                  @click="meeting.migrateStorage()"
                >{{ t('st.migRetry') }}</AppButton>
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
        <AppButton @click="closeDialog">{{ t('common.cancel') }}</AppButton>
        <AppButton type="primary" :disabled="!dirty" @click="save">{{ t('common.save') }}</AppButton>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.ms-mask{position:absolute;inset:0;z-index:60;display:flex;flex-direction:column;align-items:center;padding-top:var(--dialog-top);padding-bottom:10px;background:rgba(0,0,0,.34)}
/* 限高**不能**用 max-height：`.ms-mask` 绝对定位在 `.meeting-home`
 * （overflow:hidden，起于 chrome 之下）内，而 CSS 层对 `calc()` 里的 `%` 按
 * **视口**近似求值（cssrules.rs `Viewport` 注释）——`calc(100% - 20px)` 会变成
 * 固定 700px，仍越过会议区底边（200% DPI 1080x720 实测：footer 与「本地端口」
 * 行不可见且面板不滚）。故改由**弹性容器收缩**定高：遮罩是定高的 column flex，
 * 弹窗 base = 内容高、`min-height:0` + overflow:hidden 允许被压到容器内容盒，
 * 面板（.ms-panel overflow:auto）随之真正滚动。`padding-bottom` 留出底边余量。 */
.ms-dialog{width:760px;max-width:calc(100vw - 48px);min-height:0;flex-shrink:1;display:flex;flex-direction:column;border:1px solid var(--border);border-radius:12px;background:var(--surface);box-shadow:var(--shadow-modal,0 16px 48px rgba(0,0,0,.28));color:var(--text);overflow:hidden}
.ms-head{padding:12px 16px;background:var(--chrome);border-bottom:1px solid var(--border);flex-shrink:0}
/* 不定高的列容器里给 `.ms-body` 写 `flex:1`，其 basis 是 0%：Taffy 照字面算 ⇒ 本行内容
 * 对父高度贡献 0，弹窗正文整片塌掉（浏览器对「不定高 + 百分比 basis」有特例，V 线
 * 没有）。故按内容撑开，靠 `.ms-dialog` 的 max-height + 默认 shrink 收口，与
 * `.modal-body` 同构。 */
.ms-body{display:flex;min-height:0}
.ms-nav{width:150px;flex-shrink:0;border-right:1px solid var(--border);background:var(--chrome);padding:8px 6px;display:flex;flex-direction:column;gap:2px}
.ms-nav-item{border:0;background:transparent;color:var(--text2);text-align:left;padding:7px 12px;border-radius:5px;cursor:pointer;font-size:var(--fs-m)}
.ms-nav-item:hover{background:var(--hover);color:var(--text)}
.ms-nav-item.on{background:var(--hover2);color:var(--text);font-weight:600}
.ms-panel{padding:14px 16px;overflow:auto;display:flex;flex-direction:column;gap:9px;min-width:0;flex:1}
/* 对话框限高时禁止行被压缩（shrink 会造成行间视觉重叠） */
.ms-panel>*{flex-shrink:0}
.ms-sub{margin:6px 0 0;font-size:var(--fs-m);color:var(--text);border-bottom:1px solid var(--border);padding-bottom:5px}
.ms-row{display:flex;align-items:center;gap:8px;min-height:28px;flex-wrap:wrap}
.ms-label{width:130px;flex-shrink:0;color:var(--text2);font-size:var(--fs-s)}
/* 输入控件统一走 AppInput、下拉统一走 AppSelect（`.ai-grow` 是它们的弹性壳）；
 * 仅剩 `readonly` 目录行与 `@change` 提交的端口行还是裸 input，靠
 * `.ms-legacy-input` 对齐同一套视觉语言（28 高 / 6 圆角 / border+box-shadow
 * 焦点环——原生子集不画 outline）。
 * 选择器不再用 `input`/`select` 通配：那会连组件内层控件一起上边框与内距。 */
.ms-panel .app-input{flex:1 1 200px;min-width:0}
.ms-panel .ms-legacy-input{flex:1 1 200px;min-width:0;min-height:28px;border:1px solid var(--border);border-radius:6px;background:var(--surface);color:var(--text);padding:0 9px;font:inherit}
.ms-panel .ms-legacy-input:focus{border-color:rgba(0,122,255,.55);box-shadow:0 0 0 3px rgba(0,122,255,.18)}
.ms-hint{margin:0;color:var(--text2);font-size:var(--fs-s);line-height:1.5}
.ms-hint.fail{color:#c46a6a}
.ms-engine{font-size:var(--fs-s);color:var(--text2)}
.ms-engine.ok{color:#4f9d58}
.ms-engine.warn{color:#c9a13c}
.ms-foot{padding:10px 16px;background:var(--chrome);border-top:1px solid var(--border);display:flex;align-items:center;gap:8px;flex-shrink:0}
.ms-spacer{flex:1}
.ms-error{color:#c46a6a;font-size:var(--fs-s)}
</style>
