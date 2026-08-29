/**
 * Monaco AMD 单例装载。
 * 流程：注入 vendor/monaco/min/vs/loader.js（URL 相对 document.baseURI 解析，
 * dev 的 http://localhost:5173/ 与 release 的 https://app.local/ 通用）
 * → require(['vs/editor/editor.main'])（CSS/NLS 均由该入口自带）。
 *
 * worker：0.56 min 构建在 editor.main.js 内置 MonacoEnvironment.getWorker
 * （blob + importScripts 指向 vs/assets/*.worker.js，URL 经 require.toUrl + baseURI 解析），
 * 本文件仅在缺失时补装同语义兜底，不与其内置实现冲突。
 */

const VS_DIR = 'vendor/monaco/min/vs'
/** 0.56 min 构建的独立 worker 产物（IIFE，可直接 importScripts） */
const EDITOR_WORKER = 'assets/editor.worker-lj3bdIIn.js'
const JSON_WORKER = 'assets/json.worker-CoJx_OPf.js'

let monacoPromise: Promise<MonacoApi> | null = null

/** 单例装载；已装载时立即返回（FileOpened 早于 EditorHost 挂载亦安全） */
export function loadMonaco(): Promise<MonacoApi> {
  if (window.monaco) return Promise.resolve(window.monaco)
  if (monacoPromise === null) monacoPromise = doLoad()
  return monacoPromise
}

async function doLoad(): Promise<MonacoApi> {
  const base = new URL(`${VS_DIR}/`, document.baseURI).href
  await injectScript(`${base}loader.js`)
  const req = window.require
  if (!req) throw new Error('Monaco loader 注入失败')
  req.config({ paths: { vs: base.replace(/\/$/, '') } })
  await new Promise<void>((resolve, reject) => {
    req(['vs/editor/editor.main'], () => resolve(), (err) => {
      reject(err instanceof Error ? err : new Error(`editor.main 加载失败: ${String(err)}`))
    })
  })
  const monaco = window.monaco
  if (!monaco) throw new Error('editor.main 加载后 monaco 全局缺失')
  installWorkerFallback(base)
  return monaco
}

function injectScript(src: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const s = document.createElement('script')
    s.src = src
    s.async = true
    s.onload = () => resolve()
    s.onerror = () => {
      s.remove()
      reject(new Error(`脚本加载失败: ${src}`))
    }
    document.head.appendChild(s)
  })
}

/** worker 兜底：镜像 editor.main.js 内置方案（blob + importScripts 绝对 URL） */
function installWorkerFallback(base: string): void {
  if (window.MonacoEnvironment?.getWorker) return
  const workerUrl = (file: string): string => new URL(file, base).href
  const blobUrl = (url: string): string =>
    URL.createObjectURL(new Blob([`importScripts(${JSON.stringify(url)});`], { type: 'application/javascript' }))
  window.MonacoEnvironment = {
    getWorker(_workerId, label) {
      return new Worker(label === 'json' ? blobUrl(workerUrl(JSON_WORKER)) : blobUrl(workerUrl(EDITOR_WORKER)))
    },
  }
}

/** 扩展名 → monaco language id（与宿主格式识别 lang.rs 呼应；未知一律 plaintext） */
const LANG_BY_EXT: Readonly<Record<string, string>> = {
  json: 'json',
  md: 'markdown',
  markdown: 'markdown',
  sql: 'sql',
  xml: 'xml',
  yaml: 'yaml',
  yml: 'yaml',
  ini: 'ini',
  bat: 'bat',
  cmd: 'bat',
  ps1: 'powershell',
  sh: 'shell',
  log: 'plaintext',
  txt: 'plaintext',
  css: 'css',
  js: 'javascript',
  ts: 'typescript',
  html: 'html',
  htm: 'html',
  c: 'cpp',
  cpp: 'cpp',
  h: 'cpp',
  hpp: 'cpp',
  java: 'java',
  py: 'python',
  rs: 'rust',
  go: 'go',
  cs: 'csharp',
  php: 'php',
  lua: 'lua',
}

export function langIdFromPath(path: string): string {
  const ext = path.slice(path.lastIndexOf('.') + 1).toLowerCase()
  return LANG_BY_EXT[ext] ?? 'plaintext'
}
