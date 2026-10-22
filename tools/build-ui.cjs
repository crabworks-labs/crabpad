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

const OUT = path.join(__dirname, '..', 'ui-bundle.cjs')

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
          // ui-entry.js 注册的 NoopTransition（v-if 语义保留、动画类名忽略，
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
 * R1-D：EditorHost / PreviewPane 替换为桩（Monaco 深耦合，且新架构下编辑视口与
 * 预览由 Rust 绘制）。桩源码在 stubs/——**不改 ui/src/****（前端零改动红线）。
 *
 * 必须替换的原因：两者都直接依赖 Monaco/DOM（EditorHost 建 IStandaloneCodeEditor、
 * PreviewPane 用 v-html + IntersectionObserver），QuickJS 无 DOM。
 * 桩保留接口契约（EditorHost 仍 emit('ready')，否则 App.vue 三段门控永久卡死）。
 */
const stubPlugin = {
  name: 'crabpad-stubs',
  setup(build) {
    const stubs = {
      'EditorHost.vue': path.join(__dirname, '..', 'stubs', 'EditorHost.vue'),
      'PreviewPane.vue': path.join(__dirname, '..', 'stubs', 'PreviewPane.vue'),
    }
    build.onResolve({ filter: /\.\/(EditorHost|PreviewPane)\.vue$/ }, (args) => {
      const name = args.path.slice(2)
      if (!stubs[name]) return null
      return { path: stubs[name], namespace: 'crabpad-stub' }
    })
    build.onLoad({ filter: /.*/, namespace: 'crabpad-stub' }, (args) => {
      const source = fs.readFileSync(args.path, 'utf8')
      const { descriptor, errors } = parse(source, { filename: args.path })
      if (errors.length) return { errors: errors.map((e) => ({ text: String(e.message || e) })) }
      const id = hash(args.path)
      let scriptCode = 'const _stub = {}'
      let bindings
      if (descriptor.script || descriptor.scriptSetup) {
        const sc = compileScript(descriptor, { id })
        scriptCode = sc.content.replace(/export default/, 'const _stub =')
        bindings = sc.bindings
      }
      if (!descriptor.template) {
        return { contents: `${scriptCode}\nexport default _stub`, loader: 'ts', resolveDir: path.dirname(args.path) }
      }
      const tr = compileTemplate({
        source: descriptor.template.content,
        filename: args.path,
        id,
        isProd: true,
        compilerOptions: { mode: 'module', bindingMetadata: bindings, isBuiltInComponent: () => false },
      })
      if (tr.errors.length) return { errors: tr.errors.map((e) => ({ text: String(e.message || e) })) }
      return {
        contents: `${scriptCode}\n${tr.code}\n_stub.render = render\nexport default _stub`,
        loader: 'ts',
        resolveDir: path.dirname(args.path),
      }
    })
  },
}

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

// ui-entry = 组件适配工装；app-entry = App 骨架（chrome + overlay 层）
// chrome-entry = R1 真实 chrome（真实 MenuBar/TabBar/StatusBar + 真 stores + monaco shim）
buildOnce(path.join(__dirname, '..', 'ui-entry.js'), OUT, 'ui-bundle.cjs')
  .then(() =>
    buildOnce(
      path.join(__dirname, '..', 'app-entry.js'),
      path.join(__dirname, '..', 'app-bundle.cjs'),
      'app-bundle.cjs'
    )
  )
  .then(() =>
    buildOnce(
      path.join(__dirname, '..', 'chrome-entry.js'),
      path.join(__dirname, '..', 'chrome-bundle.cjs'),
      'chrome-bundle.cjs'
    )
  )
  .then(() =>
    buildOnce(
      path.join(__dirname, '..', 'app-full-entry.js'),
      path.join(__dirname, '..', 'app-full-bundle.cjs'),
      'app-full-bundle.cjs',
      [stubPlugin, templateTsPlugin]
    )
  )
  .then(() => {
    // 供 package-app.ps1 填 assets.manifest.json 的 buildId（单一来源）
    fs.writeFileSync(path.join(__dirname, '..', 'build-id.txt'), `${BUILD_ID}\n`)
    console.log(`build-id.txt: ${BUILD_ID}`)
  })
