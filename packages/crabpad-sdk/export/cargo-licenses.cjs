'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { licenseFiles } = require('../licenses/audit-scaffold-licenses.cjs')
const { supplement } = require('../licenses/license-supplement.cjs')

function cargoPackages(root){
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
    },'cargo',path.join(root,'assets/licenses/sources.json'))
  }).sort((a,b)=>a.name.localeCompare(b.name)||a.version.localeCompare(b.version))
}

module.exports = { cargoPackages }
