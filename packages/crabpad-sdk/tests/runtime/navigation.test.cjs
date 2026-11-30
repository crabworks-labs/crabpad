const { testTempRoot } = require('../helpers/project-temp.cjs')
const test=require('node:test')
const assert=require('node:assert/strict')
const fs=require('node:fs')
const path=require('node:path')
const {spawnSync}=require('node:child_process')
const {cargoTestTarget}=require('../helpers/cargo-target.cjs')
const esbuild=require('../../../../ui/node_modules/esbuild')
const plugins=require('../helpers/native-ui-compiler.cjs')
const { runGpuSync } = require('../helpers/gpu-process.cjs')
const root=path.resolve(__dirname,'../../../..')

test('real Select and Dropdown author keyboard navigation reaches native focus, submenu and GPU across themes and DPI',async t=>{
  const tmp=testTempRoot(root)
  fs.mkdirSync(tmp,{recursive:true})
  const out=fs.mkdtempSync(path.join(tmp,'navigation-e2e-'))
  t.diagnostic(`Navigation native evidence=${out}`)
  const result=await esbuild.build({
    absWorkingDir:root,stdin:{resolveDir:root,contents:`
      import {mountNative} from './packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
      import Component from './packages/crabpad-sdk/tests/fixtures/navigation.vue'
      mountNative(Component)
    `},outfile:path.join(out,'navigation.cjs'),bundle:true,format:'cjs',platform:'neutral',target:'es2020',
    conditions:['require','default'],mainFields:['module','main'],minify:true,metafile:true,
    define:{'process.env.NODE_ENV':'"production"',__VUE_OPTIONS_API__:'true',__VUE_PROD_DEVTOOLS__:'false',__VUE_PROD_HYDRATION_MISMATCH_DETAILS__:'false'},
    alias:{vue:plugins.NATIVE_VUE,'@css-render/vue3-ssr':plugins.CSSR_NATIVE},nodePaths:[path.join(root,'ui/node_modules')],
    plugins:[plugins.nativeVuePlugin,plugins.naiveEsmPlugin,plugins.createVueSfcPlugin()],logLevel:'silent',
  })
  assert.equal(Object.keys(result.metafile.inputs).some(file=>/@vue[\\/]runtime-dom|editor-shim|stores[\\/]documents/.test(file)),false)
  fs.writeFileSync(path.join(out,'metafile.json'),JSON.stringify(result.metafile,null,2))
  const source=path.join(root,'packages/crabpad-sdk/tests/fixtures/navigation.vue')
  const css=plugins.loadSfcStyle(source,fs.readFileSync(source,'utf8'),0)
  assert.equal(css.errors,undefined)
  fs.writeFileSync(path.join(out,'author.css'),css.contents)
  const target=cargoTestTarget('runtime')
  const env={...process.env,CARGO_TARGET_DIR:target,TEMP:tmp,TMP:tmp}
  for(const [name,args] of [
    ['stylec-build',['build','--offline','--locked','--release','-p','crabpad-stylec']],
    ['example-build',['build','--offline','--locked','--release','-p','crabpad-runtime','--example','navigation']],
  ]){
    const build=spawnSync('cargo',args,{cwd:root,env,encoding:'utf8',timeout:600000})
    fs.writeFileSync(path.join(out,name+'.log'),`${build.stdout||''}${build.stderr||''}`)
    assert.ifError(build.error)
    assert.equal(build.status,0,build.stderr||build.stdout)
  }
  const extension=process.platform==='win32'?'.exe':''
  const compiled=spawnSync(path.join(target,'release','crabpad-stylec'+extension),[path.join(out,'author.css'),path.join(out,'author.tbl')],{cwd:root,env,encoding:'utf8',timeout:30000})
  fs.writeFileSync(path.join(out,'stylec.log'),`${compiled.stdout||''}${compiled.stderr||''}`)
  assert.ifError(compiled.error)
  assert.equal(compiled.status,0,compiled.stderr||compiled.stdout)
  const exe=path.join(target,'release/examples','navigation'+extension)
  const run=runGpuSync(exe,[path.basename(out)],{cwd:root,env,encoding:'utf8',timeout:300000,maxBuffer:16*1024*1024})
  fs.writeFileSync(path.join(out,'run.log'),`${run.stdout||''}${run.stderr||''}`)
  assert.ifError(run.error)
  assert.equal(run.status,0,run.stderr||run.stdout)
  const rows=Array.from({length:6},(_,index)=>`navigation-native: PASS case=${index} dark=${index>=3} dpi=${[1,1.5,2][index%3]} select/disabled/menu/submenu/keys/GPU/cleanup`)
  rows.push('navigation-native: PASS cases=6')
  assert.deepEqual(run.stdout.split(/\r?\n/).filter(line=>line.startsWith('navigation-native:')),rows)
  assert.deepEqual(fs.readdirSync(out).filter(name=>/^media-.*\.png$/.test(name)).sort(),Array.from({length:36},(_,index)=>`media-${Math.floor(index/6)}-${index%6}.png`).sort())
  const negative=fs.mkdtempSync(path.join(tmp,'navigation-e2e-'))
  for(const file of ['navigation.cjs','author.tbl'])fs.copyFileSync(path.join(out,file),path.join(negative,file),fs.constants.COPYFILE_EXCL)
  const rejected=runGpuSync(exe,[path.basename(negative),'--without-keyboard'],{cwd:root,env,encoding:'utf8',timeout:120000,maxBuffer:4*1024*1024})
  fs.writeFileSync(path.join(negative,'run.log'),`${rejected.stdout||''}${rejected.stderr||''}`)
  assert.ifError(rejected.error)
  assert.notEqual(rejected.status,0,'disabling real keyboard handlers must invalidate navigation')
  assert.match(rejected.stderr,/navigation original select options rendered/)
  t.diagnostic(`Navigation negative=${negative}`)
  for(const token of ['../escape',path.join(tmp,'absolute'),'navigation-e2e-../outside']){
    const invalid=spawnSync(exe,[token],{cwd:root,env,encoding:'utf8',timeout:30000})
    assert.ifError(invalid.error)
    assert.notEqual(invalid.status,0)
    assert.match(invalid.stderr,/directory identifier, not a path/)
  }
})
