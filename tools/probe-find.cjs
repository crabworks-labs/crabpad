// R3 判据探针：真实 FindPanel（42KB）在宿主里能走多远？
//
// FindPanel.vue 已随 App.vue 进 bundle（R1-D）。本探针：
//   ① 驱动真实 ui store 打开查找面板 → 看渲染与 diag
//   ② 用真实 find/engine.ts 跑匹配（纯函数，与宿主 src/find.rs 同语义）
//   ③ 触发大文件流式查找命令（searchFile）→ 验桥出站
// 运行：node tools/probe-find.cjs

const path = require('path')
const fs = require('fs')

const failures = []
const ok = (name, cond, detail) => {
  if (cond) console.log(`  PASS  ${name}`)
  else {
    console.log(`  FAIL  ${name}${detail ? ' — ' + detail : ''}`)
    failures.push(name)
  }
}

console.log('== 查找/替换链路探针 ==')

globalThis.window = globalThis
globalThis.self = globalThis

const bundlePath = path.join(__dirname, '..', 'app-full-bundle.cjs')
const src = fs.readFileSync(bundlePath, 'utf8')
const mod = { exports: {} }
try {
  new Function('module', 'exports', 'require', src)(mod, mod.exports, require)
} catch (e) {
  console.log('  FAIL 装载: ' + (e && e.stack ? e.stack.split('\n')[0] : e))
  process.exit(1)
}
const V = globalThis.VLINE

async function run() {
  V.mount('', '{}')
  await new Promise((r) => setImmediate(r))
  await new Promise((r) => setImmediate(r))
  V.take() // 清 mount ops

  ok('初始无 error', !JSON.parse(V.diag()).error)

  // ① 打开查找面板（真实 ui.openFindPanel）
  const r1 = V.probeUi('["openFindPanel"]')
  ok('openFindPanel 可调用', r1 === 'ok', r1)
  await new Promise((r) => setImmediate(r))
  await new Promise((r) => setImmediate(r))

  const ops = V.take()
  ok('查找面板产出 ops', ops.length > 0, 'len=' + ops.length)
  const d1 = JSON.parse(V.diag())
  ok('查找面板渲染无 error', !d1.error, String(d1.error || '').slice(0, 400))
  ok('ops 含查找面板痕迹', /find-|查找/.test(ops), ops.slice(0, 160))

  // ② 真实 find 引擎（纯函数：与宿主 src/find.rs 同语义）
  // 先注入已知文本（3 行含「匹配」），再用真实引擎匹配。
  // 注意 newTab 是 async —— 建标签与写文本要分两拍（R1-B 血训）。
  const seed = V.seedText('')
  ok('seedText 受理', seed === 'pending' || seed === 'ok', seed)
  await new Promise((r) => setImmediate(r))
  await new Promise((r) => setImmediate(r))
  const applied = V.seedApply('第一行 匹配\n第二行 无\n匹配 第三行\n第四行 匹配了')
  ok('seedApply 写入成功', applied === 'ok', applied)

  const m = V.probeFind('matchLines')
  ok('find 引擎匹配可跑', !String(m).startsWith('ERR'), String(m).slice(0, 160))
  if (!String(m).startsWith('ERR')) {
    const hits = JSON.parse(m)
    // 引擎约定：matchLines 返回 **0-based** 行下标（engine.ts:119 push(i)，i 从 0 起）
    ok('匹配命中 3 行', Array.isArray(hits) && hits.length === 3, JSON.stringify(hits))
    ok('命中行下标正确 [0,2,3]', Array.isArray(hits) && hits.join(',') === '0,2,3', JSON.stringify(hits))
  }

  // ③ 大文件流式查找：经真实 bridge 发 searchFile → 出站队列应有该命令
  V.takeOutbound()
  const sr = V.probeFind('sendSearchFile')
  ok('sendSearchFile 可调用', sr === 'ok', sr)
  const out = JSON.parse(V.takeOutbound() || '[]')
  const types = out.map((x) => x.t)
  ok('出站含 searchFile', types.includes('searchFile'), types.join(','))

  const d2 = JSON.parse(V.diag())
  ok('全链路无 error', !d2.error, String(d2.error || '').slice(0, 300))

  console.log(failures.length === 0 ? '\n查找链路探针 PASS' : `\n查找链路探针 FAIL (${failures.length})`)
  process.exit(failures.length === 0 ? 0 : 1)
}

run().catch((e) => {
  console.log('探针异常: ' + (e && e.stack ? e.stack.split('\n').slice(0, 6).join('\n') : e))
  process.exit(1)
})
