// SFC 编译链（E5 22 组件适配第一批）：现有 .vue 组件 → QuickJS 宿主可加载的 CJS bundle。
//
// 链路：@vue/compiler-sfc（script setup + template → render 函数）→ esbuild
// （CJS + minify，血训：未 minify 的 228KB bundle 在 QuickJS 报空 eval 异常）。
// 依赖取当前仓库 ui/node_modules（离线、无 npm install）；vue/@vue/*
// 经 nodePaths 解析，复制仓库或从其它 cwd 调用时仍只读取当前仓库。
//
// 运行：node packages/crabpad-sdk/crabpad/build/build-ui.cjs（Node 22+）

const path = require('path')
const fs = require('fs')

const ROOT = path.resolve(__dirname, '../../../..')
const { entryFile: APP_ENTRY } = require('../../project/project-config.cjs').loadProjectConfig(ROOT)
const UI_ROOT = path.join(ROOT, 'ui')
const esbuild = require(path.join(UI_ROOT, 'node_modules', 'esbuild'))
// SFC 编译链 / naive ESM 解析 / 运行时闸门插件：与 build-webref.cjs（web 孪生
// 参照）共用，住 packages/crabpad-sdk/build/ui-build-plugins.cjs（2026-10-31 原样迁出）
const { NativeUiCompiler } = require('../../build/ui-build-plugins.cjs')
const { BUNDLES: SHIPPED_BUNDLES } = require('../../licenses/bundle-license-inputs.cjs')
const { NATIVE_VUE, CSSR_NATIVE, vueSfcPlugin, createVueSfcPlugin, naiveEsmPlugin, nativeVuePlugin, templateTsPlugin } =
  new NativeUiCompiler(path.join(UI_ROOT, 'node_modules'))

// 产物一律落 target/bundles（仓库根只留一个入口 crabpad.js）：
// 目录每次正式编译前由 SDK 构建编排清空，构建顺序固定为 bundle → cargo。
const BUNDLE_DIR = path.join(path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target'), 'bundles')
fs.mkdirSync(BUNDLE_DIR, { recursive: true })
const OUT = path.join(BUNDLE_DIR, 'ui-bundle.cjs')
// esbuild metafile of the bundles that ship in the application package: the license inventory
// (package-app.cjs → writeDistribution) lists the npm packages these bundles really consumed.
// It lands next to native-styles.json at the target root, not inside bundles/, whose file set is
// sealed exactly.
const PACKAGED_BUNDLES = new Set(SHIPPED_BUNDLES)
const METAFILE = path.join(path.dirname(BUNDLE_DIR), 'ui-metafile.json')
const crypto = require('crypto')
const hash = value => crypto.createHash('sha256').update(value).digest('hex')
const METAFILE_INPUTS = {}
const METAFILE_BUNDLE_HASHES = {}
let packagedSeen = 0

/**
 * 构建标识（热修 §6.4）：git 短 sha + UTC 时间戳。写进每个 bundle 的首部注释，
 * package-app.cjs 再把同一值填进 assets.manifest.json —— 排障时「bundle 是哪一次
 * 编译出来的」不必靠文件时间猜（sha256 只回答「相不相符」，不回答「是哪一版」）。
 */
const BUILD_ID = (() => {
  let git = 'nogit'
  try {
    git = require('child_process')
      .execSync('git rev-parse --short HEAD', {
        cwd: ROOT,
        stdio: ['ignore', 'pipe', 'ignore'],
      })
      .toString()
      .trim()
  } catch {
    /* 无 git 环境（干净解包/CI 缺 .git）不阻塞构建 */
  }
  return `${git}+${new Date().toISOString().replace(/[:.]/g, '-')}`
})()

/** 稳定短 id（compileScript/compileTemplate 的 scope id 与 hmr key 用）——已随
 *  SFC 插件迁往 packages/crabpad-sdk/build/ui-build-plugins.cjs */

const buildOnce = (entry, outfile, label, extraPlugins) =>
  esbuild
    .build({
      absWorkingDir: ROOT,
      entryPoints: [entry],
      bundle: true,
      outfile,
      format: 'cjs',
      platform: 'neutral',
      // exports 字段优先于 mainFields（vue 3.5 有 exports 映射）——conditions 加
      // 'require' 强制 CJS 分支（index.js → dist/vue.cjs.js 自包含生产版，feature
      // flags 已烘焙），避免 esm-bundler 版在无 define 注入时行为退化
      conditions: ['require', 'default'],
      // platform neutral 缺省不读 main/module（naive 的传递依赖 vooks/seemly/
      // evtd/lodash-es 都没有 exports 映射）——显式声明并优先 ESM。
      mainFields: ['module', 'main'],
      // 双保险：esm-bundler 版若被其它依赖间接引入（pinia 等），flags 显式注入。
      // process.env.NODE_ENV 血训：vue 的 exports require→index.js 入口在
      // import 期读 process.env.NODE_ENV 分派 dev/prod（QuickJS 无 process →
      // ReferenceError），define 折叠后该分支编译期消解且只打包 prod 版。
      define: {
        'process.env.NODE_ENV': '"production"',
        __VUE_OPTIONS_API__: 'true',
        __VUE_PROD_DEVTOOLS__: 'false',
        __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false',
      },
      target: 'es2020',
      minify: true,
      metafile: true,
      alias: {
        vue: NATIVE_VUE,
        '@css-render/vue3-ssr': CSSR_NATIVE,
        'crabpad-ui': path.join(UI_ROOT, 'src/components/native/index.ts'),
        'crabpad-sdk/window': path.join(ROOT, 'packages/crabpad-sdk/vue-native/runtime/window-api.js'),
        'crabpad-sdk/shell': path.join(ROOT, 'packages/crabpad-sdk/vue-native/components/index.js'),
        'crabpad-sdk/host': path.join(ROOT, 'packages/crabpad-sdk/vue-native/runtime/host-api.js'),
      },
      nodePaths: [path.join(UI_ROOT, 'node_modules')],
      plugins: [naiveEsmPlugin, nativeVuePlugin, ...(extraPlugins || []),
        label === 'ui-bundle.cjs'
          ? createVueSfcPlugin({ sourceSeal: path.join(ROOT, 'ui/src/scaffold/LayoutFixture.vue') })
          : vueSfcPlugin],
      logLevel: 'info',
    })
    .then((result) => {
      if (PACKAGED_BUNDLES.has(label)) { packagedSeen += 1; Object.assign(METAFILE_INPUTS, result.metafile.inputs) }
      const inputs = Object.keys(result.metafile.inputs)
      const runtimeDom = inputs.filter((p) => p.includes('@vue/runtime-dom'))
      if (runtimeDom.length) {
        throw new Error(`${label} 仍引入 runtime-dom：${runtimeDom.join(', ')}`)
      }
      // naive-ui 样式挂载的 DOM 闸门：引了 naive 就必须走平台适配层，
      // 官方 useSsrAdapter 在「有 document」时返回 undefined → css-render
      // mount 会 document.head 插 <style>（QuickJS 无 DOM，首挂即崩）。
      const usesNaive = inputs.some((p) => p.replace(/\\/g, '/').includes('node_modules/naive-ui/'))
      if (usesNaive) {
        const realSsr = inputs.filter((p) => p.replace(/\\/g, '/').includes('@css-render/vue3-ssr/'))
        if (realSsr.length) {
          throw new Error(`${label} 绕过了 cssr 适配层：${realSsr.join(', ')}`)
        }
        if (!inputs.some((p) => path.resolve(ROOT, p) === CSSR_NATIVE)) {
          throw new Error(`${label} 引用了 naive-ui 但未走 ${CSSR_NATIVE}`)
        }
      }
      // 首部戳 buildId（esbuild minify 会吞注释，故在产物落盘后再拼）
      const body = fs.readFileSync(outfile, 'utf8')
      const stamped = `/*! crabpad-build-id: ${BUILD_ID} */\n${body}`
      fs.writeFileSync(outfile, stamped)
      if (PACKAGED_BUNDLES.has(label)) METAFILE_BUNDLE_HASHES[label] = hash(stamped)
      const kb = (fs.statSync(outfile).size / 1024).toFixed(1)
      console.log(`${label} 就绪：${kb} KB → ${outfile}（runtime-core 无 runtime-dom）`)
    })
    .catch((err) => {
      console.error(`${label} 编译失败：`, err)
      process.exit(1)
    })

// crabpad.js = 产品入口（缺省整壳）；其余四档为开发/中间态对照，住 ui/native/entries/
// entries/ui.js = 组件适配工装；entries/app.js = App 骨架（chrome + overlay 层）
// entries/chrome.js = R1 真实 chrome（真实 MenuBar/TabBar/StatusBar + 真 stores + editor shim）
buildOnce(path.join(ROOT, 'ui', 'native', 'entries', 'ui.js'), OUT, 'ui-bundle.cjs')
  .then(() =>
    buildOnce(
      path.join(ROOT, 'ui', 'native', 'entries', 'app.js'),
      path.join(BUNDLE_DIR, 'app-bundle.cjs'),
      'app-bundle.cjs'
    )
  )
  .then(() =>
    buildOnce(
      path.join(ROOT, 'ui', 'native', 'entries', 'chrome.js'),
      path.join(BUNDLE_DIR, 'chrome-bundle.cjs'),
      'chrome-bundle.cjs'
    )
  )
  // 此处曾多传一个 stubPlugin（把 EditorHost/PreviewPane 打进根目录 stubs/ 的桩），
  // 2026-10-23 取证为死代码并连桩删除：它的 onResolve filter
  // `/\.\/(EditorHost|PreviewPane)\.vue$/` 从不命中——真实 import 是
  // `./components/EditorHost.vue`（ui/src/App.vue:12,18），名字前是 `components/`
  // 而非紧邻的 `./`。产物对账：五个 bundle 内 `editor-host-stub` 各 0 次，真组件独有
  // 的 `editor-host-split`/`editor-host-diff` 各 1 次。事实方案 = 根目录
  // `ui/native/components/editor-shim.js`（crabpad.js 首个 import）承接编辑器/DOM 面，真实组件照常
  // 打包，编辑视口与预览的像素仍归 Rust 侧绘制。
  .then(() =>
    buildOnce(
      APP_ENTRY,
      path.join(BUNDLE_DIR, 'app-full-bundle.cjs'),
      'app-full-bundle.cjs',
      [templateTsPlugin]
    )
  )
  // vue-bundle = V 线控件工具包演示档（--vline / --shot-vline 用；不入 dist-app）
  // 曾是「手工敲一条 esbuild 命令」的产物且不入库 ⇒ 清仓库时删掉就无法重建
  .then(() =>
    buildOnce(
      path.join(ROOT, 'ui', 'native', 'entries', 'vline.js'),
      path.join(BUNDLE_DIR, 'vue-bundle.cjs'),
      'vue-bundle.cjs'
    )
  )
  .then(() => {
    // 供 package-app.cjs 填 assets.manifest.json 的 buildId（单一来源）
    fs.writeFileSync(path.join(BUNDLE_DIR, 'build-id.txt'), `${BUILD_ID}\n`)
    console.log(`build-id.txt: ${BUILD_ID}`)
    if (packagedSeen !== PACKAGED_BUNDLES.size) {
      console.error(`ui-metafile: expected the ${PACKAGED_BUNDLES.size} packaged bundles, saw ${packagedSeen}`)
      process.exit(1)
    }
    fs.writeFileSync(METAFILE, JSON.stringify({ absWorkingDir: ROOT, buildId: BUILD_ID,
      bundleSha256: METAFILE_BUNDLE_HASHES, inputs: METAFILE_INPUTS }, null, 1) + '\n')
    console.log(`ui-metafile.json: ${Object.keys(METAFILE_INPUTS).length} inputs → ${METAFILE}`)
  })
