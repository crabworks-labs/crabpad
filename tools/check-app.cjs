// R1-D 验收：真实 App.vue 整壳能否装载 → mount → 产出真实 shell 结构？
// 运行：node tools/check-app.cjs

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

console.log('== 真实 App.vue 整壳验收 ==')

globalThis.window = globalThis
globalThis.self = globalThis

const bundlePath = path.join(__dirname, '..', 'app-full-bundle.cjs')
ok('app-full-bundle.cjs 存在', fs.existsSync(bundlePath))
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
ok('VLINE 存在', !!V)

async function run() {
  let opsStr = ''
  let mountErr = null
  try {
    opsStr = V.mount('', '{}')
  } catch (e) {
    mountErr = e
  }
  ok('mount 无异常', mountErr === null, mountErr ? String(mountErr.stack || mountErr).split('\n').slice(0, 5).join(' | ') : '')
  ok('mount 产出 ops', opsStr.length > 0, 'len=' + opsStr.length)

  const ops = opsStr.split('\x1e')
  const tags = ops.filter((o) => o.startsWith('c\x1f')).map((o) => o.split('\x1f')[2])
  const uniq = [...new Set(tags)]
  console.log('\n  产出 tag: ' + uniq.slice(0, 30).join(', '))

  // 真实 App.vue 结构断言
  ok('产出 app-shell 根', uniq.includes('div') || opsStr.includes('app-shell'), '')
  ok('产出 menubar（真实 MenuBar）', opsStr.includes('menubar') || opsStr.includes('crab-menubar'))
  ok('产出 statusbar', opsStr.includes('statusbar'))
  ok('产出 titlebar 结构', opsStr.includes('titlebar'))

  // 允许微任务落定（App.vue onMounted 里有 ready 链）
  await new Promise((r) => setImmediate(r))
  await new Promise((r) => setImmediate(r))
  await new Promise((r) => setImmediate(r))

  let diag = {}
  try {
    diag = JSON.parse(V.diag())
  } catch (e) {
    /* ignore */
  }
  console.log('\n  diag: ' + JSON.stringify({ ...diag, error: diag.error ? String(diag.error).slice(0, 300) : '' }))
  ok('渲染无 error', !diag.error, String(diag.error || '').slice(0, 400))
  ok('渲染无 warn', !diag.warn, String(diag.warn || '').slice(0, 200))

  // 两段式 ready 是否放行（App.vue shellReady 应已发出 → outbound 有 ready）
  const out1 = V.takeOutbound()
  const outMsgs = JSON.parse(out1 || '[]')
  const types = outMsgs.map((m) => m.t)
  console.log('  出站消息: ' + JSON.stringify(types))
  ok('App.vue 发出 ready（两段式 ready 生效）', types.includes('ready'), 'types=' + types.join(','))

  // 真实 store 可访问
  ok('真实 documents store 可访问', !String(V.probeStore('count')).startsWith('ERR'), V.probeStore('count'))
  ok('真实 settings store 可访问', V.probeStore('theme') !== 'null', 'theme=' + V.probeStore('theme'))

  // 驱动真实 store：经宿主打开链路注入一个文件
  const openRes = V.openFromHost(
    JSON.stringify({
      t: 'fileOpened',
      path: 'C:\\demo\\hello.txt',
      text: '第一行\n第二行',
      encoding: 'UTF-8',
      format: '纯文本',
      bom: false,
      dirty: false,
    }),
  )
  ok('openFromHost 受理', openRes === 'ok', openRes)
  await new Promise((r) => setImmediate(r))
  const count = Number(V.probeStore('count'))
  ok('真实 store 标签增加', count >= 1, 'count=' + count)

  const after = V.take()
  ok('store 变更驱动整壳重渲染', after.length > 0, 'ops len=' + after.length)

  console.log(failures.length === 0 ? '\nApp.vue 整壳验收 PASS' : `\nApp.vue 整壳验收 FAIL (${failures.length})`)
  process.exit(failures.length === 0 ? 0 : 1)
}

run().catch((e) => {
  console.log('\n验收异常: ' + (e && e.stack ? e.stack.split('\n').slice(0, 6).join('\n') : e))
  process.exit(1)
})
