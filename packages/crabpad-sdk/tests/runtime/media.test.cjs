const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { cargoTestTarget } = require('../helpers/cargo-target.cjs')
const esbuild = require('../../../../ui/node_modules/esbuild')
const plugins = require('../helpers/native-ui-compiler.cjs')
const { runGpuSync } = require('../helpers/gpu-process.cjs')
const root = path.resolve(__dirname, '../../../..')

test('real author media queries render viewport theme and reduced motion through QuickJS and GPU', async t => {
  const tmp = testTempRoot(root)
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'media-e2e-'))
  t.diagnostic(`Media native evidence=${out}`)
  const result = await esbuild.build({
    absWorkingDir: root,
    stdin: { resolveDir: root, contents: `
      import { mountNative } from './packages/crabpad-sdk/vue-native/runtime/starter-runtime.js'
      import Component from './packages/crabpad-sdk/tests/fixtures/media.vue'
      mountNative(Component)
    ` },
    outfile: path.join(out, 'media.cjs'), bundle:true, format:'cjs', platform:'neutral', target:'es2020',
    conditions:['require','default'], mainFields:['module','main'], minify:true, metafile:true,
    define:{ 'process.env.NODE_ENV':'"production"', __VUE_OPTIONS_API__:'true', __VUE_PROD_DEVTOOLS__:'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__:'false' },
    alias:{ vue:plugins.NATIVE_VUE, '@css-render/vue3-ssr':plugins.CSSR_NATIVE },
    nodePaths:[path.join(root,'ui/node_modules')], plugins:[plugins.nativeVuePlugin,plugins.naiveEsmPlugin,plugins.createVueSfcPlugin()], logLevel:'silent',
  })
  assert.equal(Object.keys(result.metafile.inputs).some(file => /@vue[\\/]runtime-dom|editor-shim|stores[\\/]documents/.test(file)), false)
  fs.writeFileSync(path.join(out,'metafile.json'),JSON.stringify(result.metafile,null,2))
  const source = path.join(root,'packages/crabpad-sdk/tests/fixtures/media.vue')
  const css = plugins.loadSfcStyle(source,fs.readFileSync(source,'utf8'),0)
  assert.equal(css.errors,undefined)
  fs.writeFileSync(path.join(out,'author.css'),css.contents)
  const target = cargoTestTarget('runtime')
  const env = { ...process.env,CARGO_TARGET_DIR:target,TEMP:tmp,TMP:tmp }
  for (const [name,args] of [
    ['stylec-build',['build','--offline','--locked','--release','-p','crabpad-stylec']],
    ['example-build',['build','--offline','--locked','--release','-p','crabpad-runtime','--example','media']],
  ]) {
    const build = spawnSync('cargo',args,{cwd:root,env,encoding:'utf8',timeout:600000})
    fs.writeFileSync(path.join(out,name+'.log'),`${build.stdout || ''}${build.stderr || ''}`)
    assert.ifError(build.error)
    assert.equal(build.status,0,build.stderr || build.stdout)
  }
  const extension = process.platform === 'win32' ? '.exe' : ''
  const compiled = spawnSync(path.join(target,'release','crabpad-stylec'+extension),[path.join(out,'author.css'),path.join(out,'author.tbl')],{cwd:root,env,encoding:'utf8',timeout:30000})
  fs.writeFileSync(path.join(out,'stylec.log'),`${compiled.stdout || ''}${compiled.stderr || ''}`)
  assert.ifError(compiled.error)
  assert.equal(compiled.status,0,compiled.stderr || compiled.stdout)
  const exe = path.join(target,'release/examples','media'+extension)
  const run = runGpuSync(exe,[path.basename(out)],{cwd:root,env,encoding:'utf8',timeout:300000,maxBuffer:16*1024*1024})
  fs.writeFileSync(path.join(out,'run.log'),`${run.stdout || ''}${run.stderr || ''}`)
  assert.ifError(run.error)
  assert.equal(run.status,0,run.stderr || run.stdout)
  const rows = Array.from({length:24},(_,index) =>
    `media-native: PASS case=${index} dark=${index>=12} reduced=${Math.floor(index/6)%2===1} dpi=${[1,1.5,2][index%3]} width=${Math.floor(index/3)%2 ? 360 : 960} CSS/GPU/DOMRect/timeline/cleanup`)
  rows.push('media-native: PASS cases=24')
  assert.deepEqual(run.stdout.split(/\r?\n/).filter(line=>line.startsWith('media-native:')),rows)
  assert.deepEqual(fs.readdirSync(out).filter(name=>/^media-.*\.png$/.test(name)).sort(),
    Array.from({length:72},(_,index)=>`media-${Math.floor(index/3)}-${index%3}.png`).sort())
  const negative = fs.mkdtempSync(path.join(tmp,'media-e2e-'))
  for (const file of ['media.cjs','author.tbl']) fs.copyFileSync(path.join(out,file),path.join(negative,file),fs.constants.COPYFILE_EXCL)
  const rejected = runGpuSync(exe,[path.basename(negative),'--without-reduced-motion'],{cwd:root,env,encoding:'utf8',timeout:120000,maxBuffer:4*1024*1024})
  fs.writeFileSync(path.join(negative,'run.log'),`${rejected.stdout || ''}${rejected.stderr || ''}`)
  assert.ifError(rejected.error)
  assert.notEqual(rejected.status,0)
  assert.match(rejected.stderr,/media reduced motion or animated width/)
  t.diagnostic(`Media negative=${negative}`)
  for (const token of ['../escape',path.join(tmp,'absolute'),'media-e2e-../outside']) {
    const invalid=spawnSync(exe,[token],{cwd:root,env,encoding:'utf8',timeout:30000})
    assert.ifError(invalid.error)
    assert.notEqual(invalid.status,0)
    assert.match(invalid.stderr,/directory identifier, not a path/)
  }
})
