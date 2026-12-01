// Actual bundle inputs and the selected Cargo target graph are evidence, not
// redistribution approval. SPDX expressions are preserved, never flattened.
const fs=require('node:fs')
const path=require('node:path')
const crypto=require('node:crypto')
const {supplement}=require('./license-supplement.cjs')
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
  if (!lockfile || !fs.existsSync(lockfile)) return null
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
function jsPackages(input,{root,index,lockfile}={}){
  if (typeof input === 'string') plain(input)
  const metafile=typeof input === 'string' ? JSON.parse(fs.readFileSync(input,'utf8')) : input
  root ??= typeof input === 'string' ? path.dirname(path.resolve(input)) : metafile.absWorkingDir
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
// Packages that are not consumed by the bundle but are declared inputs of a shipped build
// artifact (components.tbl is compiled from the component library). They enter the license
// inventory with the same lockfile identity and original texts as bundle inputs, marked by an
// empty inputs list. A declared input that is not installed is an error, not a silent omission.
function declaredPackages(names,{root,index,lockfile,resolveFrom}={}){
  if(!Array.isArray(names)||!names.length)throw new Error('Declared component inputs must be a non-empty list')
  const packages=new Map()
  for(const name of names){
    if(typeof name!=='string'||!/^(?:@[a-z0-9-]+\/)?[a-z0-9-]+$/i.test(name))throw new Error('Invalid declared npm package name: '+name)
    let manifest
    for(const base of [path.join(root,'node_modules',name),...(resolveFrom?[path.dirname(resolveFrom(name+'/package.json'))]:[])]){
      if(fs.existsSync(path.join(base,'package.json'))){manifest=path.join(base,'package.json');break}
    }
    if(!manifest)throw new Error('Declared component input is not installed: '+name)
    const directory=path.dirname(manifest)
    if(packages.has(directory))continue
    const stat=plain(manifest)
    if(!stat.size||stat.size>1024*1024)throw new Error('Required bounded npm manifest: '+manifest)
    const manifestBytes=fs.readFileSync(manifest)
    if(manifestBytes.length!==stat.size)throw new Error('Npm manifest changed during capture: '+manifest)
    const value=JSON.parse(manifestBytes.toString('utf8'))
    if(value.name!==name)throw new Error('Declared component input manifest name mismatch: '+name)
    packages.set(directory,{...supplement({name:value.name,version:value.version,license:value.license??null,
      licenseFiles:licenseFiles(directory),directory},'npm',index,lockfile),sourceEvidence:npmSource(directory,manifestBytes,value,lockfile),inputs:[]})
  }
  return [...packages.values()]
}
module.exports = { jsPackages, declaredPackages, licenseFiles }
