// R2 判据探针：设置面板 / 键位 / 主题 这条真实链路在 QuickJS 里能走多远？
//
// SettingsDialog.vue 与 SearchInFilesPanel.vue 已随 App.vue 进 bundle。
// 本探针驱动真实 ui store 打开设置面板，看 diag.error 与产出结构。
// 运行：node tools/probe-settings.cjs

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

console.log('== 设置/键位/主题链路探针 ==')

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
  const ops0 = V.mount('', '{}')
  ok('mount 产出 ops', ops0.length > 0)
  await new Promise((r) => setImmediate(r))
  await new Promise((r) => setImmediate(r))

  // 关掉自动弹的对话框（mount 后 App.vue 不弹；此处保险）
  const d0 = JSON.parse(V.diag())
  ok('初始无 error', !d0.error, String(d0.error || '').slice(0, 200))

  // —— 真实 settings store：读缺省值 ——
  const theme = V.probeStore('theme')
  ok('settings.editor.theme 可读', theme !== 'null' && theme !== 'ERR', 'theme=' + theme)

  const settingsJson = V.probeStore('settings')
  ok('settings.editor 可序列化', settingsJson.startsWith('{'), settingsJson.slice(0, 120))
  const ed = JSON.parse(settingsJson)
  for (const k of ['fontFamily', 'fontSize', 'lineHeight', 'theme', 'wordWrap']) {
    ok(`settings 含 ${k}`, k in ed, Object.keys(ed).join(','))
  }

  // —— 打开设置面板（真实 ui store；App.vue 用它 v-if 渲染 SettingsDialog）——
  const openRes = V.probeUi('settingsOpen', 'true')
  ok('ui.openSettings 可调用', openRes === 'ok', openRes)
  await new Promise((r) => setImmediate(r))
  await new Promise((r) => setImmediate(r))

  const ops = V.take()
  ok('打开设置后面板产出 ops', ops.length > 0, 'len=' + ops.length)

  const d1 = JSON.parse(V.diag())
  ok('设置面板渲染无 error', !d1.error, String(d1.error || '').slice(0, 400))

  // 面板结构：应出现 settings 相关 class 或文本
  const hasSettings = /settings|设置/.test(ops)
  ok('ops 含设置面板痕迹', hasSettings, ops.slice(0, 200))

  // —— 主题切换（真实 settings.setTheme）——
  const tr = V.probeSettings('setTheme', 'green')
  ok('setTheme(green) 可调用', tr === 'ok', tr)
  await new Promise((r) => setImmediate(r))
  const theme2 = V.probeStore('theme')
  ok('主题已切到 green', theme2 === 'green', 'theme=' + theme2)

  // —— 键位表（真实 keys.ts）——
  const keyInfo = V.probeSettings('keyFor', 'save')
  ok('keys.keyFor(save) 可读', keyInfo !== 'null' && keyInfo !== 'ERR', keyInfo)

  const d2 = JSON.parse(V.diag())
  ok('全链路无 error', !d2.error, String(d2.error || '').slice(0, 300))

  console.log(failures.length === 0 ? '\n设置链路探针 PASS' : `\n设置链路探针 FAIL (${failures.length})`)
  process.exit(failures.length === 0 ? 0 : 1)
}

run().catch((e) => {
  console.log('探针异常: ' + (e && e.stack ? e.stack.split('\n').slice(0, 6).join('\n') : e))
  process.exit(1)
})
