<script setup>
// 控件矩阵第二批：NInput/textarea 的真实 Vue/QuickJS/native CSS 作者夹具。
// 与 controls.vue 同构：原 Naive 深路径组件对象、props/v-model、明暗主题由
// AppConfigProvider 注入；焦点/输入事件经宿主 input 通道（starter-runtime
// VLINE.input），不 mock NInput 的任何内部状态。
import { ref } from 'vue'
import { AppConfigProvider, appDarkTheme } from '../../../../ui/src/index'
import { NInput } from 'naive-ui/es/input'

defineProps({
  dark: { type: Boolean, default: false },
})

const name = ref('')
const notes = ref('')
const events = ref([])

function record(label) {
  events.value.push(label)
}

// 夹具观测面：作者 ref 与宿主 activeElement 的只读快照，挂到宿主 VLINE 通道
// （call_str_ret 按名调用）。不是产品 API，也不在作者页上开任何隐藏写入通道。
const snapshot = () => JSON.stringify({
  name: name.value,
  notes: notes.value,
  events: [...events.value],
  active: String(globalThis.document.activeElement?.__className || ''),
})
globalThis.VLINE.snapshot = snapshot
</script>

<template>
  <AppConfigProvider abstract :theme="dark ? appDarkTheme : null">
    <main class="inputs-page" :class="{ dark }">
      <NInput
        class="inputs-main" data-probe="main" v-model:value="name"
        placeholder="Type here" @focus="record('focus:main')"
        @blur="record('blur:main')" @input="record('input:main')"
      />
      <NInput
        class="inputs-notes" data-probe="notes" type="textarea" v-model:value="notes"
        placeholder="Notes" @focus="record('focus:notes')" @blur="record('blur:notes')"
        @input="record('input:notes')"
      />
      <NInput class="inputs-locked" data-probe="locked" disabled placeholder="Disabled" />
      <NInput
        class="inputs-frozen" data-probe="frozen" readonly :value="name"
        placeholder="Frozen" @focus="record('focus:frozen')" @blur="record('blur:frozen')"
      />
      <p class="inputs-ledger" data-probe="ledger">events {{ events.length }}</p>
    </main>
  </AppConfigProvider>
</template>

<style scoped>
.inputs-page { position: absolute; inset: 0; width: 960px; height: 640px; background: #f0f4f8; color: #20384c; font-family: sans-serif; }
.inputs-page.dark { background: #18181c; color: #e8e8ea; }
.inputs-main { position: absolute; left: 40px; top: 72px; width: 360px; }
.inputs-notes { position: absolute; left: 40px; top: 152px; width: 360px; }
.inputs-locked { position: absolute; left: 40px; top: 292px; width: 360px; }
.inputs-frozen { position: absolute; left: 40px; top: 364px; width: 360px; }
.inputs-ledger { position: absolute; left: 40px; top: 448px; margin: 0; font-size: 14px; line-height: 20px; }
</style>
