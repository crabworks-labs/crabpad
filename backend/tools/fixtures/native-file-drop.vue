<script setup>
import { ref } from 'vue'

const phase = ref('idle')
const text = ref('Drop text files here')
let names = [], bytes = [], copied = [], released = false, protectedMode = false, immutable = false
let position = [], error = ''

function hover(event) {
  protectedMode = event.dataTransfer.types.includes('Files') && event.dataTransfer.files.length === 0
  phase.value = 'hover'
  event.preventDefault()
}

async function drop(event) {
  const files = Array.from(event.dataTransfer.files)
  position = [event.clientX, event.clientY]
  names = files.map(file => file.name)
  immutable = Object.isFrozen(event.dataTransfer.files) && files.every(file => Object.isFrozen(file) && !('path' in file))
  phase.value = 'reading'
  const results = await Promise.all(files.map(async file => {
    const [value, buffer] = await Promise.all([file.text(), file.arrayBuffer()])
    return { value, bytes: Array.from(new Uint8Array(buffer)) }
  }))
  copied = results.map(result => result.value)
  bytes = results.map(result => result.bytes)
  text.value = copied.join(' | ')
  await Promise.all(files.map(file => file.release()))
  try { await files[0].text() } catch (cause) { released = /released/i.test(cause.message) }
  phase.value = 'complete'
}

function failure(event) {
  error = event.error
  phase.value = 'failed'
}

globalThis.__nativeFileProbe = () => ({ phase: phase.value, text: text.value, names, bytes, copied,
  released, protectedMode, immutable, position, error })
</script>

<template>
  <section class="page">
    <div class="drop-zone" data-probe="files" @dragover="hover" @drop="drop" @fileerror="failure">
      <p>{{ phase }}</p>
      <p>{{ text }}</p>
    </div>
  </section>
</template>

<style scoped>
.page { display: block; padding: 16px; }
.drop-zone { display: block; width: 260px; height: 100px; padding: 12px; background: #e6f4ff; border: 2px solid #2466b5; user-select: text; }
p { display: block; margin: 0; font-size: 16px; line-height: 24px; color: #14283c; }
</style>
