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
  const entry = await new Promise<MonacoEditorMainExports>((resolve, reject) => {
    req(
      ['vs/editor/editor.main'],
      (mod) => resolve(mod as MonacoEditorMainExports),
      (err) => {
        reject(err instanceof Error ? err : new Error(`editor.main 加载失败: ${String(err)}`))
      },
    )
  })
  const monaco = window.monaco
  if (!monaco) throw new Error('editor.main 加载后 monaco 全局缺失')
  // 语言注册必须走 editor.main 模块导出的内核 languages API：本 vendored 构建的
  // window.monaco.languages（editor.api 版）被裁剪，无 registerLanguage——
  // 2026-09-01 空白事故：误用全局版抛 TypeError → loadMonaco 整体失败 → 编辑器不创建
  registerBasicLanguages(entry.languages, req)
  stashKernelRegisterLanguage(entry.languages)
  flushPluginLanguages()
  installWorkerFallback(base)
  return monaco
}

/** editor.main 模块导出（AMD 回调首参）：languages 为编辑器内核版（含 registerLanguage） */
interface MonacoEditorMainExports {
  languages?: {
    registerLanguage?: (registration: {
      id: string
      extensions?: string[]
      loader?: () => Promise<{ conf?: unknown; language?: unknown }>
    }) => void
  }
}

/** 基础语法块点亮清单：languageId → vendored chunk 模块名（min/vs/ 下文件名去 .js；
 * 0.56 官方包同源构建，hash 已核对一致）。json/css/html/ts(typescript/javascript) 由
 * editor.main 自带贡献块注册，不在此列。Monaco 按需懒加载 chunk：注册期零成本，
 * 模型 createModel 指定 languageId 后首次 tokenize 才装载。 */
const LANG_CHUNKS: Readonly<Record<string, string>> = {
  sql: 'sql-32GpJSV2',
  markdown: 'markdown-C_rD0bIw',
  xml: 'xml-cZjNDqDT',
  yaml: 'yaml-A1fOIdH6',
  ini: 'ini-CsNwO04R',
  bat: 'bat-C397hTD6',
  powershell: 'powershell-B-7ap1zc',
  shell: 'shell-ClXCKCEW',
  java: 'java-CI4ZMsH9',
  python: 'python-CqWUUgfu',
  rust: 'rust-Bfetafyc',
  go: 'go-D_hbi-Jt',
  csharp: 'csharp-CX28MZyh',
  php: 'php-D_kh-9LK',
  lua: 'lua-DtygF91M',
  cpp: 'cpp-CkKPQIni',
}

/** 注册基础语言：chunk 为标准 Monarch {conf, language} AMD 导出，经 loader 的
 * Promise 交给 Monaco 语言注册表（其内部按需 setLanguageConfiguration/
 * setMonarchTokensProvider）。chunk 模块依赖 editor 内核（已装载），无循环。
 * 防御：registerLanguage 不可用（构建再裁剪）时跳过点亮——仅无语法高亮，不影响核心功能。 */
function registerBasicLanguages(languages: MonacoEditorMainExports['languages'], req: MonacoAmdRequire): void {
  const register = languages?.registerLanguage
  if (typeof register !== 'function') {
    console.warn('[monaco] languages.registerLanguage 不可用，跳过基础语言点亮')
    return
  }
  for (const [id, chunk] of Object.entries(LANG_CHUNKS)) {
    register({
      id,
      loader: () =>
        new Promise((resolve, reject) => {
          req([`vs/${chunk}`], (m) => resolve(m as { conf?: unknown; language?: unknown }), reject)
        }),
    })
  }
}

/** 内核 languages.registerLanguage 暂存（插件语言注册用；不可用时保持 null = 跳过点亮） */
function stashKernelRegisterLanguage(languages: MonacoEditorMainExports['languages']): void {
  const register = languages?.registerLanguage
  kernelRegisterLanguage = typeof register === 'function' ? register : null
}

/** editor.main 内核 registerLanguage（doLoad 成功后暂存；window.monaco.languages 为
 * 裁剪版无此 API——2026-09-01 空白事故教训，见 registerBasicLanguages 注释） */
let kernelRegisterLanguage: ((reg: PluginLanguageRegistration) => void) | null = null
/** Monaco 未就绪时排队的插件语言注册（doLoad 完成后冲刷） */
const pendingPluginLanguages: PluginLanguageRegistration[] = []

/** 插件语言注册形（loader 返回 Monarch {conf, language} 形态） */
export interface PluginLanguageRegistration {
  id: string
  extensions?: string[]
  loader?: () => Promise<{ conf?: unknown; language?: unknown }>
}

/**
 * 插件语言注册（P-A）：Monaco 已装载 → 立即注册；未装载 → 排队（loadMonaco 完成
 * 后冲刷 flushPluginLanguages）。loader 惰性 fetch 插件 monarch JSON（{conf, language}
 * 形态）；fetch/解析失败 reject——Monaco 侧降级为无高亮，不影响建模型。
 */
export function registerPluginLanguage(id: string, extensions: string[], monarchUrl: string): void {
  const reg: PluginLanguageRegistration = {
    id,
    extensions,
    loader: () =>
      fetch(monarchUrl).then((r) => {
        if (!r.ok) throw new Error(`HTTP ${r.status}`)
        return r.json() as Promise<{ conf?: unknown; language?: unknown }>
      }),
  }
  if (kernelRegisterLanguage !== null && window.monaco !== undefined) {
    kernelRegisterLanguage(reg)
  } else {
    pendingPluginLanguages.push(reg)
  }
}

/** 运行时 Monarch 对象注册（ctx.languages.registerMonarch 落点：P-B 起消费）；
 * 与 registerPluginLanguage 走同一内核注册队列/暂存（Monaco 未装载 → 排队，装载后冲刷） */
export function registerMonarchObject(langId: string, monarch: { conf?: unknown; language?: unknown }): void {
  const reg: PluginLanguageRegistration = { id: langId, loader: () => Promise.resolve(monarch) }
  if (kernelRegisterLanguage !== null && window.monaco !== undefined) {
    kernelRegisterLanguage(reg)
  } else {
    pendingPluginLanguages.push(reg)
  }
}

/** doLoad 尾部冲刷排队注册（内部函数，doLoad 内 registerBasicLanguages 之后调用） */
function flushPluginLanguages(): void {
  if (kernelRegisterLanguage === null) return
  while (pendingPluginLanguages.length > 0) {
    const reg = pendingPluginLanguages.shift()
    if (reg !== undefined) kernelRegisterLanguage(reg)
  }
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

/** 扩展名 → monaco language id（内置表；插件贡献经 registry 在此之后查询） */
export const BUILTIN_LANG_BY_EXT: Readonly<Record<string, string>> = {
  json: 'json',
  // JSONC（带注释 JSON，如 VS Code settings.json/tsconfig.json）复用 json 语言：
  // Monaco 的 json tokenizer 本身按 JSONC 规则实现（注释/尾随逗号可正常高亮）
  jsonc: 'json',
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
  svg: 'xml',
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

/** languageId → 状态栏格式显示名（宿主按扩展名只识别五种，其余发「纯文本」；
 * 名称为专名，与界面语言无关） */
export const FORMAT_NAME_BY_LANG: Readonly<Record<string, string>> = {
  json: 'JSON', sql: 'SQL', markdown: 'Markdown', xml: 'XML', yaml: 'YAML',
  ini: 'INI', bat: 'BAT', powershell: 'PowerShell', shell: 'Shell', java: 'Java',
  python: 'Python', rust: 'Rust', go: 'Go', csharp: 'C#', php: 'PHP', lua: 'Lua',
  cpp: 'C/C++', javascript: 'JavaScript', typescript: 'TypeScript', css: 'CSS', html: 'HTML',
}
