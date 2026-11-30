const { testTempRoot } = require('../helpers/project-temp.cjs')
const test=require('node:test')
const assert=require('node:assert/strict')
const fs=require('node:fs')
const path=require('node:path')
const {spawnSync}=require('node:child_process')
const {withResourceLockSync}=require('../../testing/resource-lock.cjs')
const {createScaffold}=require('../../export/create-scaffold.cjs')
const root=path.resolve(__dirname,'../../../..')

test('fresh starter authors use the tested Input Radio Slider Modal and Select exports without Rust or product imports',t=>{
  const parent=fs.mkdtempSync(path.join(testTempRoot(root), 'starter-controls-'))
  const project=path.join(parent,'作者 controls')
  createScaffold(project)
  fs.writeFileSync(path.join(project,'src/App.vue'),`<script setup>
import {ref} from 'vue'
import {AppConfigProvider,AppInput,AppRadio,AppRadioGroup,AppSlider,AppModal,AppSelect} from 'crabpad-ui'
const text=ref('Author input'),value=ref(50),radio=ref('one'),select=ref('one'),show=ref(true)
</script>
<template><AppConfigProvider abstract><main class="page">
<AppInput v-model:value="text"/><AppRadioGroup v-model:value="radio"><AppRadio value="one">One</AppRadio><AppRadio value="two">Two</AppRadio></AppRadioGroup>
<AppSlider v-model:value="value"/><AppSelect v-model:value="select" :options="[{label:'One',value:'one'},{label:'Two',value:'two'}]"/>
<AppModal v-model:show="show" preset="card" title="Author modal"><button tabindex="0">Author focus</button></AppModal>
</main></AppConfigProvider></template><style scoped>.page{display:flex;flex-direction:column;gap:16px;padding:24px;width:420px}</style>`)
  const build=spawnSync(process.execPath,[path.join(project,'native/cli.cjs'),'build'],{cwd:parent,encoding:'utf8',timeout:180000,
    env:{...process.env,CRABPAD_NODE_MODULES:path.join(root,'ui/node_modules')}})
  fs.writeFileSync(path.join(parent,'build.log'),`${build.stdout||''}${build.stderr||''}`)
  assert.ifError(build.error)
  assert.equal(build.status,0,build.stderr||build.stdout)
  const generation=fs.readFileSync(path.join(project,'target/current.txt'),'utf8').trim()
  const directory=path.join(project,'target/build',generation)
  const png=path.join(parent,'author.png')
  const run=withResourceLockSync('gpu-renderer',()=>spawnSync(path.join(project,'native/crabpad-native.exe'),['--root',directory,'--shot',png],{cwd:parent,encoding:'utf8',timeout:120000}))
  fs.writeFileSync(path.join(parent,'run.log'),`${run.stdout||''}${run.stderr||''}`)
  assert.ifError(run.error)
  assert.equal(run.status,0,run.stderr||run.stdout)
  assert.ok(fs.statSync(png).size>1000)
  assert.equal(JSON.parse(fs.readFileSync(path.join(directory,'assets.manifest.json'),'utf8')).styleAbi,2)
  t.diagnostic(`Starter tested controls evidence=${parent}`)
})
