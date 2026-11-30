<script setup>
// 控件矩阵第三批：NModal/NOverlay（Teleport、mask clickoutside、Esc 焦点陷阱）
// 与 NSlider（rail 点击、document 拖拽、键盘）的真实 Vue/QuickJS/native CSS 夹具。
// 与 controls.vue/inputs.vue 同构：原 Naive 深路径组件、v-model、明暗主题注入。
// 拖拽/键盘事件由夹具宿主通道按真实载荷驱动，不 mock 组件内部状态。
import { ref } from 'vue'
import { AppConfigProvider, appDarkTheme } from '../../../../ui/src/index'
import { NModal } from 'naive-ui/es/modal'
import { NButton } from 'naive-ui/es/button'
import { NSlider } from 'naive-ui/es/slider'

defineProps({
  dark: { type: Boolean, default: false },
})

const show = ref(false)
const stacked = ref(false)
const value = ref(50)
const locked = ref(30)
const events = ref([])

function record(label) {
  events.value.push(label)
}

// 夹具观测面：作者 ref 的只读快照，挂到宿主 VLINE 通道（call_str_ret 按名调用）。
// 不是产品 API，也不在作者页上开任何隐藏写入通道。
const snapshot = () => JSON.stringify({
  value: value.value,
  locked: locked.value,
  events: [...events.value],
  active: globalThis.document.activeElement?.__id ?? null,
})
globalThis.VLINE.snapshot = snapshot
</script>

<template>
  <AppConfigProvider abstract :theme="dark ? appDarkTheme : null">
    <main class="overlays-page" :class="{ dark }">
      <NButton class="overlays-open" data-probe="open" @click="show = true">Open modal</NButton>
      <p class="overlays-ledger" data-probe="ledger">value {{ value }} locked {{ locked }} events {{ events.length }}</p>
      <NSlider class="overlays-slider" data-probe="slider" v-model:value="value" :step="1" />
      <NSlider class="overlays-locked" data-probe="locked" v-model:value="locked" disabled />
      <NModal
        v-model:show="show" preset="card" title="Native modal" class="overlays-modal"
        @esc="record('esc')" @after-enter="record('entered')" @after-leave="record('left')"
      >
        <span class="overlays-body" data-probe="modal-body">Modal body</span>
        <button class="overlays-stack" data-probe="stack" @click="stacked = true">Stack modal</button>
        <template #footer>
          <button class="overlays-close" data-probe="close" @click="show = false">Close</button>
        </template>
      </NModal>
      <NModal v-model:show="stacked" preset="card" title="Stacked">
        <span data-probe="stack-body">Stacked body</span>
        <template #footer>
          <button data-probe="stack-close" @click="stacked = false">Close top modal</button>
        </template>
      </NModal>
    </main>
  </AppConfigProvider>
</template>

<style scoped>
.overlays-page { position: absolute; inset: 0; width: 960px; height: 640px; background: #f0f4f8; color: #20384c; font-family: sans-serif; }
.overlays-page.dark { background: #18181c; color: #e8e8ea; }
.overlays-open { position: absolute; left: 40px; top: 72px; }
.overlays-stack { position: absolute; left: 200px; top: 72px; }
.overlays-slider { position: absolute; left: 40px; top: 152px; width: 420px; }
.overlays-locked { position: absolute; left: 40px; top: 232px; width: 420px; }
.overlays-ledger { position: absolute; left: 40px; top: 312px; margin: 0; font-size: 14px; line-height: 20px; }
</style>
