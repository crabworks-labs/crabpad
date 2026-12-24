<script setup lang="ts">
/** 全局消息弹窗（唯一实例，App.vue 挂载）：msgbox.ts 状态的消费端。
 * 键盘：Enter = 主按钮、Esc = 取消/关闭；window 捕获阶段 stopImmediatePropagation
 * 阻断 App 全局快捷键与其他模态（设置/运行命令）的 Esc 处理——本组件 mounted
 * 先于 App（子组件 mounted 早于父），注册顺序保证捕获优先。
 * 焦点：danger 确认默认聚焦取消按钮（防回车误触破坏性操作），其余聚焦主按钮。
 * 按钮为 naive `AppButton`（`n-button` 规则着色：danger 主钮 = naive error 红
 * `#d03050`，非 chrome 旧 `.btn.danger` 的 `#ff3b30`——像素闸门按此对账）。 */

import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { t } from '../i18n'
import { defaultTitle, msgState, settleMsgBox } from '../msgbox'
import { AppButton } from 'crabpad-ui'

/** 按钮 ref 指向 naive 实例（暴露 focus()）；V 线假 DOM 的 focus 对非文本控件
 *  是无操作，故一律可选调用——不要把这里当成 DOM 元素用。 */
const primaryBtn = ref<{ focus?: () => void } | null>(null)
const cancelBtn = ref<{ focus?: () => void } | null>(null)

const title = computed(() => msgState.current?.title ?? defaultTitle(msgState.current?.kind ?? 'info'))
const confirmLabel = computed(() => msgState.current?.confirmLabel ?? t('common.ok'))
const cancelLabel = computed(() => msgState.current?.cancelLabel ?? t('common.cancel'))

/** Esc/遮罩 = 取消语义（alert 单按钮时等价关闭） */
function dismiss(): void {
  settleMsgBox(false)
}

function onKeydown(ev: KeyboardEvent): void {
  if (msgState.current === null) return
  ev.stopImmediatePropagation()
  if (ev.key === 'Escape') {
    ev.preventDefault()
    settleMsgBox(false)
  } else if (ev.key === 'Enter') {
    // 焦点已在按钮上时交给原生行为（keydown → click），避免双触发
    if (ev.target instanceof HTMLElement && ev.target.tagName === 'BUTTON') return
    ev.preventDefault()
    settleMsgBox(true)
  }
}

/* 打开即聚焦（danger 确认 → 取消按钮；其余 → 主按钮） */
watch(
  () => msgState.current,
  (cur) => {
    if (cur === null) return
    void nextTick(() => {
      const el = cur.danger && cur.isConfirm ? cancelBtn.value : primaryBtn.value
      el?.focus?.()
    })
  },
)

onMounted(() => window.addEventListener('keydown', onKeydown, true))
onBeforeUnmount(() => window.removeEventListener('keydown', onKeydown, true))
</script>

<template>
  <Transition name="msgbox" mode="out-in">
    <div v-if="msgState.current !== null" :key="msgState.current.id" class="msgbox-overlay" @mousedown.self="dismiss()">
      <div class="msgbox" role="alertdialog" :aria-label="title">
        <div class="msgbox-main">
          <span class="msgbox-icon" :class="msgState.current.kind" aria-hidden="true">
            <svg v-if="msgState.current.kind === 'error'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
              <circle cx="12" cy="12" r="9" />
              <path d="M9 9l6 6M15 9l-6 6" />
            </svg>
            <svg v-else-if="msgState.current.kind === 'warn'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
              <path d="M12 4.2 2.9 19.4h18.2z" />
              <path d="M12 10v4.4" />
              <path d="M12 17.3v.01" />
            </svg>
            <svg v-else-if="msgState.current.kind === 'success'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
              <circle cx="12" cy="12" r="9" />
              <path d="m8.4 12.4 2.5 2.5 4.7-5.2" />
            </svg>
            <svg v-else viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
              <circle cx="12" cy="12" r="9" />
              <path d="M12 11v5" />
              <path d="M12 7.6v.01" />
            </svg>
          </span>
          <div class="msgbox-text">
            <h2>{{ title }}</h2>
            <p>{{ msgState.current.message }}</p>
          </div>
        </div>
        <footer class="msgbox-footer">
          <AppButton
            v-if="msgState.current.isConfirm"
            ref="cancelBtn"
            @click="settleMsgBox(false)"
          >{{ cancelLabel }}</AppButton>
          <AppButton
            ref="primaryBtn"
            :type="msgState.current.danger ? 'error' : 'primary'"
            @click="settleMsgBox(true)"
          >{{ confirmLabel }}</AppButton>
        </footer>
      </div>
    </div>
  </Transition>
</template>
