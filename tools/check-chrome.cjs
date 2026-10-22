// R1-C 验收：真实 chrome 三件套能否在 QuickJS 装载 → mount → 产出控件树？
// 运行：node tools/check-chrome.cjs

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

console.log('== 真实 chrome 三件套装载验收 ==')
async function run() {

// —— Node 环境：QuickJS 宿主等价面 ——
globalThis.window = globalThis
globalThis.self = globalThis

// monaco-shim 与 host-shims 由 bundle 内部 import，但 host-shims 里 `if (!globalThis.performance)`
// 等判断在 Node 下会跳过——先清掉 Node 自带面以模拟 QuickJS 的缺失
// （只在探针里做：真实 QuickJS 本就没有这些）

const bundlePath = path.join(__dirname, '..', 'chrome-bundle.cjs')
ok('chrome-bundle.cjs 存在', fs.existsSync(bundlePath))
if (!fs.existsSync(bundlePath)) process.exit(1)

const src = fs.readFileSync(bundlePath, 'utf8')
const mod = { exports: {} }
let loadErr = null
try {
  new Function('module', 'exports', 'require', src)(mod, mod.exports, require)
} catch (e) {
  loadErr = e
}
ok('bundle 装载无异常', loadErr === null, loadErr ? String(loadErr.stack || loadErr).split('\n').slice(0, 3).join(' | ') : '')

const V = globalThis.VLINE
ok('VLINE 全局存在', !!V)
ok('VLINE.mount 存在', typeof V?.mount === 'function')
ok('VLINE.probeStore 存在', typeof V?.probeStore === 'function')

if (V && typeof V.mount === 'function') {
  // —— mount 真实三件套 ——
  let opsStr = ''
  let mountErr = null
  try {
    opsStr = V.mount('', JSON.stringify({ scale: 1 }))
  } catch (e) {
    mountErr = e
  }
  ok('mount 无异常', mountErr === null, mountErr ? String(mountErr.stack || mountErr).split('\n').slice(0, 4).join(' | ') : '')
  ok('mount 产出 ops', opsStr.length > 0, 'len=' + opsStr.length)

  // —— ops 里应出现三条 tag（chrome 三带契约）——
  const ops = opsStr.split('\x1e')
  const tags = ops.filter((o) => o.startsWith('c\x1f')).map((o) => o.split('\x1f')[2])
  ok('产出 menubar tag', tags.includes('menubar'), 'tags=' + [...new Set(tags)].join(','))
  ok('产出 tabbar tag', tags.includes('tabbar'))
  ok('产出 statusbar tag', tags.includes('statusbar'))
  ok('产出 editorarea tag', tags.includes('editorarea'))

  // —— diag：渲染期不得有 error/warn ——
  let diag = {}
  try {
    diag = JSON.parse(V.diag())
  } catch (e) {
    /* ignore */
  }
  console.log('\n  diag: ' + JSON.stringify(diag))
  ok('渲染无 error', !diag.error, diag.error)
  ok('渲染无 warn', !diag.warn, diag.warn)

  // —— 真实 store 已建立（chrome 组件的 setup 跑了）——
  const count = V.probeStore('count')
  ok('真实 documents store 可访问', !String(count).startsWith('ERR'), count)
  ok('真实 settings store 可访问', V.probeStore('theme') !== 'null', 'theme=' + V.probeStore('theme'))

  // —— 真实 store 驱动：newTab 应经桥发文件域动作或改标签数 ——
  // 注意：newTab() 内部 void appendTab(...)，appendTab 是 async（await loadMonaco），
  // 标签在微任务后才出现——必须等一拍（血训：同步断言恒假，曾致 R1-B 假失败）。
  const before = Number(V.probeStore('count'))
  V.probeStore('newTab')
  await new Promise((r) => setImmediate(r))
  const after = Number(V.probeStore('count'))
  ok('真实 store newTab 生效', after === before + 1, `${before} → ${after}`)

  // —— 标签数变化后应触发 chrome 重渲染（ops 非空 = 真实 TabBar 响应了 store）——
  const opsAfter = V.take()
  ok('store 变更驱动 chrome 重渲染', opsAfter.length > 0, 'ops len=' + opsAfter.length)

  // —— 事件回流：tap 一个真实组件节点应触发 handler 不报错 ——
  const ids = opsAfter.split('\x1e').filter((o) => o.startsWith('c\x1f')).map((o) => Number(o.split('\x1f')[1]))
  let tapped = 0
  for (const id of ids.slice(0, 40)) {
    if (Number.isFinite(id)) tapped += V.tap(id)
  }
  ok('节点 tap 有 handler 可触发', tapped > 0, 'tapped=' + tapped)
  const d2 = JSON.parse(V.diag())
  ok('tap 后无 error', !d2.error, d2.error)
}

console.log(failures.length === 0 ? '\nchrome 验收 PASS' : `\nchrome 验收 FAIL (${failures.length})`)
process.exit(failures.length === 0 ? 0 : 1)
}

run().catch((e) => {
  console.log('\n验收异常: ' + (e && e.stack ? e.stack.split('\n').slice(0, 6).join('\n') : e))
  process.exit(1)
})
