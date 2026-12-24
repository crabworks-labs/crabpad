<script setup lang="ts">
/** 工作区别名对话框（工作区别名 Task 5）：设置/清除当前工作区的显示别名。
 * 完整路径只读展示（原名永不丢失，显示侧回退 basename）；别名输入 maxlength=64
 * 前置拦截（宿主 64 上限兜底）；保存/恢复默认经 workspaceAliasSet → 宿主回
 * recentWorkspacesList → documents.workspaceAliases 刷新（侧栏头部/最近工作区
 * 子菜单由 Task 6 消费显示）。Enter 保存、Esc 取消；「恢复默认」仅已有别名时
 * 显示（发送空串 = 宿主清除语义）。
 * 页脚按钮为 naive `AppButton`；`.ws-alias-reset`（margin-right:auto，把
 * 「恢复默认」推到左端）挂在 AppButton 上、由 Vue 合并进 `n-button` 根类名，
 * 布局钩子仍生效。 */

import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { sendWorkspaceAliasSet } from '../bridge/client'
import { t } from '../i18n'
import { useDocuments } from '../stores/documents'
import { useUi } from '../stores/ui'
import { AppButton } from 'crabpad-ui'

const docs = useDocuments()
const ui = useUi()

/** 目标工作区 = 打开对话框瞬间的当前工作区（模态期间不可变，取快照防中途漂移） */
const target: string | null = ui.workspaceRoot
/** 别名输入初值 = 当前别名（未设置则为空） */
const currentAlias = docs.aliasFor(target) ?? ''
const alias = ref(currentAlias)
const aliasInputEl = ref<HTMLInputElement | null>(null)

/** 是否已有别名（决定「恢复默认」按钮显隐） */
const hasAlias = computed(() => docs.aliasFor(target) !== null)
/** 相对已存值有变化才允许保存（含「空 → 空」无意义提交拦截） */
const dirty = computed(() => alias.value.trim() !== currentAlias)

function cancel(): void {
  ui.closeWorkspaceAlias()
}

/** 保存（clear=true 即「恢复默认」）；发送即关闭，回包 recentWorkspacesList
 * 自动刷新 store，两处显示随 Task 6 消费同步更新 */
function save(clear = false): void {
  if (target === null) return
  if (!clear && !dirty.value) return
  sendWorkspaceAliasSet(target, clear ? '' : alias.value.trim())
  ui.closeWorkspaceAlias()
}

function onDialogKeydown(ev: KeyboardEvent): void {
  ev.stopPropagation() // 阻断 App.vue 全局快捷键（模态期间）
  if (ev.key === 'Escape') {
    ev.preventDefault()
    cancel()
  } else if (ev.key === 'Enter' && ev.target === aliasInputEl.value) {
    ev.preventDefault()
    save()
  }
}

onMounted(() => {
  window.addEventListener('keydown', onDialogKeydown, true)
  window.setTimeout(() => aliasInputEl.value?.focus(), 0)
})
onBeforeUnmount(() => {
  window.removeEventListener('keydown', onDialogKeydown, true)
})
</script>

<template>
  <div class="modal-overlay" @mousedown.self="cancel()">
    <div class="modal ws-alias-modal" role="dialog" :aria-label="t('ws.aliasSetting')">
      <header class="modal-header">
        <h2>{{ t('ws.aliasSetting') }}</h2>
      </header>
      <div class="modal-body">
        <div class="field-row">
          <label>{{ t('ws.aliasPath') }}</label>
          <span class="ws-alias-path" :title="target ?? ''">{{ target }}</span>
        </div>
        <div class="field-row">
          <label>{{ t('ws.aliasName') }}</label>
          <input
            ref="aliasInputEl"
            v-model="alias"
            type="text"
            maxlength="64"
            class="ws-alias-input"
            :placeholder="t('ws.aliasPlaceholder')"
            spellcheck="false"
          />
        </div>
      </div>
      <footer class="modal-footer">
        <AppButton v-if="hasAlias" class="ws-alias-reset" @click="save(true)">{{ t('ws.aliasReset') }}</AppButton>
        <AppButton @click="cancel">{{ t('common.cancel') }}</AppButton>
        <AppButton type="primary" :disabled="!dirty" @click="save()">{{ t('common.save') }}</AppButton>
      </footer>
    </div>
  </div>
</template>
