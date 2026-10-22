// R1-B 判据探针：真实 documents.ts 能否在 QuickJS 宿主装载？
// 目的：确认「真实 stores 进 bundle」是否可行，还是必须走「宿主内核 + 前端投影」。
// 运行：node tools/probe-stores.cjs

const path = require('path')
const fs = require('fs')

const UI = 'D:/cache/code_agent/workspace/te/ui'
const esbuild = require(path.join(UI, 'node_modules', 'esbuild'))

const targets = [
  ['documents', path.join(UI, 'src/stores/documents.ts')],
  ['settings', path.join(UI, 'src/stores/settings.ts')],
  ['ui', path.join(UI, 'src/stores/ui.ts')],
  ['tabScroll', path.join(UI, 'src/stores/tabScroll.ts')],
]

console.log('== 真实 store 装载可行性探针 ==')

for (const [name, entry] of targets) {
  try {
    const r = esbuild.buildSync({
      entryPoints: [entry],
      bundle: true,
      write: false,
      format: 'cjs',
      platform: 'neutral',
      external: ['monaco-editor'],
      logLevel: 'silent',
      // 前端裸模块（vite 解析）——探针只看能否 bundle 成功
      nodePaths: [path.join(UI, 'node_modules')],
    })
    const bytes = r.outputFiles?.[0]?.contents?.length ?? 0
    console.log(`  OK    ${name}  bundle=${(bytes / 1024).toFixed(1)}KB`)
  } catch (e) {
    const msgs = (e.errors || []).map((x) => x.text).join(' | ')
    console.log(`  FAIL  ${name}  ${msgs.slice(0, 200)}`)
  }
}

// 关键判据：documents.ts 的运行期依赖里有没有浏览器专有 API
const docSrc = fs.readFileSync(path.join(UI, 'src/stores/documents.ts'), 'utf8')
const browserApis = ['document.', 'window.', 'localStorage', 'new Worker', 'URL.createObjectURL', 'fetch(']
const monacoApis = ['pushEditOperations', 'getLineChanges', 'onDidChangeContent', 'deltaDecorations', 'setValue', 'createModel', 'monaco']
console.log('\n-- documents.ts 浏览器 API 依赖 --')
for (const api of browserApis) {
  const n = docSrc.split(api).length - 1
  console.log(`  ${n > 0 ? 'YES' : 'no '}  ${api}  x${n}`)
}
console.log('\n-- documents.ts Monaco API 依赖 --')
for (const api of monacoApis) {
  const re = new RegExp(api.replace('.', '\\.'), 'g')
  const n = (docSrc.match(re) || []).length
  console.log(`  ${n > 0 ? 'YES' : 'no '}  ${api}  x${n}`)
}
