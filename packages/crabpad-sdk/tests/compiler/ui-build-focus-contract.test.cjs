const test=require('node:test')
const assert=require('node:assert/strict')
const fs=require('node:fs')
const path=require('node:path')
const esbuild=require('../../../../ui/node_modules/esbuild')
const plugins=require('../helpers/native-ui-compiler.cjs')
const root=path.resolve(__dirname,'../../../..')
const sourceFile=path.join(root,'ui/node_modules/vueuc/es/focus-trap/src/utils.js')
const anchor='    return document.activeElement === element;'

for(const mode of ['missing','duplicate'])test(`native FocusTrap acknowledgement rejects a ${mode} upstream anchor`,async()=>{
  const source=fs.readFileSync(sourceFile,'utf8')
  assert.equal(source.split(anchor).length-1,1)
  const altered=mode==='missing'?source.replace(anchor,'    return false;'):source.replace(anchor,anchor+'\n'+anchor)
  await assert.rejects(esbuild.build({
    absWorkingDir:root,stdin:{resolveDir:root,contents:'import { focusFirstDescendant } from "./ui/node_modules/vueuc/es/focus-trap/src/utils.js"; export { focusFirstDescendant }'},
    bundle:true,write:false,format:'cjs',platform:'neutral',conditions:['require','default'],mainFields:['module','main'],
    alias:{vue:plugins.NATIVE_VUE},nodePaths:[path.join(root,'ui/node_modules')],logLevel:'silent',
    plugins:[plugins.createNativeVuePlugin({readSource:file=>file===sourceFile?altered:fs.readFileSync(file,'utf8')})],
  }),/native focus acknowledgement anchor mismatch/)
})
