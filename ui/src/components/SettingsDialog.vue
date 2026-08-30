<script setup lang="ts">
/** 设置对话框（P2 Task 5）：编辑器（字体/字号/行间距三档）实时预览 + 自动保存 + 快捷键录制
 * + 远程图片加载策略（P3 预览）。
 * 编辑即预览：draft 深度 watch → applyEditor 直写 store（EditorHost 响应式刷 Monaco）；
 * 取消 = 快照回滚；保存 = 全量 settingsPut（宿主整体替换 editor 子树）。
 * 录制：window 捕获阶段拦截（stopPropagation 防全局快捷键误触）；Esc 取消录制、
 * Backspace/Delete 清除为「无快捷键」、纯修饰键忽略继续等待、字母/数字须含 Ctrl/Alt。
 * 冲突：重复绑定双方行标红 + 警示文案，存在冲突时禁用保存。 */

import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { onHostMessage, sendCacheBrowse, sendCacheClean, sendCacheInfo, sendCacheSetUdf, sendPortableSet } from '../bridge/client'
import type { HostMessage, KeyAction } from '../bridge/protocol'
import { DEFAULT_KEYS, eventToRecordableBinding, isLoneModifier, recordRejectReason } from '../keys'
import { FONT_SIZE_MAX, FONT_SIZE_MIN, LARGE_FILE_MB_MAX, LARGE_FILE_MB_MIN, useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'

const emit = defineEmits<{ close: [] }>()

const settings = useSettings()
const ui = useUi()

/** 打开瞬间的深快照（取消回滚依据；深拷贝防 live 写入污染） */
const snapshot = JSON.parse(JSON.stringify(settings.editor)) as typeof settings.editor
const draft = reactive(JSON.parse(JSON.stringify(settings.editor)) as typeof settings.editor)

/* 编辑即预览：draft → store（校验合并），EditorHost / 自动保存定时器随即生效 */
watch(
  draft,
  (d) => {
    settings.applyEditor({
      fontFamily: d.fontFamily,
      fontSize: d.fontSize,
      lineHeight: d.lineHeight,
      autosave: { ...d.autosave },
      keys: { ...d.keys },
      autoLoadRemoteImages: d.autoLoadRemoteImages,
      largeFileMB: d.largeFileMB,
    })
  },
  { deep: true },
)

/* ---- 编辑器：字体 / 字号 / 行间距三档 ---- */

const FONT_OPTIONS = [
  { value: 'Consolas', label: 'Consolas' },
  { value: 'Cascadia Code', label: 'Cascadia Code' },
  { value: 'Courier New', label: 'Courier New' },
  { value: 'SimSun', label: '宋体 SimSun' },
  { value: 'Microsoft YaHei', label: '微软雅黑 Microsoft YaHei' },
]

/** 当前字体不在候选内（手改 settings.json 等）时补显一项，避免下拉空白 */
const fontOptions = computed(() => {
  if (FONT_OPTIONS.some((f) => f.value === draft.fontFamily)) return FONT_OPTIONS
  return [{ value: draft.fontFamily, label: draft.fontFamily }, ...FONT_OPTIONS]
})

const LINE_HEIGHT_OPTIONS = [
  { value: 1.0, label: '1倍' },
  { value: 1.5, label: '1.5倍' },
  { value: 2.0, label: '2倍' },
]

function bumpFontSize(delta: number): void {
  draft.fontSize = Math.max(FONT_SIZE_MIN, Math.min(FONT_SIZE_MAX, draft.fontSize + delta))
}

/** 输入框失焦/回车时钳位（含清空等非法输入回退） */
function clampFontSize(): void {
  if (!Number.isFinite(draft.fontSize)) draft.fontSize = 13
  draft.fontSize = Math.round(Math.max(FONT_SIZE_MIN, Math.min(FONT_SIZE_MAX, draft.fontSize)))
}

/* 大文件阈值（P3 Task 6）：MB 步进 + 钳位 */
function bumpLargeFileMB(delta: number): void {
  draft.largeFileMB = Math.max(
    LARGE_FILE_MB_MIN,
    Math.min(LARGE_FILE_MB_MAX, draft.largeFileMB + delta),
  )
}

function clampLargeFileMB(): void {
  if (!Number.isFinite(draft.largeFileMB)) draft.largeFileMB = 32
  draft.largeFileMB = Math.round(
    Math.max(LARGE_FILE_MB_MIN, Math.min(LARGE_FILE_MB_MAX, draft.largeFileMB)),
  )
}

/* ---- 自动保存 ---- */

const AUTOSAVE_INTERVAL_MIN = 3
const AUTOSAVE_INTERVAL_MAX = 60

function bumpInterval(delta: number): void {
  draft.autosave.intervalSec = Math.max(
    AUTOSAVE_INTERVAL_MIN,
    Math.min(AUTOSAVE_INTERVAL_MAX, draft.autosave.intervalSec + delta),
  )
}

function clampInterval(): void {
  if (!Number.isFinite(draft.autosave.intervalSec)) draft.autosave.intervalSec = 8
  draft.autosave.intervalSec = Math.round(
    Math.max(AUTOSAVE_INTERVAL_MIN, Math.min(AUTOSAVE_INTERVAL_MAX, draft.autosave.intervalSec)),
  )
}

/* ---- 快捷键：录制 / 冲突 / 恢复默认 ---- */

const KEY_ROWS: readonly { action: KeyAction; label: string }[] = [
  { action: 'save', label: '保存' },
  { action: 'saveAs', label: '另存为' },
  { action: 'open', label: '打开' },
  { action: 'find', label: '查找' },
  { action: 'preview', label: 'Markdown 预览' },
  { action: 'formatJson', label: '格式化JSON' },
  { action: 'formatSql', label: '格式化SQL' },
  { action: 'formatMd', label: '格式化Markdown' },
]

const RECORD_HINT = '请按下新组合键…（Esc 取消 / Backspace 清除）'

/** 正在录制的动作（null = 无） */
const recordingAction = ref<KeyAction | null>(null)
/** 录制提示文案（被拒原因替换展示） */
const recordHint = ref(RECORD_HINT)

function startRecord(action: KeyAction): void {
  recordingAction.value = action
  recordHint.value = RECORD_HINT
}

function resetKey(action: KeyAction): void {
  draft.keys[action] = DEFAULT_KEYS[action]
  if (recordingAction.value === action) recordingAction.value = null
}

function resetAllKeys(): void {
  for (const action of Object.keys(DEFAULT_KEYS) as KeyAction[]) draft.keys[action] = DEFAULT_KEYS[action]
  recordingAction.value = null
}

/** 冲突集合：非空绑定串出现 ≥2 次的行（面板可编辑动作范围内） */
const conflictBindings = computed(() => {
  const counts = new Map<string, number>()
  for (const { action } of KEY_ROWS) {
    const b = draft.keys[action]
    if (b !== '') counts.set(b, (counts.get(b) ?? 0) + 1)
  }
  const dup = new Set<string>()
  for (const [b, n] of counts) if (n > 1) dup.add(b)
  return dup
})

function isConflict(action: KeyAction): boolean {
  const b = draft.keys[action]
  return b !== '' && conflictBindings.value.has(b)
}

function handleRecordKey(ev: KeyboardEvent): void {
  ev.preventDefault()
  if (ev.key === 'Escape') {
    recordingAction.value = null
    recordHint.value = RECORD_HINT
    return
  }
  if (ev.key === 'Backspace' || ev.key === 'Delete') {
    draft.keys[recordingAction.value as KeyAction] = '' // 清除 = 无快捷键
    recordingAction.value = null
    recordHint.value = RECORD_HINT
    return
  }
  const binding = eventToRecordableBinding(ev)
  if (binding === null) {
    if (!isLoneModifier(ev)) recordHint.value = recordRejectReason(ev) // 纯修饰键静默等待
    return
  }
  draft.keys[recordingAction.value as KeyAction] = binding
  recordingAction.value = null
  recordHint.value = RECORD_HINT
}

/** 对话框级按键：录制优先；非录制期 Esc = 取消回滚。
 * 捕获阶段 + stopPropagation 阻断 App.vue 全局快捷键（模态期间不触发保存/格式化等） */
function onDialogKeydown(ev: KeyboardEvent): void {
  ev.stopPropagation()
  if (recordingAction.value !== null) {
    handleRecordKey(ev)
    return
  }
  if (ev.key === 'Escape') {
    ev.preventDefault()
    cancel()
  }
}

/* ---- 存储区（P3 Task 7）：缓存位置 / 占用统计 / 便携模式（宿主桥即时生效，重启应用） ---- */

/** 设置值 udfPath（null = 默认）；picked 后乐观更新为新选路径 */
const cacheUdf = ref<string | null>(null)
/** null = 统计中；-1 = 未知（超 5 万文件） */
const cacheSize = ref<number | null>(null)
const cachePortable = ref(false)
/** 有缓存相关变更待重启（cacheInfoResult.restartNeeded 或本地操作后置位） */
const cacheRestart = ref(false)
/** 桥操作互斥（浏览对话框期间防重复点击） */
const cacheBusy = ref(false)

/** sizeBytes 人性化（B/KB/MB/GB，1 位小数；-1 = 未知） */
function humanSize(n: number): string {
  if (n < 0) return '未知'
  if (n < 1024) return `${n} B`
  const units = ['KB', 'MB', 'GB', 'TB']
  let v = n / 1024
  let i = 0
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024
    i++
  }
  return `${v.toFixed(1)} ${units[i]}`
}

const cacheSizeText = computed(() => (cacheSize.value === null ? '统计中…' : humanSize(cacheSize.value)))

function handleCacheMessage(msg: HostMessage): void {
  switch (msg.t) {
    case 'cacheInfoResult':
      cacheUdf.value = msg.udfPath
      cacheSize.value = msg.sizeBytes
      cachePortable.value = msg.portable
      cacheRestart.value = msg.restartNeeded
      cacheBusy.value = false
      break
    case 'cachePicked':
      // 选中即应用：cacheSetUdf → cacheSetDone；取消不动作
      if (msg.path !== null) sendCacheSetUdf(msg.path)
      else cacheBusy.value = false
      break
    case 'cacheSetDone':
      cacheBusy.value = false
      if (msg.error !== undefined) alert(`缓存位置设置失败：${msg.error}`)
      else {
        cacheRestart.value = true
        alert('缓存位置已修改，重启后生效')
        sendCacheInfo() // 回读设置值 + 体积
      }
      break
    case 'cacheCleanScheduled':
      alert('已计划清理，下次启动时执行')
      break
    case 'portableSetDone':
      cacheBusy.value = false
      if (msg.error !== undefined) alert(`切换失败：${msg.error}`)
      else {
        cachePortable.value = !cachePortable.value
        cacheRestart.value = true
        alert('已切换便携模式，重启后生效')
        sendCacheInfo()
      }
      break
  }
}

function refreshCache(): void {
  cacheSize.value = null
  sendCacheInfo()
}

function browseCache(): void {
  if (cacheBusy.value) return
  cacheBusy.value = true
  sendCacheBrowse()
}

function cleanCache(): void {
  if (confirm('将清除 WebView2 缓存内容（不影响设置与文件），在下次启动时执行。确定？')) {
    sendCacheClean()
  }
}

function togglePortable(): void {
  if (cacheBusy.value) return
  cacheBusy.value = true
  sendPortableSet(!cachePortable.value)
}

/* ---- 关闭语义：取消 = 快照回滚（含 Esc / 遮罩点击）；保存 = 全量持久化 ---- */

function cancel(): void {
  settings.applyEditor(snapshot)
  ui.settingsOpen = false
  emit('close')
}

function save(): void {
  if (conflictBindings.value.size > 0) return
  settings.persistEditor()
  ui.settingsOpen = false
  emit('close')
}

onMounted(() => {
  settings.flushPendingPersist() // 冲刷字号增减等挂起的防抖落盘，保证快照与磁盘一致
  window.addEventListener('keydown', onDialogKeydown, true)
  sendCacheInfo() // 存储区（P3 Task 7）：打开即查缓存信息
  unsubCache = onHostMessage(handleCacheMessage)
})

let unsubCache: (() => void) | null = null

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onDialogKeydown, true)
  unsubCache?.()
  unsubCache = null
})
</script>

<template>
  <div class="modal-overlay" @mousedown.self="cancel()">
    <div class="modal" role="dialog" aria-label="设置">
      <header class="modal-header">
        <h2>设置</h2>
      </header>

      <div class="modal-body">
        <section class="settings-section">
          <h3>编辑器</h3>
          <div class="field-row">
            <label>字体</label>
            <select v-model="draft.fontFamily">
              <option v-for="f in fontOptions" :key="f.value" :value="f.value">{{ f.label }}</option>
            </select>
          </div>
          <div class="field-row">
            <label>字号</label>
            <div class="stepper">
              <button type="button" title="减小" :disabled="draft.fontSize <= 10" @click="bumpFontSize(-1)">&#x2212;</button>
              <input
                v-model.number="draft.fontSize"
                type="number"
                min="10"
                max="24"
                @change="clampFontSize"
              />
              <button type="button" title="增大" :disabled="draft.fontSize >= 24" @click="bumpFontSize(1)">&#xFF0B;</button>
            </div>
            <span class="hint">10 – 24，改动即时生效</span>
          </div>
          <div class="field-row">
            <label>行间距</label>
            <div class="pill-group">
              <button
                v-for="lh in LINE_HEIGHT_OPTIONS"
                :key="lh.value"
                type="button"
                class="pill"
                :class="{ active: draft.lineHeight === lh.value }"
                @click="draft.lineHeight = lh.value"
              >
                {{ lh.label }}
              </button>
            </div>
          </div>
          <div class="field-row">
            <label>远程图片</label>
            <button
              type="button"
              class="toggle"
              :class="{ on: draft.autoLoadRemoteImages }"
              :title="draft.autoLoadRemoteImages ? '自动加载' : '点击加载'"
              @click="draft.autoLoadRemoteImages = !draft.autoLoadRemoteImages"
            ></button>
            <span class="hint">{{ draft.autoLoadRemoteImages ? '预览自动加载' : '点击占位盒加载' }}</span>
          </div>
          <div class="field-row">
            <label>大文件阈值</label>
            <div class="stepper">
              <button
                type="button"
                title="减少"
                :disabled="draft.largeFileMB <= 1"
                @click="bumpLargeFileMB(-1)"
              >&#x2212;</button>
              <input
                v-model.number="draft.largeFileMB"
                type="number"
                min="1"
                max="2048"
                @change="clampLargeFileMB"
              />
              <button
                type="button"
                title="增加"
                :disabled="draft.largeFileMB >= 2048"
                @click="bumpLargeFileMB(1)"
              >&#xFF0B;</button>
            </div>
            <span class="hint">MB（超过进入只读窗口模式），1 – 2048</span>
          </div>
        </section>

        <section class="settings-section">
          <h3>自动保存</h3>
          <div class="field-row">
            <label>启用</label>
            <button
              type="button"
              class="toggle"
              :class="{ on: draft.autosave.enabled }"
              :title="draft.autosave.enabled ? '开' : '关'"
              @click="draft.autosave.enabled = !draft.autosave.enabled"
            ></button>
            <span class="hint">{{ draft.autosave.enabled ? '开' : '关' }}</span>
          </div>
          <div class="field-row">
            <label>间隔</label>
            <div class="stepper">
              <button
                type="button"
                title="减少"
                :disabled="!draft.autosave.enabled || draft.autosave.intervalSec <= 3"
                @click="bumpInterval(-1)"
              >&#x2212;</button>
              <input
                v-model.number="draft.autosave.intervalSec"
                type="number"
                min="3"
                max="60"
                :disabled="!draft.autosave.enabled"
                @change="clampInterval"
              />
              <button
                type="button"
                title="增加"
                :disabled="!draft.autosave.enabled || draft.autosave.intervalSec >= 60"
                @click="bumpInterval(1)"
              >&#xFF0B;</button>
            </div>
            <span class="hint">秒（3 – 60）</span>
          </div>
        </section>

        <section class="settings-section">
          <h3>存储</h3>
          <div class="field-row">
            <label>缓存位置</label>
            <input class="cache-path" :value="cacheUdf ?? '默认'" readonly title="WebView2 缓存目录" />
            <button type="button" class="btn" :disabled="cachePortable || cacheBusy" @click="browseCache">浏览…</button>
            <span class="hint">{{ cachePortable ? '便携模式固定 Data\\WebView2' : '修改后重启生效' }}</span>
          </div>
          <div class="field-row">
            <label>占用大小</label>
            <span class="cache-size">{{ cacheSizeText }}</span>
            <button type="button" class="btn" :disabled="cacheBusy" @click="refreshCache">刷新</button>
            <button type="button" class="btn" :disabled="cacheBusy" @click="cleanCache">清理</button>
            <span class="hint">清理在下次启动时执行</span>
          </div>
          <div class="field-row">
            <label>便携模式</label>
            <button
              type="button"
              class="toggle"
              :class="{ on: cachePortable }"
              :title="cachePortable ? '开' : '关'"
              :disabled="cacheBusy"
              @click="togglePortable"
            ></button>
            <span class="hint">{{ cachePortable ? '数据随 exe 目录存放，便于 U 盘携带' : '数据存于 %APPDATA%，点击切换为随 exe 目录携带' }}</span>
          </div>
          <p v-if="cacheRestart" class="cache-restart-note">存储设置已变更，重启后生效</p>
        </section>

        <section class="settings-section">
          <div class="section-head">
            <h3>快捷键</h3>
            <button type="button" class="btn link" @click="resetAllKeys">恢复全部默认</button>
          </div>
          <div
            v-for="row in KEY_ROWS"
            :key="row.action"
            class="key-row"
            :class="{ conflict: isConflict(row.action) }"
          >
            <span class="key-name">{{ row.label }}</span>
            <span v-if="recordingAction === row.action" class="keycap recording">{{ recordHint }}</span>
            <span v-else-if="draft.keys[row.action] === ''" class="keycap none">无快捷键</span>
            <span v-else class="keycap">{{ draft.keys[row.action] }}</span>
            <button
              type="button"
              class="btn"
              :disabled="recordingAction !== null && recordingAction !== row.action"
              @click="startRecord(row.action)"
            >
              {{ recordingAction === row.action ? '录制中…' : '修改' }}
            </button>
            <button type="button" class="btn" :disabled="recordingAction !== null" @click="resetKey(row.action)">
              恢复默认
            </button>
            <span v-if="isConflict(row.action)" class="conflict-warn">与其他快捷键冲突</span>
          </div>
          <p v-if="conflictBindings.size > 0" class="keys-conflict-banner">存在重复快捷键，请先解决冲突再保存。</p>
        </section>
      </div>

      <footer class="modal-footer">
        <button type="button" class="btn" @click="cancel()">取消</button>
        <button
          type="button"
          class="btn primary"
          :disabled="conflictBindings.size > 0"
          :title="conflictBindings.size > 0 ? '存在重复快捷键' : undefined"
          @click="save()"
        >
          保存
        </button>
      </footer>
    </div>
  </div>
</template>
