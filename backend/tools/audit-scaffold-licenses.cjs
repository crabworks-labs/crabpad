// Actual bundle inputs and the selected Cargo target graph are evidence, not
// redistribution approval. SPDX expressions are preserved, never flattened.
const fs=require('node:fs')
const path=require('node:path')
const crypto=require('node:crypto')
const {spawnSync}=require('node:child_process')
const {supplement}=require('./lib/license-supplement.cjs')
const root=path.resolve(__dirname,path.basename(path.dirname(__dirname))==='backend'?'../..':'..')
const hash=bytes=>crypto.createHash('sha256').update(bytes).digest('hex')
const plain=file=>{
  const stat=fs.lstatSync(file)
  if(!stat.isFile()||stat.isSymbolicLink())throw new Error(`Required plain license input: ${file}`)
  return stat
}
function licenseFiles(directory){
  return fs.readdirSync(directory,{withFileTypes:true}).filter(entry=>entry.isFile()&&!entry.isSymbolicLink()
    && /^(licen[cs]e|copying|copyright|notice|unlicense)(?:[._-]|$)/i.test(entry.name)).map(entry=>{
      const file=path.join(directory,entry.name)
      const bytes=fs.readFileSync(file)
      return {path:file,bytes:bytes.length,sha256:hash(bytes)}
    })
}
function canonical(value){
  if(Array.isArray(value))return value.map(canonical)
  if(value&&typeof value==='object')return Object.fromEntries(Object.keys(value).sort().map(key=>[key,canonical(value[key])]))
  return value
}
function npmSource(directory,manifestBytes,value,lockfile){
  if(!fs.existsSync(lockfile))return null
  const stat=plain(lockfile)
  if(!stat.size||stat.size>1024*1024)throw new Error('Required bounded npm lock document')
  const lockBytes=fs.readFileSync(lockfile)
  if(lockBytes.length!==stat.size)throw new Error('Npm lock changed during identity capture')
  const lock=JSON.parse(lockBytes.toString('utf8'))
  const lockKey=path.relative(path.dirname(path.resolve(lockfile)),directory).split(path.sep).join('/')
  if(!lockKey||lockKey.split('/').some(part=>!part||part==='.'||part==='..')||path.isAbsolute(lockKey))return null
  const selected=lock.packages?.[lockKey]
  if(!selected)return null
  if(selected.version!==value.version||selected.name&&selected.name!==value.name||selected.license&&selected.license!==value.license
    ||typeof selected.resolved!=='string'||!selected.resolved||typeof selected.integrity!=='string'
    ||!/^sha(?:256|384|512)-[A-Za-z0-9+/]+={0,2}$/.test(selected.integrity))throw new Error('Selected npm manifest/archive identity mismatch: '+value.name)
  if(value.gitHead&&selected.gitHead&&value.gitHead!==selected.gitHead)throw new Error('Selected npm revision identity mismatch: '+value.name)
  const gitHead=selected.gitHead||value.gitHead||null
  if(gitHead!==null&&(typeof gitHead!=='string'||!/^[a-f0-9]{40}$/.test(gitHead)))throw new Error('Invalid selected npm revision: '+value.name)
  const manifest={size:manifestBytes.length,sha256:hash(manifestBytes)}
  const selectedBytes=Buffer.from(JSON.stringify(canonical(selected)))
  const sourceIdentitySha256=hash(Buffer.from(JSON.stringify(canonical({ecosystem:'npm',name:value.name,version:value.version,
    manifest,resolved:selected.resolved,integrity:selected.integrity,gitHead}))))
  return {manifest:path.join(directory,'package.json'),lockDocument:path.resolve(lockfile),lockKey,
    manifestSha256:manifest.sha256,lockDocumentSha256:hash(lockBytes),lockEntrySha256:hash(selectedBytes),
    resolved:selected.resolved,integrity:selected.integrity,gitHead,sourceIdentitySha256}
}
function jsPackages(metafileFile,{index=path.join(root,'assets/licenses/sources.json'),lockfile=path.join(root,'ui/package-lock.json')}={}){
  plain(metafileFile)
  const metafile=JSON.parse(fs.readFileSync(metafileFile,'utf8'))
  if(!metafile.inputs||typeof metafile.inputs!=='object')throw new Error('Missing actual esbuild input inventory')
  const packages=new Map()
  for(const input of Object.keys(metafile.inputs)){
    const normalized=input.split(String.fromCharCode(92)).join('/')
    const marker=normalized.lastIndexOf('node_modules/')
    if(marker<0)continue
    const segments=normalized.slice(marker+13).split('/')
    const name=segments[0].startsWith('@')?segments.slice(0,2).join('/'):segments[0]
    const prefix=normalized.slice(0,marker+13)+name
    const directory=path.isAbsolute(prefix)?prefix:path.resolve(metafile.absWorkingDir||root,prefix)
    const absolute=path.isAbsolute(normalized)?normalized:path.resolve(metafile.absWorkingDir||root,normalized)
    const consumed=path.relative(directory,absolute).split(path.sep).join('/')
    if(!consumed||consumed.split('/').some(part=>!part||part==='.'||part==='..'))throw new Error('Invalid actual npm input: '+input)
    if(packages.has(directory)){packages.get(directory).inputs.push(consumed);continue}
    const manifest=path.join(directory,'package.json')
    const stat=plain(manifest)
    if(!stat.size||stat.size>1024*1024)throw new Error('Required bounded npm manifest: '+manifest)
    const manifestBytes=fs.readFileSync(manifest)
    if(manifestBytes.length!==stat.size)throw new Error('Npm manifest changed during capture: '+manifest)
    const value=JSON.parse(manifestBytes.toString('utf8'))
    const sourceEvidence=npmSource(directory,manifestBytes,value,lockfile)
    packages.set(directory,{...supplement({name:value.name,version:value.version,license:value.license??null,
      licenseFiles:licenseFiles(directory),directory},'npm',index,lockfile),sourceEvidence,inputs:[consumed]})
  }
  if(!packages.size)throw new Error('Bundle input inventory identified no JavaScript packages')
  return [...packages.values()].map(pkg=>({...pkg,inputs:[...new Set(pkg.inputs)].sort()}))
    .sort((a,b)=>a.name.localeCompare(b.name)||a.version.localeCompare(b.version)||a.directory.localeCompare(b.directory))
}
function cargoPackages(){
  const run=spawnSync('cargo',['metadata','--offline','--locked','--format-version','1','--filter-platform','x86_64-pc-windows-msvc'],{
    cwd:root,encoding:'utf8',timeout:120000,maxBuffer:32*1024*1024,
  })
  if(run.error||run.status!==0)throw new Error(`Cargo license graph failed: ${run.error?.message||run.stderr}`)
  const metadata=JSON.parse(run.stdout)
  const selected=metadata.packages.find(pkg=>pkg.name==='crabpad-runtime'&&!pkg.source)
  if(!selected||!metadata.resolve?.nodes)throw new Error('Runtime package missing from Cargo resolution graph')
  const nodes=new Map(metadata.resolve.nodes.map(node=>[node.id,node]))
  const ids=new Set(),pending=[selected.id]
  while(pending.length){
    const id=pending.pop()
    if(ids.has(id))continue
    ids.add(id)
    for(const dependency of nodes.get(id)?.deps||[]){
      if(dependency.dep_kinds.some(kind=>kind.kind===null||kind.kind==='build'))pending.push(dependency.pkg)
    }
  }
  return metadata.packages.filter(pkg=>ids.has(pkg.id)).map(pkg=>{
    const manifest=fs.realpathSync(pkg.manifest_path)
    return supplement({
      name:pkg.name,version:pkg.version,license:pkg.license??null,source:pkg.source,
      features:nodes.get(pkg.id)?.features||[],manifest,
      licenseFiles:licenseFiles(path.dirname(manifest)),
    },'cargo')
  }).sort((a,b)=>a.name.localeCompare(b.name)||a.version.localeCompare(b.version))
}
function audit(metafileFile,output){
  output=path.resolve(output)
  const relative=path.relative(path.join(root,'target'),output)
  if(relative.startsWith('..')||path.isAbsolute(relative))throw new Error('License evidence must stay under target')
  if(fs.existsSync(output))throw new Error('Refusing to overwrite license evidence')
  const javascript=jsPackages(path.resolve(metafileFile))
  const cargo=cargoPackages()
  const missing=[...javascript.map(pkg=>({...pkg,ecosystem:'npm'})),...cargo.map(pkg=>({...pkg,ecosystem:'cargo'}))]
    .filter(pkg=>!pkg.license||!pkg.licenseFiles.length).map(pkg=>({ecosystem:pkg.ecosystem,name:pkg.name,version:pkg.version,
      reason:!pkg.license?'no license expression declared':'no complete root license/notice file found'}))
  const value={schemaVersion:1,status:'INVENTORY_NOT_DISTRIBUTION_CLEARANCE',javascript,cargo,missing,
    caveats:['Cargo target graph includes normal and build dependencies, not a final linker map.',
      'Root license file inventory cannot prove every vendored/generated notice is complete.',
      'Main project distribution license has not been chosen by the rights holder.',
      'Supplemental originals are bound to exact installed manifests, fixed revisions and npm lock integrity; OR/AND expressions stay intact.']}
  fs.writeFileSync(output,JSON.stringify(value,null,2)+'\n',{flag:'wx'})
  console.log(`license-inventory: npm=${javascript.length} cargo=${cargo.length} unresolved=${missing.length} status=${value.status} output=${output}`)
  return value
}
module.exports={jsPackages,cargoPackages,audit}
if(require.main===module){try{if(process.argv.length!==4)throw new Error('Usage: audit-scaffold-licenses.cjs <metafile.json> <new-target-report.json>');audit(process.argv[2],process.argv[3])}catch(error){console.error(`license-inventory: FAIL ${error.stack||error}`);process.exitCode=1}}
