<script setup lang="ts">
/** 第三方许可对话框（帮助菜单「第三方许可」）：展示随包分发的第三方开源组件清单与许可原文
 * （宿主读取 exe 同级 third-party/NOTICES.md，经 licenseNotices → licenseNoticesResult 回包；
 * 由 npm run release 在打包时从依赖图生成）。随包未携带清单（开发态 / 裸 exe）时如实显示
 * 提示，不伪造内容。本组件自订阅回包（SettingsDialog 同款订阅-退订模式），关闭即停。 */

import { onBeforeUnmount, onMounted, ref } from 'vue'
import { onHostMessage, sendLicenseNotices } from '../bridge/client'
import { t } from '../i18n'
import { useUi } from '../stores/ui'

const ui = useUi()
/** 许可清单原文（null = 尚未收到 ok 回包） */
const text = ref<string | null>(null)
/** 读取中 / 失败提示（loading=false 且 text=null 时显示） */
const loading = ref(true)
const error = ref<string | null>(null)
let unsub: (() => void) | null = null

function close(): void {
  ui.licensesOpen = false
}

function onKeydown(ev: KeyboardEvent): void {
  if (ev.key === 'Escape') close()
}

onMounted(() => {
  sendLicenseNotices()
  window.addEventListener('keydown', onKeydown, true)
  unsub = onHostMessage((msg) => {
    if (msg.t !== 'licenseNoticesResult') return
    loading.value = false
    if (msg.ok && typeof msg.text === 'string' && msg.text.trim()) text.value = msg.text
    else error.value = msg.error ?? t('licenses.missing')
  })
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown, true)
  unsub?.()
  unsub = null
})
</script>

<template>
  <div class="modal-overlay" @mousedown.self="close()">
    <div class="modal modal-about modal-licenses" role="dialog" :aria-label="t('menu.licenses')">
      <header class="modal-header">
        <h2>{{ t('menu.licenses') }}</h2>
      </header>
      <div class="modal-body">
        <section class="settings-section">
          <div class="licenses-intro">{{ t('licenses.intro') }}</div>
          <div v-if="text !== null" class="licenses-text" role="document">
            <div v-for="(line, i) in text.split('\n')" :key="i" class="licenses-line">{{ line }}</div>
          </div>
          <div v-else-if="loading" class="licenses-status">{{ t('licenses.loading') }}</div>
          <div v-else class="licenses-status licenses-error">{{ error }}</div>
        </section>
      </div>
    </div>
  </div>
</template>

<style scoped>
.modal-licenses { width: 640px; }
.licenses-intro { color: var(--text2); font-size: var(--fs-s); margin-bottom: 8px; }
.licenses-text { max-height: 420px; overflow-y: auto; border: 1px solid var(--border); border-radius: 6px; padding: 8px 10px; }
.licenses-line { font-size: var(--fs-s); line-height: 1.5; color: var(--text); white-space: pre-wrap; }
.licenses-status { color: var(--text2); font-size: var(--fs-s); padding: 8px 0; }
/* 无 --danger 变量：与插件管理面板同款字面错误红 */
.licenses-error { color: #c0392b; }
</style>
