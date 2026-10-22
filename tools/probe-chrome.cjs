// R1-C 判据探针：真实 MenuBar + TabBar + StatusBar 三件套能否一起打包？
// 复用 build-ui.cjs 已验证的 vueSfcPlugin（namespace 分流 + vite 同构 glue），
// 不重复实现 SFC 编译链。
// 运行：node tools/probe-chrome.cjs

const path = require('path')
const fs = require('fs')
const UI = 'D:/cache/code_agent/workspace/te/ui'
const esbuild = require(path.join(UI, 'node_modules', 'esbuild'))

const COMPONENTS = ['MenuBar.vue', 'TabBar.vue', 'StatusBar.vue']
const files = COMPONENTS.map((c) => path.join(UI, 'src/components', c).replace(/\\/g, '/'))

// 入口：引用三个真实组件（export 防 tree-shake）
const entry = `
import MenuBar from '${files[0]}'
import TabBar from '${files[1]}'
import StatusBar from '${files[2]}'
export const chrome = { MenuBar, TabBar, StatusBar }
`

// —— 复用 build-ui.cjs 的 SFC 链（同构实现，避免探针与生产链漂移）——
const { parse, compileScript, compileTemplate } = require(path.join(UI, 'node_modules', '@vue', 'compiler-sfc'))
function hash(str) {
  let h = 5381
  for (let i = 0; i < str.length; i++) h = ((h << 5) + h + str.charCodeAt(i)) >>> 0
  return 'x' + h.toString(36)
}
const vueSfcPlugin = {
  name: 'vue-sfc',
  setup(build) {
    build.onResolve({ filter: /\.vue\?vue&type=(script|template)$/ }, (args) => ({
      path: path.resolve(args.resolveDir, args.path),
      namespace: args.path.includes('type=script') ? 'vue-script' : 'vue-template',
    }))
    const parseSfc = (p, resolveDir) => {
      const rel = p.split('?')[0]
      const file = path.isAbsolute(rel) ? rel : path.resolve(resolveDir || '.', rel)
      const source = fs.readFileSync(file, 'utf8')
      const { descriptor, errors } = parse(source, { filename: file })
      if (errors.length) return { errors: errors.map((e) => ({ text: String(e.message || e) })) }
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
        return { contents: 'export function render() { return null }', loader: 'js', resolveDir: path.dirname(r.file) }
      }
      const sc = compileScript(r.descriptor, { id: r.id })
      const tr = compileTemplate({
        source: r.descriptor.template.content,
        filename: r.file,
        id: r.id,
        isProd: true,
        compilerOptions: { mode: 'module', bindingMetadata: sc.bindings, isBuiltInComponent: () => false },
      })
      if (tr.errors.length) return { errors: tr.errors.map((e) => ({ text: String(e.message || e) })) }
      return { contents: tr.code, loader: 'js', resolveDir: path.dirname(r.file) }
    })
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

async function main() {
  console.log('== 真实 chrome 三件套打包 ==\n')
  try {
    const r = await esbuild.build({
      stdin: { contents: entry, resolveDir: __dirname, loader: 'ts' },
      bundle: true,
      write: false,
      format: 'cjs',
      platform: 'neutral',
      conditions: ['require', 'default'],
      define: {
        'process.env.NODE_ENV': '"production"',
        __VUE_OPTIONS_API__: 'true',
        __VUE_PROD_DEVTOOLS__: 'false',
        __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false',
      },
      target: 'es2020',
      logLevel: 'silent',
      nodePaths: [path.join(UI, 'node_modules')],
      plugins: [vueSfcPlugin],
    })
    const kb = (r.outputFiles[0].contents.length / 1024).toFixed(1)
    console.log(`  OK  三件套打包成功 ${kb}KB`)
  } catch (e) {
    const msgs = (e.errors || [])
      .map((x) => `${x.text}${x.location ? ' @ ' + x.location.file + ':' + x.location.line : ''}`)
      .join('\n       ')
    console.log(`  FAIL\n       ${msgs.slice(0, 3000)}`)
  }

  // —— 依赖面：真实组件用到的浏览器 API ——
  console.log('\n== 三件套依赖的浏览器 API（shim 覆盖清单）==')
  const all = COMPONENTS.map((c) => fs.readFileSync(path.join(UI, 'src/components', c), 'utf8')).join('\n')
  const pats = ['document.', 'window.', 'localStorage', 'navigator.', 'addEventListener', 'getBoundingClientRect', 'setTimeout', 'setInterval', 'requestAnimationFrame', 'clipboard', 'scrollTo', 'scrollLeft', 'ResizeObserver', 'matchMedia', 'fetch(']
  for (const p of pats) {
    const n = all.split(p).length - 1
    if (n > 0) console.log(`  ${p.padEnd(24)} x${n}`)
  }

  // —— 间接依赖的 store 模块（决定还需哪些 shim）——
  console.log('\n== 三件套间接引入的 store / 模块 ==')
  const seen = new Set()
  for (const c of COMPONENTS) {
    const src = fs.readFileSync(path.join(UI, 'src/components', c), 'utf8')
    for (const m of src.matchAll(/from '([^']+)'/g)) {
      const dep = m[1]
      if (dep.startsWith('.')) seen.add(dep.replace('/index', ''))
    }
  }
  ;[...seen].sort().forEach((d) => console.log(`  ${d}`))
}
main().catch((e) => {
  console.log('探针异常: ' + (e && e.stack ? e.stack.split('\n').slice(0, 6).join('\n') : e))
  process.exit(1)
})
