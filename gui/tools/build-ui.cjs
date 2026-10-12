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

const buildOnce = (entry, outfile, label) =>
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
      plugins: [vueSfcPlugin],
      logLevel: 'info',
    })
    .then(() => {
      const kb = (fs.statSync(outfile).size / 1024).toFixed(1)
      console.log(`${label} 就绪：${kb} KB → ${outfile}`)
    })
    .catch((err) => {
      console.error(`${label} 编译失败：`, err)
      process.exit(1)
    })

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
