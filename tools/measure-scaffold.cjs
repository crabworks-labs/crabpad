const fs=require('node:fs')
const path=require('node:path')
const {spawn}=require('node:child_process')
const crypto=require('node:crypto')
const {processMetrics,runtimeCounters,idleSummary,treeVerdict,intervalCounters,nativeInputWindowCount}=require('./lib/scaffold-metrics.cjs')
const root=path.resolve(__dirname,'..')
const sleep=ms=>new Promise(resolve=>setTimeout(resolve,ms))
async function sample(pid){
  const child=spawn('powershell.exe',['-NoProfile','-NonInteractive','-File',path.join(__dirname,'observe-scaffold-metrics.ps1'),'-ProcessId',String(pid)],{stdio:['ignore','pipe','pipe'],windowsHide:true})
  let out='',err=''
  child.stdout.on('data',data=>out+=data);child.stderr.on('data',data=>err+=data)
  const code=await new Promise((resolve,reject)=>{child.once('error',reject);child.once('exit',resolve)})
  if(code!==0)throw new Error(`Process measurement failed: ${err}`)
  return processMetrics(out)
}
async function processTree(pid){
  const script='@(Get-CimInstance Win32_Process | Select-Object @{Name="pid";Expression={$_.ProcessId}},@{Name="parentPid";Expression={$_.ParentProcessId}},@{Name="name";Expression={$_.Name}}) | ConvertTo-Json -Compress'
  const child=spawn('powershell.exe',['-NoProfile','-NonInteractive','-Command',script],{stdio:['ignore','pipe','pipe'],windowsHide:true})
  let out='',err=''
  child.stdout.on('data',data=>out+=data);child.stderr.on('data',data=>err+=data)
  const code=await new Promise((resolve,reject)=>{child.once('error',reject);child.once('exit',resolve)})
  if(code!==0)throw new Error(`Process tree observation failed: ${err}`)
  const observed=JSON.parse(out.replace(/^\uFEFF/,''))
  return treeVerdict(Array.isArray(observed)?observed:[observed],pid)
}
async function waitForIdle(observe,{clock=()=>Date.now(),sleep:pause=sleep}={}){
  const started=clock(),snapshots=[]
  while(clock()-started<30000){
    const value=await observe(`settle-${snapshots.length+1}`)
    if(!value||!Number.isFinite(value.elapsedMs)||value.elapsedMs<0||typeof value.buildId!=='string'||!value.buildId
      ||!['frames','wakeups','deadlineWakeups'].every(name=>Number.isSafeInteger(value[name])&&value[name]>=0)
      ||value.deadlineWakeups>value.wakeups||!(value.nextDeadlineMs===null||Number.isFinite(value.nextDeadlineMs)&&value.nextDeadlineMs>=0)){
      throw new Error('Invalid native startup settling snapshot')
    }
    const previous=snapshots.at(-1)
    if(previous&&(previous.buildId!==value.buildId||value.elapsedMs<previous.elapsedMs
      ||['frames','wakeups','deadlineWakeups'].some(name=>value[name]<previous[name]))){
      throw new Error('Native startup settling observation regressed or changed generation')
    }
    snapshots.push(value)
    if(previous&&value.nextDeadlineMs===null&&previous.nextDeadlineMs===null
      &&value.frames===previous.frames&&value.deadlineWakeups===previous.deadlineWakeups){
      return {status:'SETTLED_BEFORE_IDLE_INTERVAL',snapshots}
    }
    await pause(Math.min(1000,Math.max(250,value.nextDeadlineMs===null?250:value.nextDeadlineMs)))
  }
  throw new Error('Native startup did not settle within 30 seconds; no idle interval was certified')
}
function normalCloseIdleInputCount(stdout, buildId, start, end){
  return nativeInputWindowCount(stdout, buildId, start, end)
}
async function measure(generation,output,{updates=[],runtimeSha256}={}){
  generation=path.resolve(generation);output=path.resolve(output)
  const relative=path.relative(path.join(root,'target'),output)
  if(relative.startsWith('..')||path.isAbsolute(relative))throw new Error('Measurement output must stay under target')
  if(fs.existsSync(output))throw new Error('Refusing to overwrite measurement evidence')
  const manifest=JSON.parse(fs.readFileSync(path.join(generation,'assets.manifest.json'),'utf8'))
  if(!manifest.assets.some(entry=>entry.path==='dev.json'))throw new Error('Normal close measurement requires a development generation with the local parent pipe')
  const target=path.resolve(root,process.env.CARGO_TARGET_DIR||'target')
  const exe=path.join(target,'release/crabpad-native.exe')
  if(runtimeSha256!==undefined&&(typeof runtimeSha256!=='string'||!/^[a-f0-9]{64}$/.test(runtimeSha256)))throw new Error('Invalid expected runtime SHA-256')
  const observedSha256=crypto.createHash('sha256').update(fs.readFileSync(exe)).digest('hex')
  if(runtimeSha256!==undefined&&observedSha256!==runtimeSha256)throw new Error(`Runtime measurement binary hash mismatch: expected ${runtimeSha256}, observed ${observedSha256}`)
  const runtime={path:exe,sha256:observedSha256,expectedSha256:runtimeSha256===undefined?null:runtimeSha256}
  const rawLog=output+'.log'
  fs.writeFileSync(rawLog,'',{flag:'wx'})
  const child=spawn(exe,['--root',generation,'--dev-pipe'],{cwd:root,stdio:['pipe','pipe','pipe'],windowsHide:false,env:{...process.env,CRABPAD_MEASURE:'1',CRABPAD_DIAG_POINTER:'1'}})
  let log='',stdout='',ready
  const started=performance.now()
  const first=new Promise(resolve=>ready=resolve)
  const append=(data,protocol)=>{const text=data.toString();log+=text;if(protocol)stdout+=text;fs.appendFileSync(rawLog,text);if(/native-measure: first-present ms=/.test(stdout))ready()}
  child.stdout.on('data',data=>append(data,true));child.stderr.on('data',data=>append(data,false))
  const exit=new Promise((resolve,reject)=>{child.once('error',reject);child.once('close',(code,signal)=>resolve({code,signal}))})
  const observe=async id=>{
    const before=stdout.length
    child.stdin.write(JSON.stringify({op:'measure',id})+'\n')
    const started=Date.now()
    while(true){
      const matches=stdout.slice(before).split(/\r?\n/).filter(line=>line.startsWith('native-measure: snapshot '))
        .map(line=>{try{return JSON.parse(line.slice('native-measure: snapshot '.length))}catch{return null}})
        .filter(value=>value?.id===id)
      if(matches.length>1)throw new Error(`Duplicate runtime measurement snapshot: ${id}`)
      if(matches.length===1)return matches[0]
      if(child.exitCode!==null||Date.now()-started>30000)throw new Error(`Runtime measurement snapshot missing: ${id}: ${log.slice(before)}`)
      await sleep(10)
    }
  }
  let result
  try{
    let timer
    await Promise.race([first,exit.then(value=>{throw new Error(`Runtime exited before first presentation: ${JSON.stringify(value)} ${log}`)}),new Promise((_,reject)=>{timer=setTimeout(()=>reject(new Error(`first presentation timeout: ${log}`)),60000)})]).finally(()=>clearTimeout(timer))
    const parentFirstPresentMs=performance.now()-started
    await sleep(1500)
    const settling=await waitForIdle(observe)
    await observe('idle-start')
    const samples=[await sample(child.pid)]
    for(let index=0;index<6;index++){await sleep(5000);samples.push(await sample(child.pid))}
    await observe('idle-end')
    const idleCounters=intervalCounters(stdout,'idle-start','idle-end',manifest.buildId)
    const pointerEvents=normalCloseIdleInputCount(stdout,manifest.buildId,idleCounters.start,idleCounters.end)
    const idle=idleSummary(samples,pointerEvents,idleCounters)
    const processes=await processTree(child.pid)
    const hotUpdates=[]
    for(const update of updates){
      const updateRoot=path.resolve(update)
      const id=path.basename(updateRoot)
      if(path.dirname(updateRoot)!==path.dirname(generation))throw new Error('HMR sample must stay in the same generation parent')
      const beforeLog=log.length
      child.stdin.write(JSON.stringify({op:'update',root:updateRoot})+'\n')
      const waitStarted=Date.now()
      while(!log.slice(beforeLog).includes(`dev: APPLY build=${id}`)){
        if(child.exitCode!==null||Date.now()-waitStarted>30000||log.slice(beforeLog).includes('dev: REJECT'))throw new Error(`HMR sample failed: ${log.slice(beforeLog)}`)
        await sleep(20)
      }
      await sleep(250)
      const runtime=await observe(`hmr-${hotUpdates.length+1}`)
      if(runtime.buildId!==id)throw new Error(`Runtime measurement generation mismatch after HMR: ${id}`)
      hotUpdates.push({generation:id,runtime,...await sample(child.pid)})
    }
    result={schemaVersion:1,...idle,status:processes.ok?idle.status:'CHROMIUM_PROCESS_LEAK',buildId:manifest.buildId,pid:child.pid,
      pointerEvents,processes,hotUpdates,idleCounters,settling,
      parentFirstPresentMs,nativeFirstPresentMs:Number(/first-present ms=([\d.]+)/.exec(stdout)[1]),samples,
      caveats:['Same-machine development sample, not cold OS cache or clean-machine certification.',
        'First-present records queue presentation, not a verified desktop raster.',
        'Runtime identity records selected pre/post-close file bytes, not an OS process-image, desktop raster or clean-release attestation.',
        'Global last-input ticks are observed at each CPU sample; no desktop input is synthesized.',
        'Window visibility/minimized state and foreground PID are observed, but other-window occlusion is not controlled.',
        'idleCounters bracket the sampled interval on the actual native loop; two requested read-only snapshots add event wakeups but never request redraw.',
        'renderedFrames/wakeups/deadlineWakeups at completion are lifetime totals, not idle interval totals.',
        'Startup snapshots remain in settling; the 30+ second CPU interval begins only after deadlines clear and two frame/deadline counter reads agree. Continuing startup work fails at 30 seconds.']}
  }finally{
    if(child.exitCode===null)child.stdin.end(JSON.stringify({op:'close'})+'\n')
    let timer
    const closed=await Promise.race([exit,new Promise((_,reject)=>{timer=setTimeout(()=>reject(new Error('normal close measurement timeout')),30000)})]).finally(()=>clearTimeout(timer))
    if(result){
      const finalSha256=crypto.createHash('sha256').update(fs.readFileSync(exe)).digest('hex')
      if(finalSha256!==runtime.sha256)throw new Error(`Runtime measurement binary changed during observation: expected ${runtime.sha256}, observed ${finalSha256}`)
      result.runtime=runtime
      result.exit=closed;result.log=log;result.protocolLog=stdout
      const counters=runtimeCounters(stdout)
      result.renderedFrames=counters.frames;result.wakeups=counters.wakeups;result.deadlineWakeups=counters.deadlineWakeups
      fs.writeFileSync(output,JSON.stringify(result,null,2)+'\n',{flag:'wx'})
    }
    if(closed.code!==0)throw new Error(`Runtime measurement exit=${closed.code} signal=${closed.signal}: ${log}`)
  }
  console.log(`native-measure: ${result.status} firstPresentMs=${result.nativeFirstPresentMs.toFixed(3)} idleSingleCorePercent=${result.idleSingleCorePercent.toFixed(4)} samples=${result.samples.length} frames=${result.renderedFrames} output=${output}`)
  if(result.status!=='IDLE_CPU_BUDGET_PASS')process.exitCode=1
  return result
}
module.exports={measure,sample,processTree,waitForIdle,normalCloseIdleInputCount}
if(require.main===module)measure(process.argv[2],process.argv[3]).catch(error=>{console.error(`native-measure: FAIL ${error.stack||error}`);process.exitCode=1})
