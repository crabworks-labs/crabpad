'use strict'
// 日志视图与产品预览测试共用：按真实应用入口（ui/src/main.ts）打一份单入口 CJS bundle，
// 再在测试的隔离上下文里执行。SDK 是同级独立仓库，路径优先取 CRABPAD_SDK_DIR。
const fs = require('node:fs')
const path = require('node:path')

const root = path.resolve(__dirname, '..', '..', '..')
const sdkRoot = process.env.CRABPAD_SDK_DIR ? path.resolve(process.env.CRABPAD_SDK_DIR) : path.resolve(root, '..', 'crabpad-sdk')
const plugins = require(path.join(sdkRoot, 'tests', 'helpers', 'native-ui-compiler.cjs'))

function alias() {
  return {
    vue: plugins.NATIVE_VUE,
    '@css-render/vue3-ssr': plugins.CSSR_NATIVE,
    'crabpad-ui': path.join(sdkRoot, 'vue-native', 'components', 'native', 'index.ts'),
    'crabpad-sdk/runtime': path.join(sdkRoot, 'vue-native', 'runtime', 'starter-runtime.js'),
    'crabpad-sdk/window': path.join(sdkRoot, 'vue-native', 'runtime', 'window-api.js'),
    'crabpad-sdk/shell': path.join(sdkRoot, 'vue-native', 'components', 'index.js'),
    'crabpad-sdk/host': path.join(sdkRoot, 'vue-native', 'runtime', 'host-api.js'),
  }
}

async function buildProductBundle() {
  const { build } = require('esbuild')
  const contents = [
    "import './ui/src/main.ts'",
    "export { useDocuments } from './ui/src/stores/documents'",
    "export { useUi } from './ui/src/stores/ui'",
    "export { useSettings } from './ui/src/stores/settings'",
  ].join(';\n')
  const { outputFiles: [bundle] } = await build({
    absWorkingDir: root,
    stdin: { resolveDir: root, contents },
    bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020', minify: true,
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    nodePaths: [path.join(root, 'ui', 'node_modules')],
    alias: alias(),
    define: {
      'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true',
      __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false',
    },
    plugins: [plugins.naiveEsmPlugin, plugins.nativeVuePlugin, plugins.templateTsPlugin, plugins.vueSfcPlugin],
  })
  return bundle.text
}

async function buildLogViewBundle() {
  return buildProductBundle()
}

module.exports = { buildLogViewBundle, buildProductBundle, sdkRoot }

// Rust 日志视图测试通过子进程调用：node ui/tests/helpers/log-view-bundle.cjs <app.cjs 输出路径>。
if (require.main === module) {
  const output = process.argv[2]
  const tmp = process.env.CRABPAD_TEST_TMP
  if (!output || !path.isAbsolute(output) || !tmp || path.relative(tmp, output).startsWith('..') || path.isAbsolute(path.relative(tmp, output))) {
    throw new Error('Log view fixture output must stay inside CRABPAD_TEST_TMP')
  }
  buildLogViewBundle().then(bundle => fs.writeFileSync(output, bundle, { flag: 'wx' })).catch(error => {
    console.error(error.stack || error)
    process.exitCode = 1
  })
}
