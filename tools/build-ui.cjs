// SFC 编译链（E5 22 组件适配第一批）：现有 .vue 组件 → QuickJS 宿主可加载的 CJS bundle。
//
// 链路：@vue/compiler-sfc（script setup + template → render 函数）→ esbuild
// （CJS + minify，血训：未 minify 的 228KB bundle 在 QuickJS 报空 eval 异常）。
// 依赖直接取 te/ui/node_modules 绝对路径（离线、无 npm install）；vue/@vue/*
// 经 nodePaths 解析（worktree 内 symlink 仅作编辑器提示用）。
//
// 运行：node tools/build-ui.cjs（Node 22+）

const path = require('path')
const fs = require('fs')

const UI_ROOT = 'D:/cache/code_agent/workspace/te/ui'
const esbuild = require(path.join(UI_ROOT, 'node_modules', 'esbuild'))
const { parse, compileScript, compileTemplate } = require(
  path.join(UI_ROOT, 'node_modules', '@vue', 'compiler-sfc'),
)

// 产物一律落 target/bundles（仓库根只留一个入口 crabpad.js）：
// 目录每次编译前由 build-all.ps1 ⓪ 步清空，故构建顺序固定为 bundle → cargo。
const ROOT = path.join(__dirname, '..')
const BUNDLE_DIR = path.join(ROOT, 'target', 'bundles')
fs.mkdirSync(BUNDLE_DIR, { recursive: true })
const OUT = path.join(BUNDLE_DIR, 'ui-bundle.cjs')

/**
 * 构建标识（热修 §6.4）：git 短 sha + UTC 时间戳。写进每个 bundle 的首部注释，
 * package-app.ps1 再把同一值填进 assets.manifest.json —— 排障时「bundle 是哪一次
 * 编译出来的」不必靠文件时间猜（sha256 只回答「相不相符」，不回答「是哪一版」）。
 */
const BUILD_ID = (() => {
  let git = 'nogit'
  try {
    git = require('child_process')
      .execSync('git rev-parse --short HEAD', {
        cwd: path.join(__dirname, '..'),
        stdio: ['ignore', 'pipe', 'ignore'],
      })
      .toString()
      .trim()
  } catch {
    /* 无 git 环境（干净解包/CI 缺 .git）不阻塞构建 */
  }
  return `${git}+${new Date().toISOString().replace(/[:.]/g, '-')}`
})()

/** 稳定短 id（compileScript/compileTemplate 的 scope id 与 hmr key 用） */
function hash(str) {
  let h = 5381
  for (let i = 0; i < str.length; i++) h = ((h << 5) + h + str.charCodeAt(i)) >>> 0
  return 'x' + h.toString(36)
}

const vueSfcPlugin = {
  name: 'vue-sfc',
  setup(build) {
    // esbuild 的 onLoad path 不含 query（query 只在 onResolve 可见）——
    // 用 namespace 分流 script/template 虚拟模块（官方推荐手法）
    build.onResolve({ filter: /\.vue\?vue&type=(script|template)$/ }, (args) => {
      const ns = args.path.includes('type=script') ? 'vue-script' : 'vue-template'
      // 绝对化（namespace 内 onLoad 拿不到 resolveDir）
      return { path: path.resolve(args.resolveDir, args.path), namespace: ns }
    })

    const parseSfc = (p, resolveDir) => {
      const rel = p.split('?')[0]
      const file = path.isAbsolute(rel) ? rel : path.resolve(resolveDir || '.', rel)
      const source = fs.readFileSync(file, 'utf8')
      const { descriptor, errors } = parse(source, { filename: file })
      if (errors.length) {
        return { errors: errors.map((e) => ({ text: String(e.message || e) })) }
      }
      return { file, descriptor, id: hash(file) }
    }

    build.onLoad({ filter: /\.vue\?.*$/, namespace: 'vue-script' }, (args) => {
      const r = parseSfc(args.path, args.resolveDir)
      if (r.errors) return { errors: r.errors }
      if (!r.descriptor.script && !r.descriptor.scriptSetup) {
        return { contents: 'export default {}', loader: 'js', resolveDir: path.dirname(r.file) }
      }
      const sc = compileScript(r.descriptor, { id: r.id })
      return { contents: sc.content, loader: 'ts', resolveDir: path.dirname(r.file) }
    })

    build.onLoad({ filter: /\.vue\?.*$/, namespace: 'vue-template' }, (args) => {
      const r = parseSfc(args.path, args.resolveDir)
      if (r.errors) return { errors: r.errors }
      if (!r.descriptor.template) {
        return {
          contents: 'export function render() { return null }',
          loader: 'js',
          resolveDir: path.dirname(r.file),
        }
      }
      // bindingMetadata：模板变量绑定判定（script setup 的 import 变量必须
      // 经 compileScript.bindings 告知编译器，否则按 _ctx 查找 → undefined）
      const sc = compileScript(r.descriptor, { id: r.id })
      const tr = compileTemplate({
        source: r.descriptor.template.content,
        filename: r.file,
        id: r.id,
        isProd: true,
        compilerOptions: {
          mode: 'module',
          bindingMetadata: sc.bindings,
          // 血训：isProd 编译把 <Transition> 编译为 'vue' 的内置直连导入
          // （_Transition），绕过 app.component('Transition', NoopTransition)
          // 注册表 → DOM Transition 在自定义渲染器元素上跑 classList 动画 crash。
          // isBuiltInComponent 恒 false = Transition 走 resolveComponent →
          // entries/ui.js 注册的 NoopTransition（v-if 语义保留、动画类名忽略，
          // 控件层第一批不实现动画）。
          isBuiltInComponent: () => false,
        },
      })
      if (tr.errors.length) {
        return { errors: tr.errors.map((e) => ({ text: String(e.message || e) })) }
      }
      return { contents: tr.code, loader: 'js', resolveDir: path.dirname(r.file) }
    })

    // 主模块：粘合 script default + template render（vite 官方同构）
    build.onLoad({ filter: /\.vue$/ }, (args) => {
      const r = parseSfc(args.path, args.resolveDir)
      if (r.errors) return { errors: r.errors }
      const rel = './' + path.basename(r.file)
      const glue = [
        `import script from ${JSON.stringify(rel + '?vue&type=script')}`,
        `import { render } from ${JSON.stringify(rel + '?vue&type=template')}`,
        `script.render = render`,
        `script.__file = ${JSON.stringify(path.basename(r.file))}`,
        `export default script`,
      ].join('\n')
      return { contents: glue, loader: 'js', resolveDir: path.dirname(r.file) }
    })
  },
}

const buildOnce = (entry, outfile, label, extraPlugins) =>
  esbuild
    .build({
      entryPoints: [entry],
      bundle: true,
      outfile,
      format: 'cjs',
      platform: 'neutral',
      // exports 字段优先于 mainFields（vue 3.5 有 exports 映射）——conditions 加
      // 'require' 强制 CJS 分支（index.js → dist/vue.cjs.js 自包含生产版，feature
      // flags 已烘焙），避免 esm-bundler 版在无 define 注入时行为退化
      conditions: ['require', 'default'],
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
      nodePaths: [path.join(UI_ROOT, 'node_modules')],
      plugins: [...(extraPlugins || []), vueSfcPlugin],
      logLevel: 'info',
    })
    .then(() => {
      // 首部戳 buildId（esbuild minify 会吞注释，故在产物落盘后再拼）
      const body = fs.readFileSync(outfile, 'utf8')
      fs.writeFileSync(outfile, `/*! crabpad-build-id: ${BUILD_ID} */\n${body}`)
      const kb = (fs.statSync(outfile).size / 1024).toFixed(1)
      console.log(`${label} 就绪：${kb} KB → ${outfile}`)
    })
    .catch((err) => {
      console.error(`${label} 编译失败：`, err)
      process.exit(1)
    })

/**
 * R1-D 血训：真实模板含 TypeScript 语法（`as` 断言、非空 `!`），模板产物必须走
 * ts loader——用 build-ui 默认的 js loader 会报 "Unexpected !"。本插件覆盖
 * vue-template namespace 的 loader 为 ts（与主 vueSfcPlugin 同 namespace，
 * 后注册者优先）。
 */
const templateTsPlugin = {
  name: 'vue-template-ts',
  setup(build) {
    build.onLoad({ filter: /.*/, namespace: 'vue-template' }, (args) => {
      const file = args.path.split('?')[0]
      const source = fs.readFileSync(file, 'utf8')
      const { descriptor } = parse(source, { filename: file })
      if (!descriptor.template) {
        return { contents: 'export function render() { return null }', loader: 'ts', resolveDir: path.dirname(file) }
      }
      const id = hash(file)
      const sc = compileScript(descriptor, { id })
      const tr = compileTemplate({
        source: descriptor.template.content,
        filename: file,
        id,
        isProd: true,
        compilerOptions: { mode: 'module', bindingMetadata: sc.bindings, isBuiltInComponent: () => false },
      })
      if (tr.errors.length) return { errors: tr.errors.map((e) => ({ text: String(e.message || e) })) }
      return { contents: tr.code, loader: 'ts', resolveDir: path.dirname(file) }
    })
  },
}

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
      path.join(ROOT, 'crabpad.js'),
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
    // 供 package-app.ps1 填 assets.manifest.json 的 buildId（单一来源）
    fs.writeFileSync(path.join(BUNDLE_DIR, 'build-id.txt'), `${BUILD_ID}\n`)
    console.log(`build-id.txt: ${BUILD_ID}`)
  })
