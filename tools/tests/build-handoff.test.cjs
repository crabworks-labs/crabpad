// Real PowerShell pipeline and handoff. Only compilers, official page builders,
// verify and package are fixture boundaries. No browser, native exe or real target.
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const root = path.resolve(__dirname, '../..')

function fixture(t) {
  const dir = require('./helpers/cargo-target.cjs').ownedScratch(t, 'crabpad-handoff-')
  const target = path.join(dir, 'target', 'selected path'), log = path.join(dir, 'calls.txt')
  function put(name, content) {
    const file = path.join(dir, name)
    fs.mkdirSync(path.dirname(file), { recursive: true })
    fs.writeFileSync(file, content)
  }
  for (const name of ['tools/build-all.ps1', 'tools/build-paths.ps1', 'tools/clean-target.cjs',
    'tools/build-handoff.cjs', 'tools/lib/incremental-evidence.cjs']) {
    if (fs.existsSync(path.join(root, name))) put(name, fs.readFileSync(path.join(root, name)))
  }
  const script = path.join(dir, 'tools/build-all.ps1')
  fs.writeFileSync(script, fs.readFileSync(script, 'utf8').replace('& $toolsExe styles', 'Log styles'))
  const js = `const fs=require('node:fs'),path=require('node:path'),target=process.env.CARGO_TARGET_DIR;
    const log=s=>fs.appendFileSync(process.env.CALL_LOG,s+'\\n');`
  put('tools/build-ui.cjs', js + `log('build-ui');const d=path.join(target,'bundles');fs.mkdirSync(d,{recursive:true});
    for(const p of ['app','app-full','ui','chrome','vue'])fs.writeFileSync(path.join(d,p+'-bundle.cjs'),'bundle '+p);
    fs.writeFileSync(path.join(d,'build-id.txt'),'fixture-build\\n')`)
  put('tools/seal-bundles.cjs', js + `log('seal');const d=path.join(target,'bundles');
    const assets=fs.readdirSync(d).map(p=>{const b=fs.readFileSync(path.join(d,p));return{path:p,size:b.length,sha256:require('node:crypto').createHash('sha256').update(b).digest('hex')}});
    fs.writeFileSync(path.join(d,'assets.manifest.json'),JSON.stringify({buildId:'fixture-build',assets}))`)
  put('backend/tools/vue-nativec/extract-naive.mjs', '')
  put('tools/lib/webref-browser-results.cjs', js + `exports.prepareBrowserCapture=({captureRoot,runId})=>{
    log('webref-prepare');fs.mkdirSync(captureRoot,{recursive:true});const m={schemaVersion:1,kind:'webref-browser-capture',runId,captureRoot};
    fs.writeFileSync(path.join(captureRoot,'capture-manifest.json'),JSON.stringify(m));return m}`)
  put('tools/build-layoutref.cjs', js + `exports.main=async()=>{log('layout-prepare');
    const d=path.join(target,'layoutref');fs.mkdirSync(d,{recursive:true});const seal={sourceHash:'a'.repeat(64)};
    fs.writeFileSync(path.join(d,'sources.json'),JSON.stringify(seal)); return {seal,html:path.join(d,'index.html')}}`)
  put('tools/verify.cjs', js + `log('verify');for(const k of ['CRABPAD_WEBREF_BROWSER_RESULTS','CRABPAD_LAYOUT_BROWSER_RESULTS']){
    if(!fs.existsSync(process.env[k]))throw Error('missing verifier input '+k)}
    if(process.env.PROBE_MODE==='drift')fs.appendFileSync(path.join(target,'release/crabpad.exe'),'changed during checks');
    process.exitCode=process.env.PROBE_MODE==='red'?23:0`)
  const body = `$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
    function Log($s){[IO.File]::AppendAllText($env:CALL_LOG,"$s\`n")}
    function cargo { Log ('cargo '+$args[0]); if($args[0] -eq 'build'){
      $release=Join-Path $env:CARGO_TARGET_DIR 'release';$null=[IO.Directory]::CreateDirectory($release)
      foreach($p in 'crabpad','crabpad-tools','crabpad-native','crabpad-stylec','k0'){[IO.File]::WriteAllText((Join-Path $release "$p.exe"),'fixture '+$p)}}
      $global:LASTEXITCODE=if($args[0] -eq 'test' -and $args -contains '--all-targets' -and $env:PROBE_MODE -eq 'cargo-red'){37}else{0} }
    function powershell { Log package; $global:LASTEXITCODE=0 }
    $opts=ConvertFrom-Json $env:PROBE_FLAGS; $splat=@{}; foreach($p in $opts){$splat[$p]=$true}
    & $env:PROBE_SCRIPT @splat`
  function run(flags, env = {}) {
    fs.writeFileSync(log, '')
    const r = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-EncodedCommand',
      Buffer.from(body, 'utf16le').toString('base64')], { cwd: dir, encoding: 'utf8', windowsHide: true, timeout: 20000,
      env: { ...process.env, CARGO_TARGET_DIR: target, CALL_LOG: log, PROBE_SCRIPT: script, PROBE_FLAGS: JSON.stringify(flags),
        PROBE_MODE: '', CRABPAD_WEBREF_BROWSER_RESULTS: '', CRABPAD_LAYOUT_BROWSER_RESULTS: '', CRABPAD_BUNDLE_DIR: '', CRABPAD_TOOLS_EXE: '', ...env } })
    assert.ifError(r.error)
    return { status: r.status, text: r.stdout + r.stderr, calls: fs.readFileSync(log, 'utf8').trim().split(/\r?\n/).filter(Boolean) }
  }
  return { dir, target, run, put, handoff: path.join(target, 'check-handoff') }
}

test('default build refuses to clean configured external-collection inputs before cargo clean', t => {
  const f = fixture(t)
  const name = 'target/selected path/collection/custom.json'
  f.put(name, 'independent measurement')
  const r = f.run(['SkipPackage'], { CRABPAD_LAYOUT_BROWSER_RESULTS: name })
  assert.ok(!r.calls.includes('cargo clean'), `cleanup already ran: ${r.calls}`)
  assert.notEqual(r.status, 0); assert.match(r.text, /capture|采集/i)
  assert.equal(fs.readFileSync(path.join(f.dir, name), 'utf8'), 'independent measurement')
})

test('preparation without -Test refuses before cleanup or build', t => {
  const f = fixture(t)
  f.put('target/selected path/old-output.txt', 'keep existing build')
  const result = f.run(['PrepareChecks'])
  assert.notEqual(result.status, 0, result.text)
  assert.match(result.text, /-PrepareChecks[^\r\n]+-Test/)
  assert.deepEqual(result.calls, [], result.text)
  assert.equal(fs.readFileSync(path.join(f.target, 'old-output.txt'), 'utf8'), 'keep existing build')
  assert.ok(!fs.existsSync(f.handoff))
})

test('first preparation accepts a never-created target; a failed all-targets run cannot mint a receipt', t => {
  const f = fixture(t)
  assert.ok(!fs.existsSync(f.target))
  const failed = f.run(['PrepareChecks', 'Test'], { PROBE_MODE: 'cargo-red' })
  assert.notEqual(failed.status, 0); assert.match(failed.text, /exit=37/)
  assert.deepEqual(failed.calls, ['build-ui','cargo build','styles','cargo test'])
  assert.ok(!fs.existsSync(f.handoff))
})

test('formal handoff prepares from zero, then verifies that exact build and only on green requests packaging', t => {
  const f = fixture(t)
  f.put('target/selected path/old-output.txt', 'regenerable')
  const prepared = f.run(['PrepareChecks', 'Test'])
  assert.equal(prepared.status, 0, prepared.text)
  assert.deepEqual(prepared.calls, ['cargo clean','build-ui','cargo build','styles','cargo test','cargo build','seal','webref-prepare','layout-prepare'])
  assert.ok(!fs.existsSync(path.join(f.target, 'old-output.txt')))
  const web = path.join(f.handoff, 'webref/browser-results.json'), layout = path.join(f.handoff, 'layout-results.json')
  assert.ok(!fs.existsSync(web) && !fs.existsSync(layout), 'preparation must not create a single measurement')
  const receipt = JSON.parse(fs.readFileSync(path.join(f.handoff, 'crabpad-check-handoff.json')))
  assert.match(receipt.runId, /^[a-f0-9-]{36}$/)
  function refused(flags, env = {}, calls = []) {
    const r = f.run(flags, env)
    assert.notEqual(r.status, 0, r.text); assert.deepEqual(r.calls, calls, r.text)
    return r.text
  }
  refused(['FinishChecks']) // both official inputs missing
  refused(['PrepareChecks']) // cannot clean the waiting capture, even without env
  const result = runId => JSON.stringify({ runId }) // headers only; verify is a boundary substitute
  fs.writeFileSync(web, result(receipt.runId)); fs.writeFileSync(layout, result('previous-run'))
  refused(['FinishChecks'])
  fs.writeFileSync(layout, result(receipt.runId))
  fs.writeFileSync(web, result('previous-run')); refused(['FinishChecks'])
  fs.writeFileSync(web, result(receipt.runId))
  refused(['FinishChecks'], { CRABPAD_WEBREF_BROWSER_RESULTS: path.join(f.dir, 'prior.json') })
  const handoffScript = path.join(f.dir, 'tools/build-handoff.cjs')
  const originalHandoffScript = fs.readFileSync(handoffScript)
  fs.appendFileSync(handoffScript, '\n// changed during capture handoff\n')
  refused(['FinishChecks'])
  fs.writeFileSync(handoffScript, originalHandoffScript)
  for (const file of [path.join(f.handoff, 'webref/capture-manifest.json'), path.join(f.target, 'layoutref/sources.json'),
    path.join(f.target, 'bundles/ui-bundle.cjs')]) {
    const bytes = fs.readFileSync(file)
    fs.appendFileSync(file, ' '); refused(['FinishChecks']); fs.writeFileSync(file, bytes)
  }
  const exe = path.join(f.target, 'release/crabpad.exe'), original = fs.readFileSync(exe)
  fs.appendFileSync(exe, 'different release'); refused(['FinishChecks']); fs.writeFileSync(exe, original)
  refused(['FinishChecks'], { PROBE_MODE: 'red' }, ['verify'])
  refused(['FinishChecks'], { PROBE_MODE: 'drift' }, ['verify']); fs.writeFileSync(exe, original)
  const green = f.run(['FinishChecks'])
  assert.equal(green.status, 0, green.text); assert.deepEqual(green.calls, ['verify','package'])
})
