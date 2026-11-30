// web 孪生场景打包（2026-10-31 跨引擎保真对照）：packages/crabpad-sdk/crabpad/reference/webref/entries/*.js 四档
// 场景 → target/webref/<场景>/{index.js,index.html}（真浏览器可加载：iife + 真
// runtime-dom + naive cssr 运行时样式）。
//
// 与 build-ui.cjs 的本质差异只有别名两处：**vue 不别名**（真 Vue，web 参照就
// 是浏览器语义）、**@css-render/vue3-ssr 不别名**（css-render 真挂 <style> 到
// document.head——那正是 naive 在 web 端的样式真源）。SFC/naive 解析插件与产品
// 构建共用 packages/crabpad-sdk/build/ui-build-plugins.cjs。
//
// 运行：node packages/crabpad-sdk/crabpad/reference/build-webref.cjs（check-webref.cjs 会自动调它）
// 产物不入库（target/ 每次编译前清空；本脚本可随时重建）。

const path = require('path')
const fs = require('fs')
const { browserCompilerOptions } = require('../lib/webref-browser-results.cjs')
const tsconfigRaw = browserCompilerOptions(path.resolve(__dirname, '../../../..'))

const ROOT = path.resolve(__dirname, '../../../..')
const UI_ROOT = path.join(ROOT, 'ui')
const { NativeUiCompiler } = require('../../build/ui-build-plugins.cjs')
const { createVueSfcPlugin, naiveEsmPlugin, templateTsPlugin } = new NativeUiCompiler(path.join(UI_ROOT, 'node_modules'))
const esbuild = require(path.join(UI_ROOT, 'node_modules', 'esbuild'))

const TARGET = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
const OUT_DIR = path.join(TARGET, 'webref')

const SCENES = ['mbox', 'banner', 'about', 'fileicon', 'select']

const HTML = `<!doctype html>
<meta charset=utf-8>
<link rel=stylesheet href=./index.css>
<script>
// 诊断钩子：模块求值/装载失败必须**可见**（headless 里 console 无人听）——
// 错误渲染成黄底横幅进截图，对照工具读到异常画面即归因有据
window.__webrefErrors = []
window.__webrefFail = function (message) {
  window.__webrefErrors.push(String(message))
  document.title = 'webref ERROR'
}
window.addEventListener('error', function (e) {
  window.__webrefFail('PAGE-ERROR: ' + (e.message || (e.target && (e.target.src || e.target.href)) || e.error || 'resource load failed'))
  var d = document.createElement('pre')
  d.style.cssText = 'position:fixed;inset:auto 0 0 0;z-index:99999;background:#ffdf00;color:#000;' +
    'font:12px monospace;padding:6px;white-space:pre-wrap;max-height:40%;overflow:hidden'
  d.textContent = 'PAGE-ERROR: ' + (e.message || e.error) + '\\n' + ((e.error && e.error.stack) || '')
  document.documentElement.appendChild(d)
}, true)
window.addEventListener('unhandledrejection', function (e) {
  window.__webrefFail('PAGE-REJECT: ' + ((e.reason && (e.reason.stack || e.reason.message)) || e.reason))
  var d = document.createElement('pre')
  d.style.cssText = 'position:fixed;inset:auto 0 0 0;z-index:99999;background:#9fd4ff;color:#000;' +
    'font:12px monospace;padding:6px;white-space:pre-wrap;max-height:40%;overflow:hidden'
  d.textContent = 'PAGE-REJECT: ' + ((e.reason && (e.reason.stack || e.reason.message)) || e.reason)
  document.documentElement.appendChild(d)
})
</script>
<style>
  /* 场景契约②：native 场景的可见底 = body 自身 CSS 背景（styles.css body
   * { background: var(--chrome) }，dark 下 #1e1e20）——这里**不得**再写
   * background 抢级联（曾写 #101617 清屏色把 body 背景盖掉，遮罩不变量当场
   * 假红：0.36 黑罩叠 #101617=(10,14,14) ≠ native 的叠 --chrome=(19,19,20)）*/
  html, body { margin: 0; height: 100%; overflow: hidden; }
  #app { height: 100%; }
</style>
<div id=app></div>
<script src=./index.js onerror="window.__webrefFail('SCRIPT-LOAD-FAILED: ./index.js');var d=document.createElement('pre');d.style.cssText='position:fixed;inset:auto 0 0 0;z-index:99999;background:#ff00ff;color:#000;font:12px monospace;padding:6px';d.textContent='SCRIPT-LOAD-FAILED: ./index.js 没加载出来';document.documentElement.appendChild(d)"></script>
`

async function buildOnce(scene) {
  const dir = path.join(OUT_DIR, scene)
  fs.mkdirSync(dir, { recursive: true })
  const outfile = path.join(dir, 'index.js')
  const result = await esbuild.build({
    entryPoints: [path.join(__dirname, 'webref', 'entries', scene + '.js')],
    bundle: true,
    outfile,
    // 真 Vue（runtime-dom）：web 参照 = 浏览器语义，禁用 platform 别名
    alias: {},
    format: 'iife',
    platform: 'browser',
    conditions: ['require', 'default'],
    mainFields: ['module', 'main'],
    define: {
      'process.env.NODE_ENV': '"production"',
      __VUE_OPTIONS_API__: 'true',
      __VUE_PROD_DEVTOOLS__: 'false',
      __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false',
    },
    target: 'es2020',
    // One sealed config for every source; automatic parent/extends discovery is disabled.
    tsconfigRaw,
    minify: true,
    metafile: true,
    nodePaths: [path.join(UI_ROOT, 'node_modules')],
    plugins: [naiveEsmPlugin, createVueSfcPlugin({ browserStyles: true }), templateTsPlugin],
    logLevel: 'silent',
  })
  // CSS 与 JS 同名产出（esbuild 对 index.js 的 css import 产 index.css）
  if (!fs.existsSync(path.join(dir, 'index.css'))) {
    throw new Error(`webref/${scene}: esbuild 未产出 index.css（styles.css import 断了？）`)
  }
  fs.writeFileSync(path.join(dir, 'index.html'), HTML)
  const kb = (fs.statSync(outfile).size / 1024).toFixed(1)
  const inputs = Object.keys(result.metafile.inputs)
  const usesNaive = inputs.some((p) => p.replace(/\\/g, '/').includes('node_modules/naive-ui/'))
  // 反向闸门：web 参照必须含真 runtime-dom（native 侧是禁止的，这里缺失才说明
  // 别名/解析配错，页面会跑成 runtime-core 而拿不到真 DOM 语义）
  const hasRuntimeDom = inputs.some((p) => p.replace(/\\/g, '/').includes('@vue/runtime-dom'))
  console.log(
    `webref/${scene} 就绪：${kb} KB naive=${usesNaive ? '有' : '无'} runtime-dom=${hasRuntimeDom ? '有' : '缺'}`,
  )
  if (usesNaive && !hasRuntimeDom) {
    throw new Error(`webref/${scene} 引了 naive 却没有 runtime-dom（参照侧配置错误）`)
  }
}

;(async () => {
  fs.mkdirSync(OUT_DIR, { recursive: true })
  for (const scene of SCENES) {
    await buildOnce(scene)
  }
  console.log(`webref ${SCENES.length} 场景就绪 → ${OUT_DIR}`)
})().catch((err) => {
  console.error('webref 编译失败：', err)
  process.exit(1)
})
