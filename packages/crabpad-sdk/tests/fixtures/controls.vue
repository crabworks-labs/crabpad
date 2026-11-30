<script setup>
import { ref } from 'vue'
import { AppConfigProvider, appDarkTheme } from '../../../../ui/src/index'
import { NButton } from 'naive-ui/es/button'
import { NCard } from 'naive-ui/es/card'
import { NCheckbox } from 'naive-ui/es/checkbox'
import { NRadio, NRadioGroup } from 'naive-ui/es/radio'
import { NSwitch } from 'naive-ui/es/switch'
import { NTag } from 'naive-ui/es/tag'

defineProps({
  dark: { type: Boolean, default: false },
})

const counter = ref(0)
const loading = ref(true)
function increment() {
  counter.value += 1
}
const checked = ref(false)
const switched = ref(false)
const picked = ref('alpha')
const tags = ref(['One', 'Two'])
const closed = ref([])

function closeTag(name) {
  tags.value = tags.value.filter(tag => tag !== name)
  closed.value.push(name)
}
</script>

<template>
  <AppConfigProvider abstract :theme="dark ? appDarkTheme : null">
  <main class="controls-page" :class="{ dark }">
    <NCard class="controls-card" title="Native controls" :bordered="true">
      <template #header-extra>
        <span class="controls-extra" data-probe="extra">extra {{ counter }}</span>
      </template>
      <p class="controls-row">
        <button class="plain-counter" data-probe="counter" @click="increment">plain {{ counter }}</button>
        <NButton type="primary" :disabled="true" data-probe="disabled" @click="increment">disabled</NButton>
        <NButton type="primary" :loading="loading" data-probe="loading" @click="increment">loading</NButton>
        <NButton type="primary" data-probe="primary" @click="increment">primary</NButton>
      </p>
      <p class="controls-row">
        <NCheckbox v-model:checked="checked" data-probe="check" data-probe-box="box">
          check {{ checked ? 'on' : 'off' }}
        </NCheckbox>
        <NCheckbox :checked="true" :indeterminate="true" data-probe="indeterminate">indeterminate</NCheckbox>
        <NCheckbox :checked="true" :disabled="true" data-probe="check-disabled">disabled</NCheckbox>
      </p>
      <p class="controls-row">
        <NSwitch v-model:value="switched" data-probe="switch" />
        <NSwitch :value="true" :disabled="true" data-probe="switch-disabled" />
        <NRadioGroup v-model:value="picked">
          <NRadio value="alpha" data-probe="radio-alpha">alpha</NRadio>
          <NRadio value="beta" data-probe="radio-beta">beta {{ picked === 'beta' ? '*' : '' }}</NRadio>
        </NRadioGroup>
      </p>
      <p class="controls-row">
        <NTag v-for="tag in tags" :key="tag" closable @close="closeTag(tag)" :data-probe="'tag-' + tag">
          {{ tag }}
        </NTag>
        <NTag :checked="true" checkable data-probe="tag-checked">checked tag</NTag>
        <span class="controls-closed">{{ closed.join(',') }}</span>
        <button data-probe="stop-loading" @click="loading = false">stop loading</button>
      </p>
    </NCard>
  </main>
  </AppConfigProvider>
</template>

<style scoped>
.controls-page { position: absolute; left: 0; top: 0; width: 960px; height: 640px; background: #f0f4f8; color: #20384c; font-family: sans-serif; }
.controls-page.dark { background: #18181c; color: #e8e8ea; }
.controls-card { position: absolute; left: 80px; top: 60px; width: 800px; }
.controls-row { margin: 12px 24px; display: flex; gap: 16px; align-items: center; }
.controls-extra { font-size: 13px; }
.plain-counter { padding: 6px 10px; }
.controls-closed { font-size: 12px; }
</style>
