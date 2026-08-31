<script setup lang="ts">
/** 崩溃恢复横幅（P3 Task 5）：启动期宿主检出异常退出备份（recoveryCandidates）
 *  * 时显示在编辑区顶部（非阻塞、琥珀色底）。「逐个恢复」= 逐文件打开原文 +
 *  * 备份文本覆盖置脏；「忽略并清除」= 删除全部 .bak 并收起。 */

import { tf } from '../i18n'
import { useDocuments } from '../stores/documents'

const docs = useDocuments()
</script>

<template>
  <div class="recovery-banner">
    <span class="recovery-text">{{ tf('recovery.text', docs.recoveryCandidates.length) }}</span>
    <button type="button" class="btn" @click="docs.startRecovery()">{{ tf('recovery.recover') }}</button>
    <button type="button" class="btn" @click="docs.dismissRecovery()">{{ tf('recovery.dismiss') }}</button>
  </div>
</template>
