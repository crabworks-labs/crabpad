const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const esbuild = require('../../../../ui/node_modules/esbuild')
const plugins = require('../helpers/native-ui-compiler.cjs')
const root = path.resolve(__dirname, '../../../..')
const sourceFile = path.join(root, 'ui/node_modules/vueuc/es/binder/src/Follower.js')
const anchor = '        const isMountedRef = useIsMounted();'

for (const mode of ['missing', 'duplicate']) {
  test(`native Follower geometry rejects a ${mode} upstream anchor in a real build`, async () => {
    const source = fs.readFileSync(sourceFile, 'utf8')
    assert.equal(source.split(anchor).length - 1, 1)
    const altered = mode === 'missing'
      ? source.replace(anchor, '        const isMountedRef = ref(false);')
      : source.replace(anchor, anchor + '\n' + anchor)
    await assert.rejects(esbuild.build({
      absWorkingDir: root,
      stdin: { resolveDir: root, contents: 'export { default as Follower } from "./ui/node_modules/vueuc/es/binder/src/Follower.js"' },
      bundle: true, write: false, format: 'cjs', platform: 'neutral',
      conditions: ['require', 'default'], mainFields: ['module', 'main'],
      alias: { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE },
      nodePaths: [path.join(root, 'ui/node_modules')], logLevel: 'silent',
      plugins: [plugins.createNativeVuePlugin({
        readSource: file => file === sourceFile ? altered : fs.readFileSync(file, 'utf8'),
      })],
    }), /native follower geometry anchor mismatch/)
  })
}
