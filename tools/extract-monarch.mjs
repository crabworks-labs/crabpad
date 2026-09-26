/** 一次性迁移工具：从 vendored Monaco basic-languages chunk 提取 Monarch {conf, language}
 * 写入系统插件 lang/<id>.monarch.json，并把 plugin.json 的 languages[] 补上 monarch 字段
 * （文本识别模块化第一期：内置语言高亮装配 100% 并入插件管线，monaco.ts 删 LANG_CHUNKS）。
 * 用法：node extract-monarch.mjs [--dry] */
import fs from 'node:fs'
import path from 'node:path'
import vm from 'node:vm'

const VENDOR = path.resolve('ui/public/vendor/monaco/min/vs')
const PLUGINS = path.resolve('ui/public/plugins')
const DRY = process.argv.includes('--dry')

/** 语言 id → chunk 文件名（与 monaco.ts LANG_CHUNKS 同源；迁移后该表删除） */
const LANG_CHUNKS = {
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

/** 语言 id → 承载插件（P6 系统插件分工；代码族并入 crabpad-lang-code） */
const LANG_PLUGIN = {
  sql: 'crabpad-lang-sql',
  markdown: 'crabpad-lang-markdown',
  xml: 'crabpad-lang-xml',
  yaml: 'crabpad-lang-config',
  ini: 'crabpad-lang-config',
  bat: 'crabpad-lang-shell',
  powershell: 'crabpad-lang-shell',
  shell: 'crabpad-lang-shell',
  java: 'crabpad-lang-code',
  python: 'crabpad-lang-code',
  rust: 'crabpad-lang-code',
  go: 'crabpad-lang-code',
  csharp: 'crabpad-lang-code',
  php: 'crabpad-lang-code',
  lua: 'crabpad-lang-code',
  cpp: 'crabpad-lang-code',
}

/** AMD chunk 执行沙箱：捕获 define 导出 {conf, language} */
/** Monarch 序列化（提取用）：chunk 里规则数组 [RegExp, action] 的 RegExp 是
 * JS 字面量对象，直接 JSON.stringify 会退化成 {}（高亮全失效的真因）。
 * 语义：Monarch compile 对字符串 pattern 走 new RegExp(str)（顶层 ignoreCase
 * 由 language.ignoreCase 承担）。行内 flags（如 /i）丢失时打印警告人工核对。 */
const flagWarnings = []
function monarchReplacer(_k, v) {
  // 跨 realm 陷阱：chunk 在 vm 沙箱执行，其 RegExp 与主 realm 的 instanceof 不等
  if (v !== null && typeof v === 'object' && Object.prototype.toString.call(v) === '[object RegExp]') {
    const flags = v.flags
    if (flags !== '') flagWarnings.push(`${v.source.slice(0, 60)} |/${flags}`)
    return v.source
  }
  return v
}

function loadChunk(chunkId) {
  const file = path.join(VENDOR, `${chunkId}.js`)
  const code = fs.readFileSync(file, 'utf8')
  let exported = null
  // 内核模块 stub：conf.onEnterRules 引用内核枚举 monaco.languages.IndentAction
  // （Minify 后为字符串常量，官方值 none/indent/indentOutdent/outdent）；其余属性可调用空值
  const languagesStub = { IndentAction: { None: 'none', Indent: 'indent', IndentOutdent: 'indentOutdent', Outdent: 'outdent' } }
  const kernelStub = new Proxy({}, { get: (_t, k) => {
    if (k === 'languages') return languagesStub
    return () => {}
  } })
  const sandbox = {
    exports: {},
    require: () => { throw new Error(`chunk ${chunkId} 意外运行时依赖`) },
  }
  sandbox.define = (...args) => {
    const factory = args.find((a) => typeof a === 'function')
    const deps = args.find((a) => Array.isArray(a)) ?? []
    // AMD 语义：factory 实参按 deps 顺序注入
    const values = deps.map((d) => {
      if (d === 'exports') return sandbox.exports
      if (d === 'require') return sandbox.require
      if (d === 'module') return { id: chunkId, uri: '' }
      if (d.includes('editor-KLE6jdfb')) return kernelStub
      throw new Error(`chunk ${chunkId} 存在未预期依赖: ${d}`)
    })
    exported = factory(...values) ?? sandbox.exports
  }
  vm.createContext(sandbox)
  vm.runInContext(code, sandbox, { filename: chunkId })
  if (exported === null || typeof exported !== 'object') throw new Error(`chunk ${chunkId} 无导出`)
  if (exported.language === undefined || exported.conf === undefined) {
    throw new Error(`chunk ${chunkId} 缺 conf/language（形状漂移？）`)
  }
  return exported
}

const byPlugin = new Map()
for (const [lang, chunk] of Object.entries(LANG_CHUNKS)) {
  const monarch = loadChunk(chunk)
  const plugin = LANG_PLUGIN[lang]
  if (plugin === undefined) throw new Error(`语言 ${lang} 未分配插件`)
  const dir = path.join(PLUGINS, plugin, 'lang')
  const file = path.join(dir, `${lang}.monarch.json`)
  if (!DRY) {
    fs.mkdirSync(dir, { recursive: true })
    fs.writeFileSync(file, JSON.stringify(monarch, monarchReplacer, 2))
  }
  ;(byPlugin.get(plugin) ?? byPlugin.set(plugin, []).get(plugin)).push({ lang, file: `lang/${lang}.monarch.json` })
  console.log(`${DRY ? '[dry] ' : ''}${lang} -> ${plugin}/${path.basename(file)} (${JSON.stringify(monarch).length}B)`)
}

// plugin.json languages[] 补 monarch 字段（按 id 匹配既有行）
for (const [plugin, langs] of byPlugin) {
  const manifestPath = path.join(PLUGINS, plugin, 'plugin.json')
  const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'))
  for (const { lang, file } of langs) {
    const row = (manifest.contributes?.languages ?? []).find((l) => l.id === lang)
    if (row === undefined) throw new Error(`${plugin} 清单缺少语言 ${lang}`)
    if (row.monarch !== undefined && row.monarch !== file) throw new Error(`${plugin} ${lang} monarch 字段已有且不同`)
    row.monarch = file
  }
  if (!DRY) {
    fs.writeFileSync(manifestPath, JSON.stringify(manifest, null, 2) + '\n')
  }
  console.log(`${DRY ? '[dry] ' : ''}${plugin} plugin.json 更新: ${langs.map((l) => l.lang).join(',')}`)
}
if (flagWarnings.length > 0) {
  console.log(`⚠ ${flagWarnings.length} 处行内正则带 flags（已在 JSON 中丢失）:`)
  for (const w of flagWarnings.slice(0, 30)) console.log('   ' + w)
}
console.log(DRY ? 'dry run done' : 'migration done')
