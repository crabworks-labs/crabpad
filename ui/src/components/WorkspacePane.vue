<script setup lang="ts">
/** 工作区侧栏（P4 文件夹工作区，N++ Folder as Workspace 对齐）：
 * 根 = ui.workspaceRoot（文件菜单「打开文件夹为工作区」经宿主目录对话框选择）；
 * 目录懒加载展开（workspaceList → workspaceEntries），文件点击即打开（fileOpen）。
 * 渲染采用「扁平化可见行」：expanded 集合 DFS 拍平为带 depth 的行数组，
 * 任意层级目录均支持，免递归组件。 */

import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { onHostMessage, sendFileOpen, sendWorkspaceList } from '../bridge/client'
import type { HostMessage } from '../bridge/protocol'
import { t } from '../i18n'
import { basename } from '../stores/documents'
import { useUi } from '../stores/ui'

interface Entry {
  name: string
  dir: boolean
  size: number
}

interface VisibleNode {
  path: string
  name: string
  dir: boolean
  depth: number
}

const ui = useUi()

/** path → 条目缓存（展开过的目录；加载中/失败态一并记录） */
const entries = reactive<Record<string, { loading: boolean; error: string; items: Entry[] }>>({})
/** 展开中的目录集合 */
const expanded = ref(new Set<string>())

/** join 工具（宿主路径统一 '\'，双分隔兼容） */
function joinPath(dir: string, name: string): string {
  return dir.endsWith('\\') || dir.endsWith('/') ? `${dir}${name}` : `${dir}\\${name}`
}

/** 扁平化可见行：从根 DFS，仅深入 expanded 目录 */
const visibleNodes = computed<VisibleNode[]>(() => {
  const root = ui.workspaceRoot
  if (root === null) return []
  const out: VisibleNode[] = []
  const walk = (dir: string, depth: number): void => {
    const slot = entries[dir]
    if (slot === undefined) return
    for (const e of slot.items) {
      const p = joinPath(dir, e.name)
      out.push({ path: p, name: e.name, dir: e.dir, depth })
      if (e.dir && expanded.value.has(p)) walk(p, depth + 1)
    }
  }
  walk(root, 0)
  return out
})

function ensureLoaded(path: string): void {
  if (entries[path] !== undefined) return
  entries[path] = { loading: true, error: '', items: [] }
  sendWorkspaceList(path)
}

function toggleDir(path: string): void {
  const next = new Set(expanded.value)
  if (next.has(path)) {
    next.delete(path)
  } else {
    next.add(path)
    ensureLoaded(path)
  }
  expanded.value = next
}

function openFile(path: string): void {
  sendFileOpen(path)
}

function handleMsg(msg: HostMessage): void {
  if (msg.t !== 'workspaceEntries') return
  const slot = entries[msg.path]
  if (slot === undefined) return
  slot.loading = false
  if (msg.error !== undefined) {
    slot.error = msg.error
    slot.items = []
    return
  }
  slot.error = ''
  slot.items = msg.entries
}

/** 工作区根变更：清空缓存并预载根层 */
watch(
  () => ui.workspaceRoot,
  (root) => {
    for (const k of Object.keys(entries)) delete entries[k]
    expanded.value = new Set()
    if (root !== null) {
      entries[root] = { loading: true, error: '', items: [] }
      sendWorkspaceList(root)
    }
  },
  { immediate: true },
)

/** 关闭侧栏（保留 workspaceRoot——视图菜单可再唤起同一工作区） */
function closePane(): void {
  ui.workspaceVisible = false
}

let offHost: (() => void) | null = null
onMounted(() => {
  offHost = onHostMessage(handleMsg)
})
onBeforeUnmount(() => {
  offHost?.()
  offHost = null
})
</script>

<template>
  <aside v-if="ui.workspaceRoot !== null" class="workspace-pane">
    <div class="workspace-head">
      <span class="workspace-root" :title="ui.workspaceRoot">{{ basename(ui.workspaceRoot) }}</span>
      <button type="button" class="cond-remove" :title="t('ws.collapse')" @click="closePane">&#x2715;</button>
    </div>
    <div class="workspace-body">
      <div
        v-for="n in visibleNodes"
        :key="n.path"
        :class="n.dir ? 'ws-node ws-dir' : 'ws-node ws-file'"
        :style="{ paddingLeft: `${8 + n.depth * 16}px` }"
        :title="n.path"
        @click="n.dir ? toggleDir(n.path) : openFile(n.path)"
      >
        <span v-if="n.dir" class="ws-arrow">{{ expanded.has(n.path) ? '▾' : '▸' }}</span>
        <span v-else class="ws-arrow ws-file-dot">&#x25CF;</span>
        <span class="ws-name">{{ n.name }}</span>
      </div>
      <div v-if="entries[ui.workspaceRoot]?.loading" class="ws-status">{{ t('common.loading') }}</div>
      <div v-else-if="entries[ui.workspaceRoot]?.error !== ''" class="ws-status ws-error">
        {{ entries[ui.workspaceRoot]?.error }}
      </div>
      <div v-else-if="visibleNodes.length === 0" class="ws-status">{{ t('ws.empty') }}</div>
    </div>
  </aside>
</template>
