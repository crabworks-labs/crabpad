<script setup lang="ts">
/** 预览面板（P3 Task 1+2 + P4 SVG）：右侧分屏渲染当前标签（Markdown / SVG）。
 * - Markdown 渲染管线：loadPreviewLibs（vendored marked+DOMPurify）→ renderMarkdown
 *   （净化 HTML）→ DOMParser 离散文档改写 <img>（远程 → 懒加载占位盒；本地 → 挂起占位盒，
 *   src 不落入 DOM，浏览器不会先行拉取）→ v-html 挂载后消费占位盒
 *   （本地经 readImage 桥取 data URL 并缓存；远程点击或 autoLoadRemoteImages 直载）。
 * - SVG 渲染管线（P4）：model 内容 → svgToDataUrl → 单 <img>（浏览器安全静态模式，
 *   脚本不执行、外链不加载）；残缺 SVG 由 img onerror 显示错误盒，不打断输入。
 * - 重渲染：documents.contentVersion / activeIndex 变化 → 300ms 防抖；
 *   渲染代数隔离迟到图片回包；滚动比例跨渲染近似保持。
 * - 滚动同步（Task 2，仅 Markdown）：编辑器 → ui.previewScrollRatio → 本面板 scrollTo；
 *   本面板滚动 → 反向比例 → editor.setScrollTop。双向各 100ms 节流 + syncing
 *   守卫 + 微差忽略，避免反馈回环；任一侧无溢出则跳过该方向同步（SVG 单图
 *   无溢出，双向守卫天然跳过，零特判）。
 * 注意：分栏比例 P3 v1 固定 50/50（不做拖拽分隔条）。 */

import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { onHostMessage, sendReadImage } from '../bridge/client'
import type { HostMessage } from '../bridge/protocol'
import { t } from '../i18n'
import { loadPreviewLibs, previewKind, renderMarkdown, svgToDataUrl } from '../preview'
import { pluginPreviewerFor } from '../plugins/registry'
import { useDocuments } from '../stores/documents'
import { useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'

const docs = useDocuments()
const settings = useSettings()
const ui = useUi()

const body = ref<HTMLElement | null>(null)
/** v-html 绑定的净化 HTML（Markdown；已含图片占位盒改写） */
const html = ref('')
/** SVG 预览 data URL（P4；kind 为 svg 时 html 置空、本值驱动 <img>） */
const svgUrl = ref('')
/** SVG img 解码失败标记（onerror 置位 → 错误盒；编辑中间态正常现象） */
const svgError = ref(false)

/* ---- 渲染（防抖 300ms + 代数隔离） ---- */

/** 渲染代数：防抖竞态 / 图片回包迟到时作废旧 DOM 引用 */
let renderGeneration = 0
let renderTimer: number | undefined

function scheduleRender(): void {
  if (renderTimer !== undefined) window.clearTimeout(renderTimer)
  renderTimer = window.setTimeout(() => {
    renderTimer = undefined
    void render()
  }, 300)
}

async function render(): Promise<void> {
  const gen = ++renderGeneration
  const tab = docs.activeTab
  if (tab === null) {
    html.value = ''
    svgUrl.value = ''
    svgError.value = false
    return
  }
  // SVG 分支（P4）：data URL 单图，不依赖预览库；错误态由 img onerror 呈现
  if (previewKind(tab) === 'svg') {
    svgUrl.value = svgToDataUrl(tab.model.getValue())
    svgError.value = false
    html.value = ''
    return
  }
  // 插件预览分支（P-C）：ctx.preview.register 的渲染函数（完全信任模型，不净化；
  // string 按 HTML 走 v-html 管线，HTMLElement 序列化 outerHTML——v-html 单通道
  // 统一渲染，避免 DOM 直挂与 Vue 响应式互相打架；渲染抛错显示错误盒不打断输入）
  const pluginRender = pluginPreviewerFor({ path: tab.path, languageId: tab.model.getLanguageId() })
  if (pluginRender !== null) {
    svgUrl.value = ''
    svgError.value = false
    try {
      const out = await pluginRender(tab.model.getValue())
      html.value = typeof out === 'string' ? out : out.outerHTML
    } catch (err) {
      html.value = `<p class="preview-fatal">${err instanceof Error ? err.message : String(err)}</p>`
    }
    return
  }
  svgUrl.value = ''
  try {
    await loadPreviewLibs()
  } catch (err) {
    console.error('[preview] 预览库装载失败', err)
    html.value = `<p class="preview-fatal">${t('pv.fatal')}</p>`
    return
  }
  if (gen !== renderGeneration) return // 等待期间又排了新渲染
  const el = body.value
  const ratio = el !== null && el.scrollHeight - el.clientHeight > 0
    ? el.scrollTop / (el.scrollHeight - el.clientHeight)
    : 0
  html.value = transformImages(renderMarkdown(tab.model.getValue()), tab.path)
  await nextTick()
  if (gen !== renderGeneration || body.value === null) return
  consumeImageSlots(gen)
  restoreScroll(ratio)
}

/** 重渲染后按渲染前比例恢复滚动（内容增减时近似保持视位） */
function restoreScroll(ratio: number): void {
  const el = body.value
  if (el === null || el.scrollHeight - el.clientHeight <= 0) return
  el.scrollTop = ratio * (el.scrollHeight - el.clientHeight)
}

/** 净化 HTML → DOMParser 离散文档里改写 img（离散文档不触发资源加载）：
 * 远程（http/https）→ .remote-img 占位盒（点击/自动加载）；本地 → .img-pending
 * 占位盒（挂起等待 readImage 回包）；无法解析（未保存标签/空 src）→ 直接错误盒 */
function transformImages(sanitized: string, basePath: string | null): string {
  const doc = new DOMParser().parseFromString(sanitized, 'text/html')
  for (const img of Array.from(doc.querySelectorAll('img'))) {
    const src = img.getAttribute('src') ?? ''
    const box = doc.createElement('div')
    if (src.startsWith('http://') || src.startsWith('https://')) {
      box.className = 'remote-img'
      box.dataset.src = src
      box.textContent = t('pv.remote')
    } else {
      const resolved = resolveLocalPath(src, basePath)
      if (resolved === null) {
        box.className = 'img-error'
        box.textContent = t('pv.imgFail')
      } else {
        box.className = 'img-pending'
        box.dataset.src = resolved
        box.textContent = t('pv.imgLoading')
      }
    }
    img.replaceWith(box)
  }
  return doc.body.innerHTML
}

/** 相对图片路径 → 基于 md 文件目录的绝对路径；绝对路径原样（正反斜杠宿主均可处理）；
 * 剥离 URL 查询/锚点尾巴；未保存标签（无 basePath）无法解析返回 null */
function resolveLocalPath(src: string, basePath: string | null): string | null {
  const clean = src.split('#')[0].split('?')[0]
  if (clean === '' || basePath === null) return null
  if (/^[a-zA-Z]:[\\/]/.test(clean) || clean.startsWith('/') || clean.startsWith('\\')) return clean
  const i = Math.max(basePath.lastIndexOf('/'), basePath.lastIndexOf('\\'))
  const dir = i >= 0 ? basePath.slice(0, i) : ''
  return dir === '' ? clean : `${dir}/${clean}`
}

/* ---- 图片占位盒消费（本地 readImage / 远程懒加载） ---- */

/** 图片 data URL 缓存（path → dataUrl；空串 = 已知错误，避免重复请求） */
const imageCache = new Map<string, string>()
/** 在途 readImage 请求（path 回包匹配 + 代数/连接性校验后替换 DOM） */
const pendingSlots: { path: string; slot: HTMLElement; gen: number }[] = []

/** 挂载后消费占位盒：本地 → readImage（缓存命中直接替换）；远程 → 按设置自动加载 */
function consumeImageSlots(gen: number): void {
  const el = body.value
  if (el === null) return
  for (const slot of Array.from(el.querySelectorAll<HTMLElement>('.img-pending'))) {
    const path = slot.dataset.src
    if (path === undefined) continue
    const cached = imageCache.get(path)
    if (cached !== undefined) {
      applyImage(slot, cached)
      continue
    }
    pendingSlots.push({ path, slot, gen })
    sendReadImage(path)
  }
  if (settings.editor.autoLoadRemoteImages) {
    for (const box of Array.from(el.querySelectorAll<HTMLElement>('.remote-img'))) loadRemote(box)
  }
}

/** imageData 回包：入缓存 + 替换所有同 path 在途占位盒（脱管元素跳过） */
function onHostMsg(msg: HostMessage): void {
  if (msg.t !== 'imageData') return
  const dataUrl = msg.error !== undefined ? '' : msg.dataUrl
  imageCache.set(msg.path, dataUrl)
  for (let i = pendingSlots.length - 1; i >= 0; i--) {
    const it = pendingSlots[i]
    if (it.path !== msg.path) continue
    pendingSlots.splice(i, 1)
    if (it.gen === renderGeneration && it.slot.isConnected) applyImage(it.slot, dataUrl)
  }
}

/** 占位盒 → 真 img（dataUrl）；空 dataUrl = 已知错误 → 错误盒 */
function applyImage(slot: HTMLElement, dataUrl: string): void {
  if (!slot.isConnected) return
  if (dataUrl === '') {
    slot.className = 'img-error'
    slot.textContent = t('pv.imgFail')
    return
  }
  const img = document.createElement('img')
  img.src = dataUrl
  img.alt = ''
  slot.replaceWith(img)
}

/** 远程占位盒 → 真实 img（点击 / autoLoadRemoteImages 直载）；失败换红框 */
function loadRemote(box: HTMLElement): void {
  const src = box.dataset.src
  if (src === undefined || box.classList.contains('loading')) return
  box.classList.add('loading')
  box.textContent = t('pv.imgLoading')
  const img = document.createElement('img')
  img.addEventListener('load', () => box.replaceWith(img))
  img.addEventListener('error', () => {
    box.classList.remove('loading')
    box.classList.add('img-error')
    box.textContent = t('pv.loadFail')
  })
  img.src = src
}

/** 容器级点击委托：远程占位盒点击加载；li 本体点击折叠/展开嵌套子列表 */
function onBodyClick(ev: MouseEvent): void {
  const t = ev.target
  if (!(t instanceof Element)) return
  const remote = t.closest('.remote-img')
  if (remote instanceof HTMLElement) {
    loadRemote(remote)
    return
  }
  // 嵌套列表折叠（Task 9）：仅响应点击 li 元素本体（含 ::marker 区）；
  // 子元素（文字/复选框/代码块）点击不触发，正在框选文字时也跳过
  if (t.tagName === 'LI' && window.getSelection()?.toString() === '') {
    const li = t as HTMLLIElement
    if (li.querySelector(':scope > ul, :scope > ol') !== null) {
      li.classList.toggle('collapsed')
    }
  }
}

/* ---- 滚动同步（Task 2）：双向节流 100ms + syncing 守卫 + 微差忽略 ---- */

/** 同步守卫：本面板程序性滚动后的 scroll 事件回声在此窗口内被忽略 */
let syncing = false
let syncTimer: number | undefined

/** 编辑器 → 预览：ui.previewScrollRatio（EditorHost 节流写入） */
watch(
  () => ui.previewScrollRatio,
  (ratio) => {
    const el = body.value
    if (el === null || syncing) return
    if (el.scrollHeight - el.clientHeight <= 0) return // 本侧无溢出不同步
    const top = ratio * (el.scrollHeight - el.clientHeight)
    if (Math.abs(top - el.scrollTop) < 2) return // 回声/微差忽略，防乒乓
    syncing = true
    el.scrollTop = top
    window.setTimeout(() => {
      syncing = false
    }, 100)
  },
)

/** 预览 → 编辑器：滚动事件 → 反向比例 → editor.setScrollTop（像素比例折算，
 * 等价于按 ratio*行数定位首行；节流 100ms 尾沿应用） */
function onPreviewScroll(): void {
  if (syncing || syncTimer !== undefined) return
  syncTimer = window.setTimeout(() => {
    syncTimer = undefined
    const el = body.value
    const editor = docs.editor
    if (el === null || editor === null || editor.getModel() === null) return
    if (el.scrollHeight - el.clientHeight <= 0) return // 本侧无溢出不同步
    const esh = editor.getScrollHeight()
    const evh = editor.getLayoutInfo().height
    if (esh - evh <= 0) return // 编辑器无溢出不同步
    const top = (el.scrollTop / (el.scrollHeight - el.clientHeight)) * (esh - evh)
    if (Math.abs(top - editor.getScrollTop()) < 2) return // 回声/微差忽略，防乒乓
    editor.setScrollTop(top)
  }, 100)
}

/* ---- 生命周期 ---- */

let offHost: (() => void) | null = null

onMounted(() => {
  offHost = onHostMessage(onHostMsg)
  void render() // 首渲染立即（后续走 300ms 防抖）
})

watch(
  () => [docs.contentVersion, docs.activeIndex] as const,
  () => scheduleRender(),
)

onBeforeUnmount(() => {
  offHost?.()
  if (renderTimer !== undefined) window.clearTimeout(renderTimer)
  if (syncTimer !== undefined) window.clearTimeout(syncTimer)
  pendingSlots.length = 0
})
</script>

<template>
  <div class="preview-pane">
    <!-- SVG 分支（P4）：单 img 居中自适应；onerror → 错误盒（编辑中间态不打断输入） -->
    <div v-if="svgUrl !== ''" ref="body" class="preview-body preview-svg" @scroll="onPreviewScroll">
      <div v-if="svgError" class="img-error">{{ t('pv.imgFail') }}</div>
      <img v-else :src="svgUrl" alt="" @error="svgError = true" />
    </div>
    <div
      v-else
      ref="body"
      class="preview-body"
      v-html="html"
      @scroll="onPreviewScroll"
      @click="onBodyClick"
    ></div>
  </div>
</template>
