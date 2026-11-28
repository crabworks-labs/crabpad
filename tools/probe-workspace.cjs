// R4 判据探针：工作区侧栏（WorkspacePane.vue）/ 崩溃恢复横幅（RecoveryBanner.vue）
// 这条真实链路在 QuickJS 里能走多远？
//
// 组件已随 App.vue 进 app-full-bundle；本探针驱动真实 ui/documents store，
// 看 diag.error 与产出结构（JS 侧），宿主侧由 appshell 单测 + --shot-app-full 覆盖。
// 运行：node tools/probe-workspace.cjs

const path = require('path')
const fs = require('fs')
const { testTempRoot } = require('./tests/helpers/project-temp.cjs')
const ROOT = path.resolve(__dirname, '..')

const failures = []
const ok = (name, cond, detail) => {
  if (cond) console.log(`  PASS  ${name}`)
  else {
    console.log(`  FAIL  ${name}${detail ? ' — ' + detail : ''}`)
    failures.push(name)
  }
}

console.log('== 工作区 / 崩溃恢复链路探针 ==')

globalThis.window = globalThis
globalThis.self = globalThis

const bundlePath = path.join(__dirname, '..', 'app-full-bundle.cjs')
const src = fs.readFileSync(bundlePath, 'utf8')
const mod = { exports: {} }
try {
  new Function('module', 'exports', 'require', src)(mod, mod.exports, require)
} catch (e) {
  console.log('  FAIL  装载: ' + (e && e.stack ? e.stack.split('\n')[0] : e))
  process.exit(1)
}

const V = globalThis.VLINE

/** 造一个真实的工作区目录：一个子目录 + 三个文件（覆盖排序与 dir 判定） */
function makeWorkspace() {
  const root = path.join(testTempRoot(ROOT), `crabpad-ws-probe-${process.pid}`)
  fs.rmSync(root, { recursive: true, force: true })
  fs.mkdirSync(path.join(root, 'sub'), { recursive: true })
  fs.writeFileSync(path.join(root, 'b.txt'), 'b')
  fs.writeFileSync(path.join(root, 'a.md'), '# a')
  fs.writeFileSync(path.join(root, 'Z.log'), 'z')
  fs.writeFileSync(path.join(root, 'sub', 'inner.txt'), 'inner')
  return root
}

const tick = () => new Promise((r) => setImmediate(r))

async function run() {
  const root = makeWorkspace()

  const ops0 = V.mount('', '{}')
  ok('mount 产出 ops', ops0.length > 0)
  await tick()
  await tick()

  const d0 = JSON.parse(V.diag())
  ok('初始无 error', !d0.error, String(d0.error || '').slice(0, 200))

  // —— 工作区侧栏：无根空态 ——
  // ui.workspaceRoot 初始即 null（不清零，直接开可见性即空态分支）
  const visRes = V.probeUi('workspaceVisible', 'true')
  ok('ui.workspaceVisible 可写', visRes === 'ok', visRes)
  await tick()
  await tick()

  let ops = V.take()
  ok('切换可见性后产出 ops', ops.length > 0, 'len=' + ops.length)
  ok('ops 含 workspace-pane 节点', ops.includes('workspace-pane'), ops.slice(0, 200))
  ok('ops 含空态引导 class', ops.includes('ws-guide'), '')
  let d = JSON.parse(V.diag())
  ok('空态侧栏渲染无 error', !d.error, String(d.error || '').slice(0, 300))

  // —— 有根：宿主回 workspaceRoot + workspaceEntries 之后的可见行 ——
  const uiState = JSON.parse(V.probeStore('ui'))
  ok('probeStore(ui) 反映 workspaceVisible', uiState.workspace === true, JSON.stringify(uiState))

  // 模拟宿主两款回包（真实线形，见 ui/src/bridge/protocol/editor.ts）
  V.pushHost(JSON.stringify({ t: 'workspaceRoot', path: root }))
  await tick()
  await tick()

  const entries = fs
    .readdirSync(root, { withFileTypes: true })
    .map((e) => ({
      name: e.name,
      dir: e.isDirectory(),
      size: e.isDirectory() ? 0 : fs.statSync(path.join(root, e.name)).size,
    }))
  V.pushHost(JSON.stringify({ t: 'workspaceEntries', path: root, entries }))
  await tick()
  await tick()

  ops = V.take()
  ok('有根后产出 ops（根层行）', ops.length > 0, 'len=' + ops.length)
  ok('ops 含 ws-node 行', ops.includes('ws-node'), '')
  ok('ops 含目录箭头 ws-arrow', ops.includes('ws-arrow'), '')
  ok('ops 含文件名 ws-name', ops.includes('ws-name'), '')
  ok('ops 含子目录名 sub', ops.includes('sub'), '')
  ok('ops 含文件名 a.md', ops.includes('a.md'), '')
  d = JSON.parse(V.diag())
  ok('有根侧栏渲染无 error', !d.error, String(d.error || '').slice(0, 400))

  // 根名（basename）出现在头部
  ok('头部含根目录名', ops.includes(path.basename(root)), '')

  // —— 懒加载展开：workspaceEntries 回包只对已请求路径生效 ——
  // （JS 侧 ensureLoaded 由点击触发；探针直接验 onHostMessage 对未知路径静默）
  V.pushHost(JSON.stringify({ t: 'workspaceEntries', path: path.join(root, 'nope'), entries: [] }))
  await tick()
  d = JSON.parse(V.diag())
  ok('未知路径回包不炸', !d.error, String(d.error || '').slice(0, 300))

  // —— 崩溃恢复横幅：recoveryCandidates 驱动 documents store ——
  V.pushHost(
    JSON.stringify({
      t: 'recoveryCandidates',
      files: [{ path: path.join(root, 'a.md'), bak: 'a.md-1234abcd.bak' }],
    }),
  )
  await tick()
  await tick()
  ops = V.take()
  ok('候选回包后产出 ops', ops.length > 0, 'len=' + ops.length)
  ok('ops 含 recovery-banner', ops.includes('recovery-banner'), ops.slice(0, 300))
  d = JSON.parse(V.diag())
  ok('恢复横幅渲染无 error', !d.error, String(d.error || '').slice(0, 300))

  // 横幅「忽略并清除」→ 出站 clearBackups（真实 bridge client）
  const out = JSON.parse(V.takeOutbound())
  ok('出站队列可读', Array.isArray(out), JSON.stringify(out).slice(0, 160))

  fs.rmSync(root, { recursive: true, force: true })
  fs.rmSync(path.join(testTempRoot(ROOT), `crabpad-ws-probe-${process.pid}`), {
    recursive: true,
    force: true,
  })

  console.log(failures.length === 0 ? '\n工作区链路探针 PASS' : `\n工作区链路探针 FAIL (${failures.length})`)
  process.exit(failures.length === 0 ? 0 : 1)
}

run().catch((e) => {
  console.log('探针异常: ' + (e && e.stack ? e.stack.split('\n').slice(0, 6).join('\n') : e))
  process.exit(1)
})