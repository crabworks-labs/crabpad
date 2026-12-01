'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { licenseFiles } = require('../licenses/audit-scaffold-licenses.cjs')
const { supplement } = require('../licenses/license-supplement.cjs')
const { sha256, lockPackages, lockedChecksum, crateArchive } = require('../licenses/cargo-source.cjs')

// Exact archive members, verified against the registry archive and Cargo.lock.
const NESTED_LICENSES = new Map([
  ['regex-syntax@0.8.11', ['src/unicode_tables/LICENSE-UNICODE', '74db5baf44a41b1000312c673544b3374e4198af5605c7f9080a402cec42cfa3']],
  ['tracing-core@0.1.36', ['src/spin/LICENSE', '58545fed1565e42d687aecec6897d35c6d37ccb71479a137c0deb2203e125c79']],
])
function nestedLicense(pkg, directory){
  const member = NESTED_LICENSES.get(`${pkg.name}@${pkg.version}`)
  if (!pkg.source?.startsWith('registry+') || !member) return []
  const [installedPath, expected] = member
  const file = path.join(directory, installedPath)
  const bytes = fs.readFileSync(file)
  if (sha256(bytes) !== expected) throw new Error(`Nested Cargo license hash mismatch: ${pkg.name}@${pkg.version}/${installedPath}`)
  return [{ path:file, bytes:bytes.length, sha256:expected, installedPath, installedSha256:expected,
    provenance:'exact-version registry archive member' }]
}

function cargoPackages(root, rootPackage = 'crabpad-runtime'){
  const lockDocument = path.join(root, 'Cargo.lock')
  const lockBytes = fs.readFileSync(lockDocument)
  const lockDocumentSha256 = sha256(lockBytes)
  const locked = lockPackages(lockBytes)
  const run=spawnSync('cargo',['metadata','--offline','--locked','--format-version','1','--filter-platform','x86_64-pc-windows-msvc'],{
    cwd:root,encoding:'utf8',timeout:120000,maxBuffer:32*1024*1024,
  })
  if(run.error||run.status!==0)throw new Error(`Cargo license graph failed: ${run.error?.message||run.stderr}`)
  if (!fs.readFileSync(lockDocument).equals(lockBytes)) throw new Error('Cargo.lock changed during cargo metadata')
  const metadata=JSON.parse(run.stdout)
  const selected=metadata.packages.find(pkg=>pkg.name===rootPackage&&!pkg.source)
  if(!selected||!metadata.resolve?.nodes)throw new Error(`Cargo package missing from resolution graph: ${rootPackage}`)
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
    const sourceEvidence = pkg.source?.startsWith('registry+') ? { lockDocument, lockDocumentSha256,
      checksum: lockedChecksum(locked, pkg), archive: crateArchive(manifest, pkg) } : null
    return supplement({
      name:pkg.name,version:pkg.version,license:pkg.license??null,source:pkg.source,sourceEvidence,
      features:nodes.get(pkg.id)?.features||[],manifest,
      licenseFiles:[...licenseFiles(path.dirname(manifest)), ...nestedLicense(pkg, path.dirname(manifest))],
    },'cargo',path.join(root,'assets/licenses/sources.json'))
  }).sort((a,b)=>a.name.localeCompare(b.name)||a.version.localeCompare(b.version))
}

module.exports = { cargoPackages, nestedLicense }
