<script setup lang="ts">
/** 预览面板（P3→内置格式插件化收敛）：右侧分屏渲染当前标签（插件预览器唯一通道）。
 * - 渲染管线：pluginPreviewerFor 命中 → 渲染函数（可异步，如 markdown 插件装载
 *   vendored marked+DOMPurify 后净化）→ DOMParser 离散文档改写 <img>
 *   （data: URL 跳过；远程 → 懒加载占位盒；本地 → 挂起占位盒，src 不落入 DOM，
 *   浏览器不会先行拉取）→ v-html 挂载后消费占位盒
 *   （本地经 readImage 桥取 data URL 并缓存；远程点击或 autoLoadRemoteImages 直载）。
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
import { AppButton } from './native'
import { onHostMessage, sendReadImage } from '../bridge/client'
import type { HostMessage } from '../bridge/protocol'
import { t } from '../i18n'
import { pluginPreviewerFor } from '../plugins/registry'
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
  // 插件预览分支（P-C）：ctx.preview.register 的渲染函数（完全信任模型，不净化；
  // string 按 HTML 走 v-html 管线，HTMLElement 序列化 outerHTML——v-html 单通道
  // 统一渲染，避免 DOM 直挂与 Vue 响应式互相打架；渲染抛错显示错误盒不打断输入）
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
    html.value = transformImages(raw, tab.path)
  } catch (err) {
    html.value = `<p class="preview-fatal">${err instanceof Error ? err.message : String(err)}</p>`
    return
  }
  await nextTick()
  if (gen !== renderGeneration || body.value === null) return
  consumeImageSlots(gen)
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

/** 净化 HTML → DOMParser 离散文档里改写 img（离散文档不触发资源加载）：
 * 远程（http/https）→ .remote-img 占位盒（点击/自动加载）；本地 → .img-pending
 * 占位盒（挂起等待 readImage 回包）；无法解析（未保存标签/空 src）→ 直接错误盒 */
function transformImages(sanitized: string, basePath: string | null): string {
  const doc = new DOMParser().parseFromString(sanitized, 'text/html')
  for (const img of Array.from(doc.querySelectorAll('img'))) {
    const src = img.getAttribute('src') ?? ''
    if (src.startsWith('data:')) continue // data URL（SVG 预览等）原样保留，不进占位盒管线
    if (src.startsWith('http://') || src.startsWith('https://')) {
      const box = doc.createElement('div')
      box.className = 'remote-img'
      box.dataset.src = src
      box.textContent = t('pv.remote')
      img.replaceWith(box)
      continue
    }
    const resolved = resolveLocalPath(src, basePath)
    if (resolved === null) {
      const box = doc.createElement('div')
      box.className = 'img-error'
      box.textContent = t('pv.imgFail')
      img.replaceWith(box)
      continue
    }
    // 已加载过的本地图直接复用缓存 data URL——重渲染不再打回占位盒再换回
    // （scrollHeight 剧烈跳变是滚动卡顿主因之一；缓存空串 = 已知错误盒）
    const cached = imageCache.get(resolved)
    if (cached !== undefined) {
      if (cached === '') {
        const box = doc.createElement('div')
        box.className = 'img-error'
        box.textContent = t('pv.imgFail')
        img.replaceWith(box)
      } else {
        const reuse = doc.createElement('img')
        reuse.src = cached
        reuse.alt = ''
        img.replaceWith(reuse)
      }
      continue
    }
    const box = doc.createElement('div')
    box.className = 'img-pending'
    box.dataset.src = resolved
    box.textContent = t('pv.imgLoading')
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
  img.addEventListener('load', scheduleAnchors) // 图片高度落定后锚点补测
  slot.replaceWith(img)
}

/** 远程占位盒 → 真实 img（点击 / autoLoadRemoteImages 直载）；失败换红框 */
function loadRemote(box: HTMLElement): void {
  const src = box.dataset.src
  if (src === undefined || box.classList.contains('loading')) return
  box.classList.add('loading')
  box.textContent = t('pv.imgLoading')
  const img = document.createElement('img')
  img.addEventListener('load', () => {
    box.replaceWith(img)
    scheduleAnchors()
  })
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
      scheduleAnchors() // 折叠改变内容高度，锚点重测
    }
  }
}

/** v-html 内 img 加载失败（SVG data URL 残缺等）：img 换错误提示盒
 * （capture：onerror 不冒泡；data: 标记防替换后的二次触发） */
function onImgError(ev: Event): void {
  const img = ev.target
  if (!(img instanceof HTMLImageElement)) return
  const box = document.createElement('div')
  box.className = 'img-error'
  box.textContent = t('pv.imgFail')
  img.replaceWith(box)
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
  if (document.querySelector('.msgbox-overlay') !== null) return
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

onBeforeUnmount(() => {
  offHost?.()
  window.removeEventListener('keydown', onGlobalKeydown)
  if (renderTimer !== undefined) window.clearTimeout(renderTimer)
  if (anchorsRaf !== 0) cancelAnimationFrame(anchorsRaf)
  if (reverseRaf !== 0) cancelAnimationFrame(reverseRaf)
  pendingSlots.length = 0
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
