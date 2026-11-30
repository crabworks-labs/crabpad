<script setup>
import { ref } from 'vue'
import { nextCount } from './counter.js'
const count = ref(0)
</script>

<template>
  <main class="page">
    <h1>Native Vue</h1>
    <p>Edit src/crabpad.vue. Rust draws this component without a browser.</p>
    <button class="counter" @click="count = nextCount(count)">Count: {{ count }}</button>
  </main>
</template>

<style>
body { background: #f6f7fb; color: #202431; font-family: sans-serif; font-size: 16px; }
.page { padding: 32px; gap: 16px; display: flex; flex-direction: column; align-items: flex-start; }
h1 { font-size: 28px; line-height: 36px; }
.counter { padding: 12px 24px; background: #2556d9; color: #ffffff; border-radius: 8px; cursor: pointer; }
</style>
