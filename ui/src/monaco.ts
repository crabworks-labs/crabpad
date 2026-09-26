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
  const entry = await new Promise<unknown>((resolve, reject) => {
    req(
      ['vs/editor/editor.main'],
      (mod) => resolve(mod),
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
  // （2026-09-26 文本识别模块化：内置 16 语言 monarch 已迁入系统插件管线，
  //  LANG_CHUNKS/registerBasicLanguages 删除——高亮 100% 由插件承载）
  stashKernelLanguages((entry as { languages?: unknown }).languages)
  installWorkerFallback(base)
  return monaco
}

/** editor.main 内核 languages 命名空间（monaco.contribution.js 装内置语言的同款装配面）。
 * 注意：内核 registerLanguage 只登记语言信息（id/extensions/aliases），**不消费 loader**——
 * 本 vendored 构建裁剪了公开 API 的 loader 惰性装配（monaco.contribution.js 装内置语言
 * 也走显式 registerTokensProviderFactory + setLanguageConfiguration，而非 registerLanguage
 * 的 loader）。插件语言注册同构：显式装配，不能依赖 registerLanguage 的 loader。 */
interface MonacoKernelLanguages {
  register?: (reg: { id: string; extensions?: string[]; aliases?: string[] }) => void
  registerTokensProviderFactory?: (languageId: string, factory: { create: () => Promise<unknown> }) => void
  setLanguageConfiguration?: (languageId: string, conf: unknown) => void
  onLanguageEncountered?: (languageId: string, listener: () => void) => void
}

/** editor.main 内核 languages 暂存（插件语言注册用；不可用 = null → 跳过点亮） */

let kernelLanguages: MonacoKernelLanguages | null = null

/** Monaco 未就绪时排队的插件语言装配闭包（doLoad 完成后冲刷） */
const pendingPluginLanguages: Array<() => void> = []

/** 内核 languages 暂存 + 冲刷排队装配（doLoad 内 registerBasicLanguages 之后调用） */
function stashKernelLanguages(languages: unknown): void {
  kernelLanguages = (languages ?? null) as MonacoKernelLanguages | null
  if (kernelLanguages === null) return
  while (pendingPluginLanguages.length > 0) {
    const fn = pendingPluginLanguages.shift()
    if (fn !== undefined) fn()
  }
}

/** 插件语言装配核心（monaco.contribution.js 同款**惰性**装配，URL 版）：
 * register 登记语言信息（同步）→ registerTokensProviderFactory **同步注册工厂**、
 * fetch 放在 create() 里（Monaco 首次 tokenize 该语言 model 时才调）→
 * onLanguageEncountered 惰性装 conf。
 * 关键：工厂必须先于 model 创建注册。若 fetch 完成才注册工厂（旧实现），
 * model 创建时工厂缺失 → Monaco 用 plaintext 缓存、装配后不回填已创建 model，
 * 即「状态栏显示语言名但无高亮」的根因。kernelLanguages 为 null 时空操作（降级）。 */
function installPluginMonarchFromUrl(id: string, extensions: string[], monarchUrl: string): void {
  const langs = kernelLanguages
  if (langs === null) return
  langs.register?.({ id, extensions, aliases: [id] })
  const loadJson = (): Promise<{ conf?: unknown; language?: unknown }> =>
    fetch(monarchUrl).then((r) => {
      if (!r.ok) throw new Error(`HTTP ${r.status}`)
      return r.json() as Promise<{ conf?: unknown; language?: unknown }>
    })
  langs.registerTokensProviderFactory?.(id, {
    create: () => loadJson().then((m) => m.language),
  })
  langs.onLanguageEncountered?.(id, () => {
    void loadJson()
      .then((m) => {
        if (m.conf !== undefined) langs.setLanguageConfiguration?.(id, m.conf)
      })
      .catch((err) => console.warn(`[monaco] 插件语言 ${id} conf 装载失败`, err))
  })
}

/** 插件语言装配核心（对象已在手，免 fetch；registerTokensProviderFactory 同步注册） */
function installPluginMonarchObject(id: string, extensions: string[], monarch: { conf?: unknown; language?: unknown }): void {
  const langs = kernelLanguages
  if (langs === null) return
  langs.register?.({ id, extensions, aliases: [id] })
  if (monarch.language !== undefined) {
    langs.registerTokensProviderFactory?.(id, { create: () => Promise.resolve(monarch.language) })
  }
  if (monarch.conf !== undefined) {
    langs.setLanguageConfiguration?.(id, monarch.conf)
  }
}

/**
 * 插件语言注册（P-A）：同步注册惰性工厂（fetch 在 create() 里），对齐 monaco.contribution.js。
 * Monaco 未装载 → 排队，装载后冲刷；fetch/装配失败降级无高亮，不影响建模型。
 */
export function registerPluginLanguage(id: string, extensions: string[], monarchUrl: string): void {
  const install = (): void => installPluginMonarchFromUrl(id, extensions, monarchUrl)
  if (kernelLanguages !== null && window.monaco !== undefined) install()
  else pendingPluginLanguages.push(install)
}

/** 运行时 Monarch 对象注册（ctx.languages.registerMonarch 落点：P-B 起消费；对象已在手，免 fetch） */
export function registerMonarchObject(langId: string, monarch: { conf?: unknown; language?: unknown }): void {
  const install = (): void => installPluginMonarchObject(langId, [`.${langId}`], monarch)
  if (kernelLanguages !== null && window.monaco !== undefined) install()
  else pendingPluginLanguages.push(install)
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

