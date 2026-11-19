<script setup>
import { ref } from 'vue'

const input = ref(null), phase = ref('idle'), text = ref('Choose a text file')
let names = [], bytes = [], copies = [], events = [], releases = 0, error = ''
function pick() { input.value.click() }
async function selected(event) {
  const files = Array.from(event.target.files)
  events.push(event.type)
  phase.value = 'reading'
  names = files.map(file => file.name)
  const results = await Promise.all(files.map(async file => {
    const [copy, buffer] = await Promise.all([file.text(), file.arrayBuffer()])
    return { copy, bytes: Array.from(new Uint8Array(buffer)) }
  }))
  copies = results.map(result => result.copy)
  bytes = results.map(result => result.bytes)
  text.value = copies.join(' | ')
  await Promise.all(files.map(async file => { await file.release(); releases++ }))
  phase.value = 'complete'
}
function failed(event) { error = event.error; phase.value = 'failed' }
globalThis.__nativePickerProbe = () => ({ phase: phase.value, names, bytes, copies, events, releases, error,
  value: input.value.value, paths: Array.from(input.value.files).some(file => 'path' in file) })
</script>

<template>
  <main>
    <button data-probe="picker-open" @click="pick">Choose text files</button>
    <input ref="input" type="file" accept=".txt,.md" multiple hidden data-probe="picker-input"
      @input="events.push('input')" @change="selected" @cancel="events.push('cancel')" @fileerror="failed" />
    <p data-probe="picker-output">{{ phase }} {{ text }}</p>
  </main>
</template>

<style scoped>
main { display:block; padding:16px; }
button { display:block; width:200px; height:40px; background:#2466b5; color:white; }
p { display:block; width:300px; font-size:16px; line-height:24px; color:#14283c; background:#e6f4ff; }
</style>
