<script setup lang="ts">
import { defineComponent, h, ref, onBeforeUnmount } from 'vue'
import { AppButton, AppCard, AppSwitch, AppSelect, AppConfigProvider, AppMessageProvider, appDarkTheme, useAppMessage } from 'crabpad-ui'

const count = ref(0)
const enabled = ref(false)
const selection = ref('native')
const overlayOpen = ref(false)
const options = [
  { label: 'Native', value: 'native' },
  { label: 'Web', value: 'web' },
]
const delayedCount = ref(0)
let delayedTimer: ReturnType<typeof setTimeout> | undefined
function cancelDelayed() {
  if (delayedTimer !== undefined) clearTimeout(delayedTimer)
  delayedTimer = undefined
}
function scheduleDelayed() {
  cancelDelayed()
  delayedTimer = setTimeout(() => {
    delayedTimer = undefined
    delayedCount.value++
  }, 1000)
}
onBeforeUnmount(cancelDelayed)

const MessageDemo = defineComponent({
  setup() {
    const message = useAppMessage()
    let sequence = 0
    return () => h(AppButton, {
      text: true,
      class: 'scaffold-message',
      onClick: () => message.success(`Preview message ${++sequence}`, { duration: 2000, closable: true }),
    }, { default: () => 'Show message' })
  },
})
</script>

<template>
  <AppConfigProvider abstract :theme="appDarkTheme">
    <main class="scaffold-root">
      <section class="scaffold-content">
        <h1 class="scaffold-title">Component scaffold</h1>
        <p class="scaffold-description">A single page with local UI state.</p>

        <div class="scaffold-row">
          <AppButton class="scaffold-increment" @click="count++">Increment</AppButton>
          <p class="scaffold-count">Count: {{ count }}</p>
        </div>

        <div class="scaffold-row">
          <AppSwitch v-model:value="enabled" class="scaffold-switch" aria-label="Enabled" />
          <p class="scaffold-switch-state">Enabled: {{ enabled ? 'yes' : 'no' }}</p>
        </div>

        <div class="scaffold-select">
          <AppSelect v-model:value="selection" :options="options" aria-label="Selection" />
        </div>
        <p class="scaffold-selection">Selection: {{ selection === 'native' ? 'Native' : 'Web' }}</p>

        <AppButton class="scaffold-open" @click="overlayOpen = true">Open overlay</AppButton>
        <div class="scaffold-row">
          <AppButton text class="scaffold-delay" @click="scheduleDelayed">Delay +1</AppButton>
          <AppButton text class="scaffold-delay-cancel" @click="cancelDelayed">Cancel</AppButton>
          <p class="scaffold-delayed-count">Delayed: {{ delayedCount }}</p>
        </div>
        <AppMessageProvider placement="top-right">
          <MessageDemo />
        </AppMessageProvider>
      </section>

      <div v-if="overlayOpen" class="scaffold-backdrop" @click.self="overlayOpen = false">
        <AppCard class="scaffold-dialog" role="dialog" aria-modal="true" aria-label="Local overlay">
          <h2 class="scaffold-dialog-title">Local overlay</h2>
          <p class="scaffold-dialog-description">Close this card to return to the page.</p>
          <AppButton class="scaffold-close" @click="overlayOpen = false">Close overlay</AppButton>
        </AppCard>
      </div>
    </main>
  </AppConfigProvider>
</template>

<style>
.scaffold-root {
  position: relative;
  box-sizing: border-box;
  width: 100%;
  height: 100%;
  min-height: 560px;
  padding: 32px;
  background: #18181c;
  color: #eeeeee;
  font-size: 16px;
  line-height: 24px;
}

.scaffold-content {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 16px;
  width: 360px;
  max-width: 100%;
}

.scaffold-title {
  margin: 0;
  font-size: 24px;
  line-height: 32px;
}

.scaffold-description {
  margin: 0;
  color: #b5b5bd;
}

.scaffold-row {
  display: flex;
  align-items: center;
  gap: 16px;
  min-height: 36px;
}

.scaffold-count,
.scaffold-switch-state,
.scaffold-delayed-count,
.scaffold-selection {
  margin: 0;
}

.scaffold-select {
  width: 260px;
}

.scaffold-backdrop {
  position: absolute;
  inset: 0;
  z-index: 100;
  display: flex;
  align-items: center;
  justify-content: center;
  background: rgba(0, 0, 0, 0.65);
}

.scaffold-dialog {
  width: 360px;
  max-width: 100%;
}

.scaffold-dialog-title {
  margin: 0 0 16px;
  font-size: 20px;
  line-height: 28px;
}

.scaffold-dialog-description {
  margin: 0 0 20px;
}
</style>
