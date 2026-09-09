<script setup lang="ts">
/** 关于对话框（内存监控）：版本信息 + 实时内存占用表（主进程 + webhost 子进程 ×
 * 内存占用/已申请内存双口径）+「释放内存」（宿主 EmptyWorkingSet 修剪，回包后立即刷新）+
 * 「清理缓存…」（确认后 clearBackups 即时清备份 + cacheClean 计划下次启动清 UDF）。
 * 打开期间 2s 轮询 memInfo，关闭即停；快照状态存 aboutMem.ts 模块级 reactive
 * （App.vue 桥分发写入，本组件只读 + 轮询触发）；cacheCleanScheduled 回包由本组件
 * 自订阅提示（SettingsDialog 同款订阅-退订模式）。 */

import { onBeforeUnmount, onMounted } from 'vue'
import {
  onHostMessage, sendCacheClean, sendClearBackups, sendMemInfo, sendMemRelease,
} from '../bridge/client'
import { formatBytes, memState } from '../aboutMem'
import { t, tf } from '../i18n'
import { alertBox, confirmBox } from '../msgbox'
import { useUi } from '../stores/ui'

const ui = useUi()

/** 轮询句柄（onMounted 启动：立即查一次 + 2s 周期；onBeforeUnmount 清除） */
let pollTimer: number | undefined
/** cacheCleanScheduled 订阅退订函数 */
let unsubClean: (() => void) | null = null

function close(): void {
  ui.aboutOpen = false
}

/** 释放内存：宿主逐进程 EmptyWorkingSet（回包经 App.vue 路由 → toast + 刷新数字） */
function releaseMemory(): void {
  if (memState.releaseBusy) return
  memState.releaseBusy = true
  sendMemRelease()
}

/** 清理缓存：备份目录即时清空（未恢复的崩溃备份将丢失）+ UDF 计划下次启动清理 */
async function cleanCache(): Promise<void> {
  if (await confirmBox(t('about.cacheConfirm'), { kind: 'warn', danger: true })) {
    sendClearBackups()
    sendCacheClean()
  }
}

function onKeydown(ev: KeyboardEvent): void {
  if (ev.key === 'Escape') close()
}

onMounted(() => {
  sendMemInfo()
  pollTimer = window.setInterval(sendMemInfo, 2000)
  window.addEventListener('keydown', onKeydown, true)
  unsubClean = onHostMessage((msg) => {
    if (msg.t === 'cacheCleanScheduled') {
      void alertBox(t('st.cleanScheduled'), { kind: 'success' })
    }
  })
})

onBeforeUnmount(() => {
  if (pollTimer !== undefined) window.clearInterval(pollTimer)
  window.removeEventListener('keydown', onKeydown, true)
  unsubClean?.()
  unsubClean = null
})
</script>

<template>
  <div class="modal-overlay" @mousedown.self="close()">
    <div class="modal modal-about" role="dialog" :aria-label="t('menu.about')">
      <header class="modal-header">
        <h2>{{ t('menu.about') }}</h2>
      </header>
      <div class="modal-body">
        <section class="settings-section">
          <h3>CrabPad 1.0.0</h3>
          <div class="about-desc">{{ t('about.desc') }}</div>
        </section>
        <section class="settings-section">
          <h3>{{ t('about.memSection') }}</h3>
          <table class="about-mem-table">
            <thead>
              <tr>
                <th>{{ t('about.colProc') }}</th>
                <th class="num">{{ t('about.colWS') }}</th>
                <th class="num">{{ t('about.colPriv') }}</th>
              </tr>
            </thead>
            <tbody>
              <template v-if="memState.current !== null && memState.current.error === null">
                <tr>
                  <td>{{ t('about.hostProc') }}</td>
                  <td class="num">{{ formatBytes(memState.current.hostWS) }}</td>
                  <td class="num">{{ formatBytes(memState.current.hostPriv) }}</td>
                </tr>
                <tr>
                  <td>{{ tf('about.webProc', memState.current.webProcCount) }}</td>
                  <td class="num">{{ formatBytes(memState.current.webWS) }}</td>
                  <td class="num">{{ formatBytes(memState.current.webPriv) }}</td>
                </tr>
                <tr class="total">
                  <td>{{ t('about.total') }}</td>
                  <td class="num">{{ formatBytes(memState.current.hostWS + memState.current.webWS) }}</td>
                  <td class="num">{{ formatBytes(memState.current.hostPriv + memState.current.webPriv) }}</td>
                </tr>
              </template>
              <tr v-else>
                <td colspan="3" class="mem-error">
                  {{ memState.current === null ? t('about.memLoading') : t('about.memError') }}
                </td>
              </tr>
            </tbody>
          </table>
        </section>
      </div>
      <footer class="modal-footer">
        <button type="button" class="btn" :disabled="memState.releaseBusy" @click="releaseMemory()">
          {{ t('about.release') }}
        </button>
        <button type="button" class="btn" @click="cleanCache()">{{ t('about.cleanCache') }}</button>
        <button type="button" class="btn primary" @click="close()">{{ t('about.close') }}</button>
      </footer>
    </div>
  </div>
</template>