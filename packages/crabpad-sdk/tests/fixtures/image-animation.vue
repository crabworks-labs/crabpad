<script setup>
import { ref } from 'vue'
const visible = ref(true)
const loads = ref([0, 0])
const sizes = ref(['pending', 'pending'])
const record = (index, event) => {
  loads.value[index]++
  sizes.value[index] = event.target.naturalWidth + 'x' + event.target.naturalHeight
}
globalThis.__animationFixture = {
  snapshot: () => ({ visible: visible.value, loads: [...loads.value], sizes: [...sizes.value] }),
  command(raw) { const command = JSON.parse(raw); visible.value = command.visible; return '' },
}
</script>
<template>
  <main style="position:absolute;left:0;top:0;width:320px;height:180px;background:#f0f4f8">
    <h1 style="position:absolute;left:16px;top:4px;font-size:18px;line-height:28px;margin:0;color:#20384c">GIF / WebP · Native Vue</h1>
    <img v-if="visible" src="finite.gif" @load="record(0, $event)" style="position:absolute;left:16px;top:40px;width:96px;height:96px" />
    <img v-if="visible" src="infinite.webp" @load="record(1, $event)" style="position:absolute;left:176px;top:40px;width:96px;height:96px" />
    <p style="position:absolute;left:16px;top:140px;margin:0;font-size:12px;color:#20384c">GIF {{ sizes[0] }} / load {{ loads[0] }}</p>
    <p style="position:absolute;left:176px;top:140px;margin:0;font-size:12px;color:#20384c">WebP {{ sizes[1] }} / load {{ loads[1] }}</p>
  </main>
</template>
