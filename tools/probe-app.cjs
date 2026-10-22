// R1-D 判据探针：真实 App.vue（整壳：窗控/菜单/标签/查找/预览/状态栏/全部弹窗）
// 能否在 QuickJS 装载并 mount？
//
// 动机：R1-C 手写的 chrome-entry 只拼了三带，而 App.vue 是**老架构真正的壳**——
// 它含 onHostMessage 全量接线（fileOpened/sessionRestore/settingsLoaded/…）、
// 两段式 ready、快捷键分发、插件装载。若能直接用它，就不必重建这一层。
//
// 唯一障碍是 EditorHost（Monaco 深耦合）与 PreviewPane。本探针测两者可否 stub。
// 运行：node tools/probe-app.cjs

const path = require('path')
const fs = require('fs')
const UI = 'D:/cache/code_agent/workspace/te/ui'
const esbuild = require(path.join(UI, 'node_modules', 'esbuild'))

console.log('== 真实 App.vue 装载可行性 ==\n')

// 被替换的两个 Monaco 深耦合组件（其余零改动）
const stubs = {
  'EditorHost.vue': `<template><div class="editor-host-stub"></div></template>
<script setup lang="ts">
import { onMounted } from 'vue'
const emit = defineEmits<{ ready: [] }>()
onMounted(() => emit('ready'))
</script>`,
  'PreviewPane.vue': `<template><div class="preview-stub"></div></template>
<script setup lang="ts"></script>`,
}

const appStubPlugin = {
  name: 'app-stub',
  setup(build) {
    // 把两个 Monaco 深耦合组件指向桩（其余组件真实）
    build.onResolve({ filter: /\.\/(EditorHost|PreviewPane)\.vue$/ }, (args) => ({
      path: path.join(UI, 'src/components', args.path.slice(2)),
      namespace: 'app-stub',
    }))
    build.onLoad({ filter: /.*/, namespace: 'app-stub' }, (args) => {
      const name = path.basename(args.path)
      return { contents: stubs[name], loader: 'vue', resolveDir: path.dirname(args.path) }
    })
  },
}

const { parse, compileScript, compileTemplate } = require(path.join(UI, 'node_modules', '@vue', 'compiler-sfc'))
function hash(s) {
  let h = 5381
  for (let i = 0; i < s.length; i++) h = ((h << 5) + h + s.charCodeAt(i)) >>> 0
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
      return { file, descriptor, id: hash(file), source }
    }
    build.onLoad({ filter: /\.vue\?.*$/, namespace: 'vue-script' }, (args) => {
      const r = parseSfc(args.path, args.resolveDir)
      if (r.errors) return { errors: r.errors }
      if (!r.descriptor.script && !r.descriptor.scriptSetup) {
        return { contents: 'export default {}', loader: 'js', resolveDir: path.dirname(r.file) }
      }
      return { contents: compileScript(r.descriptor, { id: r.id }).content, loader: 'ts', resolveDir: path.dirname(r.file) }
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
      // 真实模板里有 TS 语法（`as` 断言、非空 `!`）——须 ts loader
      return { contents: tr.code, loader: 'ts', resolveDir: path.dirname(r.file) }
    })
    build.onLoad({ filter: /\.vue$/ }, (args) => {
      const r = parseSfc(args.path, args.resolveDir)
      if (r.errors) return { errors: r.errors }
      // 桩组件走 loader:'vue' 不经 glue 路径（已在上游 namespace 命中）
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

// vue loader 插件（桩组件用 <template> 原生 loader 会失败——改为直接把桩编译掉）
const stubCompilePlugin = {
  name: 'stub-compile',
  setup(build) {
    build.onLoad({ filter: /.*/, namespace: 'app-stub' }, (args) => {
      const name = path.basename(args.path)
      const src = stubs[name]
      const { descriptor } = parse(src, { filename: args.path })
      const id = hash(args.path)
      const sc = descriptor.scriptSetup ? compileScript(descriptor, { id }) : null
      const tr = compileTemplate({
        source: descriptor.template.content,
        filename: args.path,
        id,
        isProd: true,
        compilerOptions: { mode: 'module', bindingMetadata: sc ? sc.bindings : undefined, isBuiltInComponent: () => false },
      })
      const scriptCode = sc ? sc.content.replace(/export default/, 'const _m =') : 'const _m = {}'
      return {
        contents: `${scriptCode}\n${tr.code}\nexport default _m\n_m.render = render`,
        loader: 'ts',
        resolveDir: path.dirname(args.path),
      }
    })
  },
}

async function main() {
  try {
    const r = await esbuild.build({
      entryPoints: [path.join(UI, 'src/App.vue')],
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
      plugins: [appStubPlugin, stubCompilePlugin, vueSfcPlugin],
    })
    const kb = (r.outputFiles[0].contents.length / 1024).toFixed(1)
    console.log(`  OK   App.vue 打包成功 ${kb}KB`)
  } catch (e) {
    const msgs = (e.errors || [])
      .map((x) => `${x.text}${x.location ? ' @ ' + x.location.file + ':' + x.location.line : ''}`)
      .join('\n       ')
    console.log(`  FAIL\n       ${msgs.slice(0, 2500)}`)
  }
}
main().catch((e) => {
  console.log('探针异常: ' + (e && e.stack ? e.stack.split('\n').slice(0, 6).join('\n') : e))
  process.exit(1)
})
