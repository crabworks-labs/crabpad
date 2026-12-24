<script setup lang="ts">
/** 预览面板（P3→内置格式插件化收敛）：右侧分屏渲染当前标签（插件预览器唯一通道）。
 * - 渲染管线：pluginPreviewerFor 命中 → 渲染函数（可异步，如 markdown 插件装载
 *   vendored marked+DOMPurify 后净化）→ DOM 无关的 img 标签改写器（避免依赖原生
 *   QuickJS 不提供的 DOMParser）→ v-html 由 V 线展开为白名单真实节点树；本地图由
 *   readImage 桥异步取回后重渲染，data: 图直接交原生图像管线。
 * - img 加载失败（残缺 SVG 等）：容器捕获期 error 委托 → 错误提示盒，不打断输入。
 * - 重渲染：documents.contentVersion / activeIndex 变化 → 300ms 防抖；
 *   渲染代数隔离迟到图片回包；渲染期冻结滚动同步，完成后块级锚点重测。
 * - 滚动同步（锚点版）：编辑器推「行序比值」（ui.previewEditorSync，RAF 节流）
 *   → 本面板按块级锚点插值 scrollTo（anchorSync.ts 纯函数）；本面板滚动 →
 *   锚点反推行序比值 → editor.setScrollTop。方向锁双保险：程序性写入后 150ms
 *   屏蔽自身回声反推；预览用户滚动中 150ms 屏蔽编辑器推送——旧「双侧像素比例
 *   + 100ms 定时器」在长文档上乒乓拉扯（滚动一哏一哏主因），已废弃。
 * - 图片占位稳定：已加载过的本地图在重渲染时直接复用缓存的 data URL（不再打回
 *   占位盒再换回），scrollHeight 不跳变。
 * - 预览全屏：ui.previewFullscreen 时预览独占编辑区（App.vue class），工具条
 *   按钮/Esc 退出。
 * 组件形态（naive 批次二）：全屏退出钮 `.preview-exit-fullscreen` 改
 * `AppButton size="tiny"`，其 `position/top/right/z-index` 三条定位声明由原类规则
 * 改为行内 style——naive `.n-button` 自带 `position: relative`，行内优先级压得住。 */

import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { AppButton } from 'crabpad-ui'
import { onHostMessage, sendReadImage } from '../bridge/client'
import type { HostMessage } from '../bridge/protocol'
import { t } from '../i18n'
import { pluginPreviewerFor } from '../plugins/registry'
import { msgState } from '../msgbox'
import { escapeHtmlAttribute, escapeHtmlText, rewriteHtmlImageTags } from '../preview/htmlImages'
import { lineRatioToScrollTop, measureAnchors, scrollTopToLineRatio } from '../preview/anchorSync'
import { useDocuments } from '../stores/documents'
import { useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'

const docs = useDocuments()
const settings = useSettings()
const ui = useUi()

const body = ref<HTMLElement | null>(null)
/** v-html 绑定的 HTML（插件渲染器产出，已含图片占位盒改写） */
const html = ref('')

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
    renderFrozen = false
    return
  }
  renderFrozen = true // 渲染/换树期间冻结双向滚动同步（防半树状态下的错位回写）
  // 插件渲染结果一律视为不可信：字符串与 HTMLElement 序列化结果共用 v-html，
  // 由原生 renderer-ops 的白名单解析器在最终插入点过滤标签、属性与 URL；渲染抛错
  // 显示安全转义后的错误盒，不打断输入。
  const pluginRender = pluginPreviewerFor({ path: tab.path, languageId: tab.model.getLanguageId() })
  if (pluginRender === null) {
    html.value = ''
    renderFrozen = false
    return
  }
  try {
    const out = await pluginRender(tab.model.getValue())
    if (gen !== renderGeneration) return // 异步等待期间又排了新渲染
    const raw = typeof out === 'string' ? out : out.outerHTML
    const requestedImages = new Set<string>()
    html.value = transformImages(raw, tab.path, requestedImages)
    await nextTick()
    if (gen !== renderGeneration || body.value === null) return
    for (const path of requestedImages) {
      if (imageCache.has(path) || pendingImages.has(path)) continue
      pendingImages.add(path)
      sendReadImage(path)
    }
  } catch (err) {
    if (gen !== renderGeneration) return
    const message = err instanceof Error ? err.message : String(err)
    html.value = `<p class="preview-fatal">${escapeHtmlText(message)}</p>`
    renderFrozen = false
    return
  }
  await nextTick()
  if (gen !== renderGeneration || body.value === null) return
  restoreScroll(ratioBeforeRender())
  scheduleAnchors() // 新内容块级锚点重测（rAF 合并；img 异步加载后再补测）
  renderFrozen = false
}

/* ---- 块级锚点（渲染/图片加载/列表折叠后重测；滚动映射消费） ---- */

let anchors: number[] = [0]
let anchorsRaf = 0

function scheduleAnchors(): void {
  if (anchorsRaf !== 0) return
  anchorsRaf = requestAnimationFrame(() => {
    anchorsRaf = 0
    const el = body.value
    if (el !== null) anchors = measureAnchors(el)
  })
}

/** 渲染前快照容器滚动比例（挂载新内容前取旧视位） */
function ratioBeforeRender(): number {
  const el = body.value
  return el !== null && el.scrollHeight - el.clientHeight > 0
    ? el.scrollTop / (el.scrollHeight - el.clientHeight)
    : 0
}

/** 重渲染后按渲染前比例恢复滚动（内容增减时近似保持视位） */
function restoreScroll(ratio: number): void {
  const el = body.value
  if (el === null || el.scrollHeight - el.clientHeight <= 0) return
  el.scrollTop = ratio * (el.scrollHeight - el.clientHeight)
}

/** 在 DOM 无关的字符串层改写图片：本地走 readImage；外网资源保持占位或显式失败。
 * Vline 不联网，且其 DOMParser/querySelectorAll/replaceWith 是刻意缺省的浏览器面。 */
function transformImages(sanitized: string, basePath: string | null, requested: Set<string>): string {
  return rewriteHtmlImageTags(sanitized, (attrs) => {
    const src = attrs.src?.trim() ?? ''
    const alt = attrs.alt ?? ''
    const error = (message: string): string => `<div class="img-error">${escapeHtmlText(message)}</div>`
    if (src === '') return error(t('pv.imgFail'))
    if (/^data:image\//i.test(src)) {
      if (failedImageSources.has(src)) return error(t('pv.imgFail'))
      return `<img src="${escapeHtmlAttribute(src)}" alt="${escapeHtmlAttribute(alt)}" />`
    }
    if (/^data:/i.test(src)) return error(t('pv.imgFail'))
    if (/^https?:\/\//i.test(src)) {
      // Vline image IO is deliberately offline and accepts only data/file/app.local sources.
      // Keep an explicit placeholder instead of issuing a request that the host must reject.
      if (settings.editor.autoLoadRemoteImages || remoteLoadFailures.has(src)) return error(t('pv.remoteUnavailable'))
      return `<div class="remote-img" data-src="${escapeHtmlAttribute(src)}">${escapeHtmlText(t('pv.remote'))}</div>`
    }
    const resolved = resolveLocalPath(src, basePath)
    if (resolved === null) return error(t('pv.imgFail'))
    const cached = imageCache.get(resolved)
    if (cached === undefined) {
      requested.add(resolved)
      return `<div class="img-pending" data-src="${escapeHtmlAttribute(resolved)}">${escapeHtmlText(t('pv.imgLoading'))}</div>`
    }
    if (cached === '' || failedImageSources.has(cached)) return error(t('pv.imgFail'))
    return `<img src="${escapeHtmlAttribute(cached)}" alt="${escapeHtmlAttribute(alt)}" />`
  })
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
/** 在途本地图路径；readImage 回包后缓存并重渲染 HTML 片段，不改假 DOM 子树。 */
const pendingImages = new Set<string>()
/** 原生图片解码失败的 data URL；避免重渲染后再次触发同一失败。 */
const failedImageSources = new Set<string>()
/** 外网图片不由 Vline 联网；用户点击后显示明确失败态。 */
const remoteLoadFailures = new Set<string>()

/** 挂载后消费占位盒：本地 → readImage（缓存命中直接替换）；远程 → 按设置自动加载 */
function onHostMsg(msg: HostMessage): void {
  if (msg.t !== 'imageData') return
  pendingImages.delete(msg.path)
  imageCache.set(msg.path, msg.error !== undefined ? '' : msg.dataUrl)
  scheduleRender()
}

function onBodyClick(ev: MouseEvent): void {
  const target = ev.target as HTMLElement | null
  if (target === null || typeof target.tagName !== 'string') return
  if (target.classList?.contains('remote-img') || String(target.getAttribute('class') ?? '').split(/\s+/).includes('remote-img')) {
    const src = target.getAttribute('data-src')
    if (src) {
      remoteLoadFailures.add(src)
      scheduleRender()
    }
    return
  }
  // Keep nested-list folding without relying on browser-only Element.closest/querySelector.
  if (target.tagName === 'LI' && (window.getSelection?.()?.toString() ?? '') === '') {
    const hasNestedList = Array.from(target.children ?? []).some((child) => child.tagName === 'UL' || child.tagName === 'OL')
    if (hasNestedList) {
      target.classList.toggle('collapsed')
      scheduleAnchors()
    }
  }
}

function onImgError(ev: Event): void {
  const img = ev.target as HTMLElement | null
  if (img === null || String(img.tagName ?? '').toUpperCase() !== 'IMG') return
  const src = img.getAttribute('src') ?? ''
  if (src === '') return
  failedImageSources.add(src)
  scheduleRender()
}

/* ---- 滚动同步（锚点版）：方向锁双保险 + 渲染冻结 + 块级锚点插值 ---- */

/** 程序性写入 scrollTop 后的时间窗：屏蔽自身 scroll 回声（不反推编辑器） */
let programmaticUntil = 0
/** 预览用户滚动中的时间窗：屏蔽编辑器推送（滚动续滚刷新该窗） */
let userScrollingUntil = 0
/** 渲染/换树期间冻结双向同步 */
let renderFrozen = false
let reverseRaf = 0

/** 编辑器 → 预览：行序比值 → 块级锚点插值 → 程序性滚动（回声由 programmaticUntil 屏蔽） */
watch(
  () => ui.previewEditorSync,
  (sync) => {
    if (sync === null || renderFrozen) return
    const el = body.value
    if (el === null) return
    const max = el.scrollHeight - el.clientHeight
    if (max <= 0) return // 本侧无溢出不同步
    if (Date.now() < userScrollingUntil) return // 预览用户滚动主导，方向锁生效
    const top = lineRatioToScrollTop(anchors, max, sync.lineRatio)
    if (Math.abs(top - el.scrollTop) < 2) return // 回声/微差忽略，防乒乓
    programmaticUntil = Date.now() + 150
    el.scrollTop = top
  },
)

/** 预览 → 编辑器：scroll 事件（RAF 合并）→ 锚点反推行序比值 → 编辑器像素折算。
 * 程序性回声（programmaticUntil 窗内）直接丢弃；用户滚动刷新 userScrollingUntil。 */
function onPreviewScroll(): void {
  if (renderFrozen) return
  const now = Date.now()
  if (now < programmaticUntil) return
  userScrollingUntil = now + 150
  if (reverseRaf !== 0) return
  reverseRaf = requestAnimationFrame(() => {
    reverseRaf = 0
    const el = body.value
    const editor = docs.editor
    if (el === null || editor === null || editor.getModel() === null) return
    const max = el.scrollHeight - el.clientHeight
    if (max <= 0) return // 本侧无溢出不同步
    const esh = editor.getScrollHeight()
    const evh = editor.getLayoutInfo().height
    if (esh - evh <= 0) return // 编辑器无溢出不同步
    const lineRatio = scrollTopToLineRatio(anchors, max, el.scrollTop)
    const top = lineRatio * (esh - evh)
    if (Math.abs(top - editor.getScrollTop()) < 2) return // 回声/微差忽略，防乒乓
    editor.setScrollTop(top)
  })
}

/** 预览全屏：Esc 退出（弹窗/查找面板打开时让位，不抢 Esc） */
function onGlobalKeydown(ev: KeyboardEvent): void {
  if (ev.key !== 'Escape' || !ui.previewFullscreen) return
  if (msgState.current !== null) return
  if (ui.findPanelVisible) return
  ui.exitPreviewFullscreen()
  ev.stopPropagation()
}

/* ---- 生命周期 ---- */

let offHost: (() => void) | null = null

onMounted(() => {
  offHost = onHostMessage(onHostMsg)
  window.addEventListener('keydown', onGlobalKeydown)
  void render() // 首渲染立即（后续走 300ms 防抖）
})

watch(
  () => [docs.contentVersion, docs.activeIndex] as const,
  () => scheduleRender(),
)

watch(
  () => settings.editor.autoLoadRemoteImages,
  () => scheduleRender(),
)

onBeforeUnmount(() => {
  offHost?.()
  window.removeEventListener('keydown', onGlobalKeydown)
  if (renderTimer !== undefined) window.clearTimeout(renderTimer)
  if (anchorsRaf !== 0) cancelAnimationFrame(anchorsRaf)
  if (reverseRaf !== 0) cancelAnimationFrame(reverseRaf)
  pendingImages.clear()
})
</script>

<template>
  <div class="preview-pane">
    <!-- 预览全屏悬浮退出按钮（仅全屏态渲染） -->
    <AppButton
      v-if="ui.previewFullscreen"
      size="tiny"
      style="position: absolute; top: 10px; right: 14px; z-index: 5"
      :title="t('pv.exitFullscreen')"
      @click="ui.exitPreviewFullscreen()"
    >⤡ {{ t('pv.exitFullscreen') }}</AppButton>
    <!-- 插件预览单通道：v-html + img 错误捕获委托（残缺 SVG data URL → 错误盒） -->
    <div
      ref="body"
      class="preview-body"
      v-html="html"
      @scroll="onPreviewScroll"
      @click="onBodyClick"
      @error.capture="onImgError"
    ></div>
  </div>
</template>
