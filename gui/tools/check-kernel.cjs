// R1-E 验收：真实 App.vue + 真实 documents store 的文本，是否真的落在 **Rust 内核**
// （gui/src/edit/bridge.rs 的 KernelBridge）而不是 JS 侧内存表？
//
// 这台探针在 QuickJS 不可用（需要真实 rquickjs 宿主），故用 **Rust 集成测试**
// 实现：src/vline/host.rs 的 tests 里。本文件只做 Node 侧的退化路径回归
//（无 __kb 时 shim 必须仍可用——预检环境不能崩）。
// 运行：node tools/check-kernel.cjs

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

console.log('== 内核桥（无 __kb 退化路径）回归 ==')
console.log('  说明：真内核链路由 Rust 侧 vline::host::tests 覆盖（rquickjs 真实宿主）；')
console.log('        本探针只保证 Node 预检环境（无 __kb）下 shim 不崩、语义一致。')

globalThis.window = globalThis
globalThis.self = globalThis

const bundlePath = path.join(__dirname, '..', 'app-full-bundle.cjs')
if (!fs.existsSync(bundlePath)) {
  console.log('  FAIL  app-full-bundle.cjs 缺失')
  process.exit(1)
}

const src = fs.readFileSync(bundlePath, 'utf8')
const mod = { exports: {} }
try {
  new Function('module', 'exports', 'require', src)(mod, mod.exports, require)
} catch (e) {
  console.log('  FAIL  bundle 装载抛错: ' + (e && e.stack ? e.stack.split('\n')[0] : e))
  process.exit(1)
}

const V = globalThis.VLINE
ok('bundle 装载', !!V)

async function run() {
  let opsStr = ''
  try {
    opsStr = V.mount('', '{}')
  } catch (e) {
    ok('mount', false, String(e).slice(0, 200))
  }
  ok('无 __kb 时 mount 不崩', opsStr.length > 0)

  await new Promise((r) => setImmediate(r))

  const diag = JSON.parse(V.diag())
  ok('无 __kb 时无 error', !diag.error, String(diag.error || '').slice(0, 300))

  // 退化路径下 store 仍可用（文本落 JS 内存表）
  const res = V.openFromHost(
    JSON.stringify({
      t: 'fileOpened',
      path: 'C:\\demo\\k.txt',
      text: '甲\n乙\n丙',
      encoding: 'UTF-8',
      format: '纯文本',
      bom: false,
      dirty: false,
    }),
  )
  ok('openFromHost 受理（退化路径）', res === 'ok', res)
  await new Promise((r) => setImmediate(r))
  ok('标签建立', Number(V.probeStore('count')) >= 1, V.probeStore('count'))

  const shimDiag = globalThis.__monacoShimDiag ? JSON.parse(globalThis.__monacoShimDiag()) : {}
  console.log('  shim diag: ' + JSON.stringify(shimDiag))
  ok('无 __kb 时 hasKb=false（退化标志正确）', shimDiag.hasKb === false, JSON.stringify(shimDiag))

  console.log(failures.length === 0 ? '\n内核桥退化路径 PASS' : `\n内核桥退化路径 FAIL (${failures.length})`)
  process.exit(failures.length === 0 ? 0 : 1)
}

run().catch((e) => {
  console.log('探针异常: ' + (e && e.stack ? e.stack.split('\n').slice(0, 5).join('\n') : e))
  process.exit(1)
})
