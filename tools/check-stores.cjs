// R1-B 验收探针：真实 documents.ts（1003 行，零改动）能否在 QuickJS 装载并通过
// monaco shim 驱动真实 store 方法？
//
// 链路：monaco-shim.js（window.monaco 形状）→ documents.ts（真实源码）
//      → 内存 kernel（本探针内联，等价于 Rust rope 桥的 JS 侧替身）
//
// 运行：node tools/check-stores.cjs

const path = require('path')
const fs = require('fs')
// 融合后（2026-10-19）本工具在 <repo>/tools/ 下：仓库根 = 上一级。
const UI = path.resolve(__dirname, '..', 'ui')
const esbuild = require(path.join(UI, 'node_modules', 'esbuild'))

const failures = []
const ok = (name, cond, detail) => {
  if (cond) console.log(`  PASS  ${name}`)
  else {
    console.log(`  FAIL  ${name}${detail ? ' — ' + detail : ''}`)
    failures.push(name)
  }
}

// —— 1) 打包真实 documents.ts（+ 依赖链）——
// 用 stdin 入口把 shim 先注入，再加载真实 store。
const entry = `
import '${path.join(__dirname, '..', 'monaco-shim.js').replace(/\\/g, '/')}'
import { createPinia, setActivePinia } from 'pinia'
import { useDocuments, basename } from '${path.join(UI, 'src/stores/documents.ts').replace(/\\/g, '/')}'
import { msgState, settleMsgBox } from '${path.join(UI, 'src/msgbox.ts').replace(/\\/g, '/')}'
export const probe = { useDocuments, basename, msgState, settleMsgBox }
export function activatePinia() {
  const pinia = createPinia()
  setActivePinia(pinia)
  return pinia
}
`
let bundle
try {
  const r = esbuild.buildSync({
    stdin: { contents: entry, resolveDir: __dirname, loader: 'ts' },
    bundle: true,
    write: false,
    format: 'cjs',
    platform: 'neutral',
    logLevel: 'silent',
    nodePaths: [path.join(UI, 'node_modules')],
  })
  bundle = Buffer.from(r.outputFiles[0].contents).toString('utf8')
  console.log(`== 打包 documents.ts 成功（${(bundle.length / 1024).toFixed(1)}KB）==\n`)
} catch (e) {
  const details = [
    ...(Array.isArray(e?.errors) ? e.errors.map((x) => x?.text) : []),
    e?.message,
    e?.code !== undefined ? `code=${e.code}` : '',
    e?.stack,
  ].filter(Boolean).join('\n')
  console.log('  打包失败: ' + (details || String(e)))
  process.exit(1)
}

// —— 2) Node 环境准备（模拟 QuickJS 宿主已有 shim 之前的最小面）——
globalThis.window = globalThis
globalThis.self = globalThis
globalThis.document = globalThis.document || undefined

// 内存 kernel（等价 Rust rope 桥）
const kernel = new Map()
let kid = 1
globalThis.__kb = {
  kernelCreate(text) {
    const id = kid++
    kernel.set(id, text)
    return id
  },
  kernelGetValue(id) {
    return kernel.has(id) ? kernel.get(id) : ''
  },
  kernelSetValue(id, t) {
    kernel.set(id, t)
  },
  kernelGetLanguage(id) {
    return langOf.get(id) || 'plaintext'
  },
  kernelSetLanguage(id, l) {
    langOf.set(id, l)
  },
  kernelDispose(id) {
    kernel.delete(id)
    langOf.delete(id)
  },
}
const langOf = new Map()

// —— 3) 装载（esbuild 返回 Uint8Array，必须 Buffer 解码——直接 .toString('utf8')
//     会得到「逗号分隔字节表」垃圾串，且不会抛错，静默装载失败）——
let mod = null
try {
  mod = { exports: {} }
  new Function('module', 'exports', 'require', bundle)(mod, mod.exports, require)
} catch (e) {
  console.log('  装载抛错: ' + (e && e.stack ? e.stack.split('\n').slice(0, 6).join('\n') : e))
  process.exit(1)
}
const exported = mod.exports || {}
if (exported.probe) globalThis.__probe = exported.probe
// 激活 Pinia（真实 store 的 defineStore 需要 active pinia）
if (typeof exported.activatePinia === 'function') {
  exported.activatePinia()
  console.log('  pinia 已激活')
}

console.log('== 真实 documents store 装载与驱动 ==')
ok('__probe 导出存在', !!globalThis.__probe)
ok('monaco shim 已安装', globalThis.__monacoShimInstalled === true)
ok('localStorage 已提供', !!globalThis.localStorage)

const { useDocuments, msgState, settleMsgBox } = globalThis.__probe || {}
ok('useDocuments 可调用', typeof useDocuments === 'function')

let docs = null
try {
  docs = useDocuments()
  ok('useDocuments() 返回 store', !!docs)
} catch (e) {
  ok('useDocuments() 返回 store', false, String(e).slice(0, 200))
}

async function main() {
if (docs) {
  // 真实 store 方法驱动。注意：newTab() 内部 void appendTab(...)，而 appendTab 是
  // async（await loadMonaco()）——标签在微任务后才出现，必须等一拍再断言。
  const tick = () => new Promise((r) => setImmediate(r))
  try {
    const before = docs.tabs.length
    docs.newTab()
    await tick()
    ok('newTab() 增加标签', docs.tabs.length === before + 1, `len=${docs.tabs.length}`)
    ok('activeTab 可用', !!docs.activeTab)
    ok('activeIndex 可用', typeof docs.activeIndex === 'number')
    ok('model 经 shim 建立', !!docs.activeTab.model)
    ok(
      'model.getValue() 往返',
      typeof docs.activeTab.model.getValue === 'function' &&
        typeof docs.activeTab.model.getValue() === 'string',
    )
    // setValue → kernel 同步（证明文本真的落到了 kernel）
    docs.activeTab.model.setValue('第一行\n第二行\n第三行')
    const found = Array.from(kernel.values()).some((v) => v.includes('第二行'))
    ok('setValue 落到 kernel', found)
    ok(
      'getLineCount 正确 (3)',
      docs.activeTab.model.getLineCount() === 3,
      'got=' + docs.activeTab.model.getLineCount(),
    )
    ok('getLineContent(2) 正确', docs.activeTab.model.getLineContent(2) === '第二行')
    // 脏标签关闭必须结算同一打包实例的真实确认请求，再等待关闭完成。
    const n = docs.tabs.length
    const tab = docs.activeTab
    const kernelCount = kernel.size
    ok('setValue 使标签置脏', tab.dirty === true)
    const hadNoDialog = msgState?.current === null
    ok('关闭前无遗留弹窗', hadNoDialog)
    const closing = docs.closeTab(docs.activeIndex)
    const request = msgState?.current
    const isCloseConfirm = hadNoDialog && request?.isConfirm === true && request?.danger === true
    ok('closeTab() 进入关闭确认', isCloseConfirm)
    ok('settleMsgBox 可调用', typeof settleMsgBox === 'function')
    if (isCloseConfirm && typeof settleMsgBox === 'function') settleMsgBox(true)
    await closing
    await tick()
    ok('关闭确认已结算', msgState?.current === null)
    ok('closeTab() 减少标签', docs.tabs.length === n - 1, `len=${docs.tabs.length} (id=${tab.id})`)
    ok('closeTab() dispose 清 kernel', kernel.size === kernelCount - 1)
  } catch (e) {
    ok('store 驱动链', false, String(e && e.stack ? e.stack.split('\n')[0] : e).slice(0, 200))
  }
}

// —— 4) shim 诊断 ——
const diag = globalThis.__monacoShimDiag ? JSON.parse(globalThis.__monacoShimDiag()) : {}
console.log('\n  shim diag: ' + JSON.stringify(diag))

console.log(failures.length === 0 ? '\nstore 装载预检 PASS' : `\nstore 装载预检 FAIL (${failures.length})`)
process.exit(failures.length === 0 ? 0 : 1)
}

// 未决 Promise 不维持 Node 事件循环；只有上方终态汇总可显式 exit(0)。
// 不把自然退出当 PASS，也不将此门禁冒充活跃句柄永挂的通用超时器。
process.exitCode = 1
process.once('beforeExit', () => {
  console.log('\nstore 装载预检 FAIL: 异步驱动未完成（未到达 closeTab/diag/终态）')
  process.exitCode = 1
})

main().catch((e) => {
  console.log('\n预检异常: ' + (e && e.stack ? e.stack.split('\n').slice(0, 6).join('\n') : e))
  process.exit(1)
})
