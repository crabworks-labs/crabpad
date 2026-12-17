'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const root = path.resolve(__dirname, '../../../../..')
const { build } = createRequire(path.join(root, 'ui/package.json'))('esbuild')
const compiler = require('../../helpers/native-ui-compiler.cjs')

async function buildLogViewBundle(exposeStores = false) {
  const contents = `import './crabpad.js';` + (exposeStores ? `
    export { useDocuments } from './ui/src/stores/documents';
    export { useUi } from './ui/src/stores/ui';
    export { useSettings } from './ui/src/stores/settings';` : '')
  const { outputFiles: [bundle] } = await build({
    absWorkingDir: root, stdin: { resolveDir: root, contents },
    bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020', minify: true,
    conditions: ['require', 'default'], mainFields: ['module', 'main'], nodePaths: [path.join(root, 'ui/node_modules')],
    alias: { vue: compiler.NATIVE_VUE, '@css-render/vue3-ssr': compiler.CSSR_NATIVE },
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true',
      __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    plugins: [compiler.naiveEsmPlugin, compiler.nativeVuePlugin, compiler.templateTsPlugin, compiler.vueSfcPlugin],
  })
  return bundle.text
}

module.exports = { buildLogViewBundle }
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
