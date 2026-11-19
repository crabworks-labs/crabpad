<script setup>
import { ref } from 'vue'
const active=ref(false)
const box=ref(null)
const events=ref([])
globalThis.VLINE.mediaProbe=()=>JSON.stringify({active:active.value,events:[...events.value],rect:box.value?.getBoundingClientRect()})
</script>
<template>
  <main class="media-page">
    <button data-probe="toggle" @click="active=!active">Toggle native motion</button>
    <div ref="box" data-probe="box" class="media-box" :class="{ active }"
      @transitionend="events.push('transitionend')" @animationend="events.push('animationend')">Media author</div>
  </main>
</template>
<style scoped>
.media-page { position:absolute; inset:0; background:#f0f4f8; color:#20384c; }
button { position:absolute; left:24px; top:24px; }
.media-box { position:absolute; left:40px; top:96px; width:180px; height:80px; background:#e82838; transition:width 200ms linear; }
.media-box.active { width:260px; animation:author-color 200ms linear forwards; }
@keyframes author-color { from { background:#e82838; } to { background:#2858e8; } }
@media (max-width:600px) { .media-box { left:16px; width:140px; } .media-box.active { width:220px; } }
@media (prefers-color-scheme:dark) { .media-page { background:#18181c; color:#e8e8ea; } }
@media (prefers-reduced-motion:reduce) {
  .media-box { transition:none !important; }
  .media-box.active { animation:none !important; background:#2858e8; }
}
</style>
