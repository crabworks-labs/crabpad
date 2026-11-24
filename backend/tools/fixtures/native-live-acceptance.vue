<script setup>
import { defineComponent, h, ref, Transition, onBeforeUnmount } from 'vue'
import {
  AppConfigProvider, AppInput, AppButton, AppCheckbox, AppRadio, AppRadioGroup,
  AppSwitch, AppSelect, AppSlider, AppModal, AppMessageProvider,
  AppNotificationProvider, appDarkTheme, useAppMessage, useAppNotification,
} from 'crabpad-ui'

const text = ref(''), notes = ref(''), checked = ref(false), enabled = ref(false)
const radio = ref('one'), choice = ref('one'), slider = ref(50)
const showModal = ref(false), shown = ref(true), events = ref([]), files = ref([]), released = ref(0)
const fileInput = ref(null)
const options = [{ label: 'One', value: 'one' }, { label: 'Two', value: 'two' }, { label: 'Three', value: 'three' }]
const record = value => { events.value = [...events.value.slice(-11), value] }
async function receiveFiles(values, source) {
  files.value = []
  for (const file of Array.from(values)) {
    try {
      const content = await file.text()
      files.value.push(`${file.name} ${file.size} bytes: ${content}`)
      await file.release()
      released.value++
      record('release-ack')
    } catch (error) { files.value.push(String(error)) }
  }
  record(source)
}
const dropped = event => receiveFiles(event.dataTransfer.files, 'drop')
const picked = event => receiveFiles(event.target.files, 'picked')
const Notices = defineComponent({
  setup() {
    const message = useAppMessage(), notification = useAppNotification()
    let sequence = 0, cycling
    const notify = () => notification.info({
      title: `Notice ${++sequence}`, content: 'Native notification body. Close or activate its action.',
      duration: 0, closable: true,
      action: () => h(AppButton, { onClick: () => record('notice-action') }, { default: () => 'Notice action' }),
    })
    const cycle = () => {
      if (cycling) return
      let count = 0
      cycling = setInterval(() => {
        message.success(`Cycle ${++count}`, { duration: 80, closable: true })
        notification.info({ title: `Cycle notice ${count}`, content: 'Resource-cycle notification', duration: 120, closable: true })
        record(`cycle:${count}`)
        if (count === 20) { clearInterval(cycling); cycling = undefined }
      }, 300)
    }
    onBeforeUnmount(() => { if (cycling) clearInterval(cycling) })
    return () => h('div', { class: 'actions' }, [
      h(AppButton, { onClick: () => message.success(`Message ${++sequence}`, { duration: 0, closable: true }) }, { default: () => 'Persistent message' }),
      h(AppButton, { onClick: notify }, { default: () => 'Persistent notice' }),
      h(AppButton, { onClick: cycle }, { default: () => 'Cycle 20 pairs' }),
      h(AppButton, { onClick: () => { message.destroyAll(); notification.destroyAll(); record('destroy-all') } }, { default: () => 'Clear notices' }),
    ])
  },
})
</script>

<template>
  <AppConfigProvider abstract :theme="appDarkTheme">
    <AppMessageProvider placement="top-right">
      <AppNotificationProvider placement="bottom-right">
        <main class="page">
          <h1>Native acceptance</h1>
          <div class="columns">
            <section>
              <label>Text input</label>
              <AppInput v-model:value="text" placeholder="Type text or IME"
                @focus="record('focus:text')" @input="record('input:text')"
                @compositionstart="record('composition-start')" @compositionupdate="record('composition-update')" @compositionend="record('composition-end')" />
              <p class="echo">Text: {{ text }}</p>
              <label>Textarea</label>
              <AppInput v-model:value="notes" type="textarea" placeholder="Multiline notes" :rows="3" @focus="record('focus:notes')" />
              <p class="echo">Notes: {{ notes }}</p>
              <AppInput value="Read only" readonly />
              <AppInput placeholder="Disabled input" disabled />
              <div class="actions">
                <AppCheckbox v-model:checked="checked">Checkbox</AppCheckbox>
                <AppSwitch v-model:value="enabled" />
                <AppRadioGroup v-model:value="radio" name="acceptance-choice"><AppRadio value="one">One</AppRadio><AppRadio value="two">Two</AppRadio></AppRadioGroup>
              </div>
              <AppSelect v-model:value="choice" :options="options" />
              <AppSlider v-model:value="slider" :step="1" />
              <p class="echo">Controls: {{ checked }} / {{ enabled }} / {{ radio }} / {{ choice }} / {{ slider }}</p>
            </section>
            <section>
              <p class="selectable">Selectable text: CrabPad 中文 alpha beta 12345</p>
              <button class="drop" @click="fileInput.click()" @dragover.prevent @drop.prevent="dropped">Click to choose or drop a UTF-8 file here</button>
              <input ref="fileInput" type="file" accept=".txt,.md,.log,.csv,.json" multiple hidden
                @change="picked" @cancel="record('picker-cancel')" @fileerror="files = [$event.error]; record('picker-error')" />
              <p class="echo">Released: {{ released }}</p>
              <pre class="file-output">{{ files.join('\n') }}</pre>
              <AppButton @click="showModal = true">Open modal</AppButton>
              <AppButton @click="shown = !shown">Toggle motion</AppButton>
              <Transition name="motion" @after-enter="record('entered')" @after-leave="record('left')">
                <div v-if="shown" class="motion-box">Animated card</div>
              </Transition>
              <Notices />
              <pre class="events">{{ events.join('\n') }}</pre>
            </section>
          </div>
          <AppModal v-model:show="showModal" preset="card" title="Acceptance modal" style="width:420px" @after-enter="record('modal-enter')" @after-leave="record('modal-leave')" @esc="record('modal-esc')">
            <AppInput placeholder="Modal input" />
            <template #footer><AppButton @click="showModal = false">Close modal</AppButton></template>
          </AppModal>
        </main>
      </AppNotificationProvider>
    </AppMessageProvider>
  </AppConfigProvider>
</template>

<style scoped>
.page { min-height:700px; padding:24px; color:#eeeeee; background:#18181c; font-family:sans-serif; font-size:15px; line-height:22px; }
h1 { font-size:24px; line-height:32px; margin:0 0 18px; }
.columns { display:flex; gap:24px; }
section { width:420px; display:flex; flex-direction:column; gap:10px; }
.echo { margin:0; min-height:22px; white-space:pre-wrap; }
.actions { display:flex; gap:12px; flex-wrap:wrap; align-items:center; }
.selectable { user-select:text; margin:0; padding:12px; border:1px solid #666; }
.drop { height:80px; border:2px solid #63e2b7; padding:16px; background:transparent; color:inherit; font:inherit; text-align:left; cursor:pointer; }
.drop:focus { outline:2px solid #63e2b7; outline-offset:3px; }
.file-output,.events { min-height:36px; margin:0; font-family:monospace; white-space:pre-wrap; font-size:12px; line-height:16px; }
.motion-box { background:#2556d9; padding:12px; color:white; border-radius:12px; }
.motion-enter-active,.motion-leave-active { transition:opacity 300ms ease,transform 300ms ease; }
.motion-enter-from,.motion-leave-to { opacity:0; transform:translateX(80px); }
.motion-enter-to,.motion-leave-from { opacity:1; transform:translateX(0); }
</style>
