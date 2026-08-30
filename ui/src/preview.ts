/**
 * Markdown 预览库装载（P3）：vendored marked + DOMPurify 动态注入。
 * 资源在 ui/public/vendor/{marked,dompurify}/（Vite 产物随 dist 内嵌进 exe），
 * URL 相对 document.baseURI 解析——dev http://localhost:5173/ 与 release
 * https://app.local/ 通用，同 monaco.ts 的单例 Promise-once 模式。
 * renderMarkdown：marked.parse（gfm: true / breaks: false）→ DOMPurify 白名单净化。
 */

const MARKED_SRC = 'vendor/marked/marked.umd.js'
const DOMPURIFY_SRC = 'vendor/dompurify/purify.min.js'

let libsPromise: Promise<void> | null = null

/** 单例装载（已装载时立即返回；marked 选项在此一次性设好） */
export function loadPreviewLibs(): Promise<void> {
  if (window.marked !== undefined && window.DOMPurify !== undefined) return Promise.resolve()
  if (libsPromise === null) libsPromise = doLoad()
  return libsPromise
}

async function doLoad(): Promise<void> {
  await injectScript(new URL(MARKED_SRC, document.baseURI).href)
  await injectScript(new URL(DOMPURIFY_SRC, document.baseURI).href)
  if (window.marked === undefined || window.DOMPurify === undefined) {
    throw new Error('预览库全局缺失（window.marked / window.DOMPurify）')
  }
  window.marked.setOptions({ gfm: true, breaks: false })
}

/** 注入 UMD 脚本：临时摘除 window.define（Monaco loader.js 注册的 AMD define 会让
 *  UMD 包装走 define("marked") 分支注册进 Monaco 模块系统，而不挂 window 全局——
 *  marked/DOMPurify 均受此影响；装载完成后恢复，不影响 Monaco 自身加载） */
function injectScript(src: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const savedDefine = window.define
    if (savedDefine !== undefined) {
      window.define = undefined
    }
    const s = document.createElement('script')
    s.src = src
    s.async = true
    s.onload = () => {
      if (savedDefine !== undefined) {
        window.define = savedDefine
      }
      resolve()
    }
    s.onerror = () => {
      if (savedDefine !== undefined) {
        window.define = savedDefine
      }
      s.remove()
      reject(new Error(`脚本加载失败: ${src}`))
    }
    document.head.appendChild(s)
  })
}

/** Markdown → 净化 HTML（须在 loadPreviewLibs 完成后调用；未装载时返回空串兜底）。
 * html profile：放行 marked 产出的标准 HTML 标签（标题/表格/图片等），
 * 拒绝 svg/mathML profile 与内联事件/脚本 */
export function renderMarkdown(md: string): string {
  const marked = window.marked
  const purify = window.DOMPurify
  if (marked === undefined || purify === undefined) return ''
  return purify.sanitize(marked.parse(md), { USE_PROFILES: { html: true } })
}
