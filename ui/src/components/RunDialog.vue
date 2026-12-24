<script setup lang="ts">
/** 运行外部命令对话框（P4 运行菜单，N++ Run… 对齐）：
 * 命令行输入 + 宏替换（$(FULL_CURRENT_PATH) / $(CURRENT_DIRECTORY)，N++ 同名宏）；
 * 历史记录 localStorage（≤8 条）；宿主分离启动（runCommand → runCommandResult，
 * 不等待不重定向）。Esc/取消关闭，运行成功亦关闭。
 * 页脚按钮为 naive `AppButton`（着色取 `n-button` 规则，非 chrome `.btn`）。 */

import { onBeforeUnmount, onMounted, ref } from 'vue'
import { onHostMessage, sendRunCommand } from '../bridge/client'
import type { HostMessage } from '../bridge/protocol'
import { t, tf } from '../i18n'
import { alertBox } from '../msgbox'
import { useDocuments } from '../stores/documents'
import { useUi } from '../stores/ui'
import { AppButton } from 'crabpad-ui'

const HISTORY_KEY = 'crabpad-run-history'
const HISTORY_MAX = 8

const docs = useDocuments()
const ui = useUi()

const command = ref('')
const history = ref<string[]>([])
const running = ref(false)
const inputEl = ref<HTMLInputElement | null>(null)
let offHost: (() => void) | null = null

function loadHistory(): void {
  try {
    const raw = window.localStorage.getItem(HISTORY_KEY)
    if (raw === null) return
    const v: unknown = JSON.parse(raw)
    if (Array.isArray(v) && v.every((x) => typeof x === 'string')) {
      history.value = v.slice(0, HISTORY_MAX)
    }
  } catch {
    /* 损坏数据静默丢弃 */
  }
}

function pushHistory(cmd: string): void {
  history.value = [cmd, ...history.value.filter((h) => h !== cmd)].slice(0, HISTORY_MAX)
  try {
    window.localStorage.setItem(HISTORY_KEY, JSON.stringify(history.value))
  } catch {
    /* 写入失败静默 */
  }
}

/** 宏替换：N++ 同名语义（无当前文件时保留原样，宿主启动失败会报错） */
function expandMacros(cmd: string): string {
  const p = docs.activeTab?.path ?? null
  const full = p ?? ''
  const dir = (() => {
    if (p === null) return ''
    const i = Math.max(p.lastIndexOf('\\'), p.lastIndexOf('/'))
    return i > 0 ? p.slice(0, i) : ''
  })()
  return cmd.replaceAll('$(FULL_CURRENT_PATH)', full).replaceAll('$(CURRENT_DIRECTORY)', dir)
}

function run(): void {
  const cmd = command.value.trim()
  if (cmd === '' || running.value) return
  running.value = true
  pushHistory(cmd)
  sendRunCommand(expandMacros(cmd))
}

function applyHistory(h: string): void {
  command.value = h
  inputEl.value?.focus()
}

function cancel(): void {
  ui.runDialogVisible = false
}

function handleMsg(msg: HostMessage): void {
  if (msg.t !== 'runCommandResult') return
  running.value = false
  if (msg.error !== undefined) {
    void alertBox(tf('run.fail', msg.error), { kind: 'error' })
    return
  }
  ui.runDialogVisible = false
}

function onDialogKeydown(ev: KeyboardEvent): void {
  ev.stopPropagation() // 阻断 App.vue 全局快捷键（模态期间）
  if (ev.key === 'Escape') {
    ev.preventDefault()
    cancel()
  } else if (ev.key === 'Enter' && ev.target === inputEl.value) {
    ev.preventDefault()
    run()
  }
}

onMounted(() => {
  loadHistory()
  window.addEventListener('keydown', onDialogKeydown, true)
  offHost = onHostMessage(handleMsg)
  window.setTimeout(() => inputEl.value?.focus(), 0)
})
onBeforeUnmount(() => {
  window.removeEventListener('keydown', onDialogKeydown, true)
  offHost?.()
  offHost = null
})
</script>

<template>
  <div class="modal-overlay" @mousedown.self="cancel()">
    <div class="modal run-modal" role="dialog" aria-label="Run command">
      <header class="modal-header">
        <h2>{{ t('run.title') }}</h2>
      </header>
      <div class="modal-body">
        <div class="field-row">
          <label>{{ t('run.command') }}</label>
          <input
            ref="inputEl"
            v-model="command"
            type="text"
            class="run-input"
            :placeholder="t('run.placeholder')"
            spellcheck="false"
          />
        </div>
        <p class="run-hint">{{ t('run.hint') }}</p>
        <div v-if="history.length > 0" class="run-history">
          <div class="find-history-toggle">{{ t('run.recent') }}</div>
          <div class="find-history-chips">
            <button
              v-for="(h, i) in history"
              :key="i"
              type="button"
              class="find-chip"
              :title="h"
              @click="applyHistory(h)"
            >{{ h }}</button>
          </div>
        </div>
      </div>
      <footer class="modal-footer">
        <AppButton :disabled="running" @click="cancel">{{ t('common.cancel') }}</AppButton>
        <AppButton type="primary" :disabled="command.trim() === '' || running" @click="run">
          {{ running ? t('run.starting') : t('run.run') }}
        </AppButton>
      </footer>
    </div>
  </div>
</template>
