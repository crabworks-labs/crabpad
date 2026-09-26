/** vendored Monaco 依赖可达性分析：从 loader.js + editor/editor.main.js 出发，
 * 解析 AMD define/require 的相对模块名，输出不可达文件清单（裁剪候选）。
 * 用法：node tree-shake-analyze.mjs [打印明细|仅汇总] */
import fs from 'node:fs'
import path from 'node:path'

const VS = path.resolve('..', 'ui', 'public', 'vendor', 'monaco', 'min', 'vs')

/** 文件 → 模块 id（相对 vs/，去 .js，与 AMD 模块名同型） */
function modId(file) {
  return path.relative(VS, file).replace(/\\/g, '/').replace(/\.js$/, '')
}
function fileOf(id) {
  return path.join(VS, id + '.js')
}

/** 扫描全部 js 文件 */
const all = []
;(function walk(dir) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name)
    if (e.isDirectory()) walk(p)
    else if (e.name.endsWith('.js')) all.push(p)
  }
})(VS)

/** 从 JS 文本提取 AMD 依赖：define(id?, [deps], factory) 的 deps + require("x")/require(["x"]) */
function extractDeps(text) {
  const deps = new Set()
  // define("name", ["a","b"], factory) / define(["a"], factory) / define(factory)
  const defineRe = /define\(\s*(?:"([^"]*)"\s*,\s*)?(?:\[\s*([^\]]*?)\s*\]\s*,\s*\(?\s*function|\(?\s*function)/g
  const requireRe = /require\(\s*\[\s*([^\]]*?)\s*\]\s*[,)]/g
  const requireStr = /require\(\s*"([^"]+)"\s*\)/g
  const importRe = /import\(\s*"([^"]+)"\s*\)/g
  for (const m of text.matchAll(importRe)) deps.add(m[1])
  for (const m of text.matchAll(defineRe)) {
    if (m[2]) for (const d of m[2].split(',')) {
      const t = d.trim().replace(/^["']|["']$/g, '')
      if (t) deps.add(t)
    }
  }
  for (const m of text.matchAll(requireRe)) {
    for (const d of m[1].split(',')) {
      const t = d.trim().replace(/^["']|["']$/g, '')
      if (t) deps.add(t)
    }
  }
  for (const m of text.matchAll(requireStr)) deps.add(m[1])
  return [...deps]
}

/** 模块名 → 本库内文件：dep 相对「引用方模块目录」解析（AMD 相对语义），
 * 也接受全局 "vs/..." 形式；"!插件后缀" 剥离；目录指数派发 index 解析不做（本库无） */
function resolveInLib(dep, fromId) {
  const bare = dep.replace(/!.*$/, '')
  const candidates = []
  if (bare.startsWith('vs/')) candidates.push(bare.slice(3))
  else {
    const dir = fromId.includes('/') ? fromId.slice(0, fromId.lastIndexOf('/')) : ''
    candidates.push(path.posix.normalize(dir === '' ? bare : `${dir}/${bare}`))
  }
  for (const c of candidates) {
    const f = fileOf(c)
    if (fs.existsSync(f)) return modId(f)
  }
  return null
}

/** 依赖图 */
const graph = new Map()
for (const f of all) {
  const text = fs.readFileSync(f, 'utf8')
  const self = modId(f)
  const ids = new Set()
  for (const d of extractDeps(text)) {
    const r = resolveInLib(d, self)
    if (r !== null && r !== self) ids.add(r)
  }
  graph.set(self, ids)
}

/** 入口：loader.js、editor/editor.main（monaco.ts require 的两个）+ index（CDN 直开页） */
const entries = ['loader', 'editor/editor.main']
const reachable = new Set()
const queue = [...entries.filter((e) => graph.has(e))]
for (const q of queue) {
  if (reachable.has(q)) continue
  reachable.add(q)
  for (const d of graph.get(q) ?? []) if (!reachable.has(d)) queue.push(d)
}

const unreachable = all.map(modId).filter((id) => !reachable.has(id))
let totalBytes = 0
let cutBytes = 0
const rows = []
for (const f of all) {
  const id = modId(f)
  const size = fs.statSync(f).size
  totalBytes += size
  if (!reachable.has(id)) {
    cutBytes += size
    rows.push({ id, kb: Math.round(size / 1024) })
  }
}
rows.sort((a, b) => b.kb - a.kb)
console.log(`total ${(totalBytes / 1024 / 1024).toFixed(2)}MB, unreachable ${(cutBytes / 1024 / 1024).toFixed(2)}MB (${rows.length} files)`)
for (const r of rows) console.log(`  ${String(r.kb).padStart(5)}K  ${r.id}`)

// --prune：删除不可达文件（白名单保护：assets/ worker 由运行时 URL 拼接、
// editorWebWorkerMain/editorWorkerHost 为 worker 链资产、toggleHighContrast 被
// index 静态 deps 引用不可删）
if (process.argv.includes('--prune')) {
  const keep = (id) => id.startsWith('assets/') || id.includes('editorWebWorkerMain') || id.includes('editorWorkerHost') || id.includes('toggleHighContrast')
  let cut = 0
  let n = 0
  for (const r of rows) {
    if (keep(r.id)) continue
    fs.rmSync(fileOf(r.id))
    cut += r.kb
    n += 1
  }
  console.log(`pruned ${n} files, ~${(cut / 1024).toFixed(2)}MB`)
}
