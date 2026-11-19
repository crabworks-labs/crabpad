const fs=require('node:fs')
const path=require('node:path')
const assert=require('node:assert/strict')
const {createScaffold}=require('../create-scaffold.cjs')
const {measure}=require('../measure-scaffold.cjs')
const root=path.resolve(__dirname,'../..')

async function run(){
  const parent=fs.mkdtempSync(path.join(root,'target/tmp/starter-measured-'))
  const project=path.join(parent,'作者 metrics')
  createScaffold(project)
  const cli=require(path.join(project,'native/cli.cjs'))
  const author=path.join(project,'src/App.vue')
  const original=fs.readFileSync(author,'utf8')
  const first=await cli.build(true)
  const updates=[]
  for(let index=0;index<10;index++){
    fs.writeFileSync(author,original.replace('Count:',`Measured count ${index}:`))
    const update=await cli.build(true)
    const identity=JSON.parse(fs.readFileSync(path.join(update,'dev.json'),'utf8'))
    assert.equal(identity.revision,index+2)
    updates.push(update)
  }
  const report=path.join(parent,'runtime-metrics.json')
  await measure(first,report,{updates})
  fs.writeFileSync(path.join(parent,'project-path.txt'),project+'\n',{flag:'wx'})
  console.log(`measured-author: evidence=${parent} generation=${first}`)
}
run().catch(error=>{console.error(error);process.exitCode=1})
