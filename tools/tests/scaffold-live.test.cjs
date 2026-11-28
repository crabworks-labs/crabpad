const { testTempRoot } = require('./helpers/project-temp.cjs')
// Exercise the real PowerShell guard functions without desktop input or capture.
const assert = require('node:assert/strict')
const test = require('node:test')
const path = require('node:path')
const fs = require('node:fs')
const { spawnSync } = require('node:child_process')

const root = path.resolve(__dirname, '../..')
const quote = (value) => `'${String(value).replaceAll("'", "''")}'`
function runFunctions(names, body) {
  const source = path.join(root, 'tools/probe-scaffold-live.ps1')
  const script = `
$ErrorActionPreference = 'Stop'
$tokens = $null; $errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile(${quote(source)}, [ref]$tokens, [ref]$errors)
if ($errors.Count) { throw ($errors | Out-String) }
foreach ($name in @(${names.map(quote).join(',')})) {
  $definition = $ast.FindAll({ param($node) $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq $name }, $true)
  if (@($definition).Count -ne 1) { throw "Expected one real function: $name" }
  . ([scriptblock]::Create($definition[0].Extent.Text))
}
${body}
`
  const result = spawnSync('pwsh', ['-NoProfile', '-Command', script], {
    cwd: root, encoding: 'utf8', timeout: 60000,
  })
  assert.ifError(result.error)
  assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`)
  return result.stdout
}

test('live scaffold: concurrent attempts cannot claim the same evidence directory', () => {
  const tmp = testTempRoot(root)
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'scaffold-claim-'))
  const evidence = path.join(out, 'evidence')
  try {
    const output = runFunctions(['Claim-EvidenceDirectory'], `
$definition = (Get-Command Claim-EvidenceDirectory).Definition
# Both attempts must pass the preliminary emptiness check before either claims.
$needle = '[void][IO.Directory]::CreateDirectory($Directory)'
$barrier = @'
[void][IO.Directory]::CreateDirectory($Directory)
[IO.File]::WriteAllText((Join-Path (Split-Path $Directory -Parent) ("ready-" + $PID)), '')
$deadline = [DateTime]::UtcNow.AddSeconds(15)
while (-not (Test-Path -LiteralPath (Join-Path (Split-Path $Directory -Parent) 'go'))) {
  if ([DateTime]::UtcNow -gt $deadline) { throw 'Barrier timed out' }
  Start-Sleep -Milliseconds 25
}
'@
if (-not $definition.Contains($needle)) { throw 'Claim synchronization point missing' }
$definition = $definition.Replace($needle, $barrier)
$jobs = @()
try {
  foreach ($attempt in 1..2) {
    $jobs += Start-Job -ArgumentList $definition, ${quote(evidence)} -ScriptBlock {
      param($body, $dir)
      . ([scriptblock]::Create("function Claim-EvidenceDirectory { " + $body + " }"))
      try { Claim-EvidenceDirectory $dir; 'claimed' } catch { 'rejected' }
    }
  }
  $deadline = [DateTime]::UtcNow.AddSeconds(20)
  while (@(Get-ChildItem -LiteralPath ${quote(out)} -Filter 'ready-*').Count -lt 2) {
    if ([DateTime]::UtcNow -gt $deadline) { throw 'Contenders did not reach barrier' }
    Start-Sleep -Milliseconds 25
  }
  [IO.File]::WriteAllText((Join-Path ${quote(out)} 'go'), '')
  $results = @($jobs | Wait-Job | Receive-Job)
  if (@($results | Where-Object { $_ -eq 'claimed' }).Count -ne 1 -or
      @($results | Where-Object { $_ -eq 'rejected' }).Count -ne 1) {
    throw "Expected one claim and one rejection: $results"
  }
  if (-not (Test-Path -LiteralPath (Join-Path ${quote(evidence)} 'run.claim') -PathType Leaf)) { throw 'Missing durable claim' }
  [IO.File]::WriteAllText((Join-Path ${quote(evidence)} 'existing.png'), 'keep')
  $rejected = $false
  try { Claim-EvidenceDirectory ${quote(evidence)} } catch { $rejected = $true }
  if (-not $rejected -or [IO.File]::ReadAllText((Join-Path ${quote(evidence)} 'existing.png')) -ne 'keep') { throw 'Prior evidence was not preserved' }
  'claim behavior: PASS'
} finally { $jobs | Remove-Job -Force }
`)
    assert.match(output, /claim behavior: PASS/)
  } finally {
    fs.rmSync(out, { recursive: true, force: true })
  }
})

test('live scaffold: invisible reopened overlay fails before backdrop input', () => {
  const output = runFunctions(['Confirm-BackdropDismissal'], `
$script:Failures = 0
$script:Events = [System.Collections.Generic.List[string]]::new()
function Click-Target([string]$Name) { $script:Events.Add("click:$Name") }
function Save-Stage([string]$Name, [string]$Reference, [switch]$OverlayCheck, [switch]$OverlayOnly) {
  $script:Events.Add("stage:$Name")
  if ($Name -eq 'reopened' -and $OverlayCheck -and $OverlayOnly -and $Reference -eq 'overlay') { $script:Failures++ }
}
$rejected = $false
try { Confirm-BackdropDismissal } catch { $rejected = $true }
if (-not $rejected -or $script:Failures -ne 1 -or ($script:Events -join ',') -ne 'click:open,stage:reopened') {
  throw "Invisible overlay accepted: rejected=$rejected failures=$script:Failures events=$script:Events"
}
'reopened overlay red: PASS'
`)
  assert.match(output, /reopened overlay red: PASS/)
})

test('live scaffold: visible reopened overlay is checked before backdrop dismissal', () => {
  const output = runFunctions(['Confirm-BackdropDismissal'], `
$script:Failures = 0
$script:Events = [System.Collections.Generic.List[string]]::new()
function Click-Target([string]$Name) { $script:Events.Add("click:$Name") }
function Save-Stage([string]$Name, [string]$Reference, [switch]$OverlayCheck, [switch]$OverlayOnly) {
  $script:Events.Add("stage:$Name")
  if ($Name -eq 'reopened' -and (-not $OverlayCheck -or -not $OverlayOnly -or $Reference -ne 'overlay')) { throw 'Reopen visibility check missing' }
  if ($Name -eq 'final' -and (-not $OverlayCheck -or $OverlayOnly -or $Reference -ne 'final')) { throw 'Final state check missing' }
}
Confirm-BackdropDismissal
if ($script:Failures -ne 0 -or ($script:Events -join ',') -ne 'click:open,stage:reopened,click:increment,stage:final') {
  throw "Unexpected dismissal sequence: $script:Events"
}
'reopened overlay green: PASS'
`)
  assert.match(output, /reopened overlay green: PASS/)
})

function timerProbe(failure = '') {
  return runFunctions(['Assert-Pixels', 'Confirm-TimerWakeup'], `
$script:Checks = 0; $script:Failures = 0; $script:InputSteps = 0
$script:Events = [System.Collections.Generic.List[string]]::new()
$refs = @{ final='reference-final.png'; timer='reference-timer.png' }
$regions = @{ delayedCount=@(228,370,82,24) }
$OutDir = 'target/timer-probe-test'
$failure = ${quote(failure)}
Add-Type 'public static class CrabPadScaffoldLive { public static void Capture(string path, int x, int y, int w, int h) {} }'
function Assert-LiveWindow { return [pscustomobject]@{X=0;Y=0} }
function Move-PointerOutside($Bounds) { $script:Events.Add('move') }
function Click-Target([string]$Name, [int]$AfterMs) {
  if ($AfterMs -ne 0) { throw 'Timer click must not wait for the timeout' }
  $script:Events.Add("click:$Name")
  $script:InputSteps++
}
function Start-Sleep([int]$Milliseconds) { $script:Events.Add("wait:$Milliseconds") }
function Compare-Region([string]$Actual, [string]$Expected, [int[]]$Rect) {
  $name = [IO.Path]::GetFileName($Actual)
  $script:Events.Add("compare:$name")
  $changed = 0
  if ($name -eq 'reference-final.png') { $changed = if ($failure -eq 'reference') { 0 } else { 100 } }
  elseif ($failure -eq 'early' -and $name -eq 'input-00-delay.png') { $changed = 100 }
  elseif ($failure -eq 'wakeup' -and $name -eq 'scaffold-timer-idle-wakeup.png') { $changed = 100 }
  elseif ($failure -eq 'cancel' -and $name -eq 'scaffold-timer-cancelled.png') { $changed = 100 }
  return [pscustomobject]@{Changed=$changed;Total=1968;Max=$(if ($changed) {255} else {0})}
}
$rejected = $false
try { Confirm-TimerWakeup } catch { $rejected = $true }
if ($failure -eq 'reference') {
  if (-not $rejected -or $script:InputSteps -ne 0) { throw 'Indistinguishable timer reference accepted' }
} elseif ($failure -eq 'early') {
  if (-not $rejected -or $script:Failures -ne 1 -or $script:InputSteps -ne 1) {
    throw "Premature timer update accepted: rejected=$rejected failures=$script:Failures inputs=$script:InputSteps"
  }
} else {
  $expectedFailures = if ($failure) { 1 } else { 0 }
  if ($rejected -or $script:Checks -ne 4 -or $script:Failures -ne $expectedFailures) {
    throw "Timer verdict mismatch: rejected=$rejected checks=$script:Checks failures=$script:Failures expected=$expectedFailures"
  }
  $sequence = $script:Events -join ','
  if ($sequence -notmatch 'click:delay,compare:input-00-delay[.]png,wait:1400,compare:scaffold-timer-idle-wakeup[.]png') {
    throw "Timer borrowed intervening input or skipped early pixels: $sequence"
  }
  if ($sequence -notmatch 'click:delay,compare:input-01-delay[.]png,click:cancelDelay,wait:1400,compare:scaffold-timer-cancelled[.]png') {
    throw "Cancellation did not precede the deadline: $sequence"
  }
}
"timer probe $failure behavior: PASS"
`)
}

for (const failure of ['', 'reference', 'early', 'wakeup', 'cancel']) {
  test(`live scaffold timer: ${failure || 'green'} preserves the deadline verdict and input sequence`, () => {
    assert.match(timerProbe(failure), /timer probe .* behavior: PASS/)
  })
}

for (const failure of ['', 'entry-in-progress', 'reference', 'wrong-closed', 'missing', 'success-color', 'close-color', 'stuck']) {
  test(`live scaffold message: ${failure || 'green'} checks visible pixels before idle expiry`, () => {
    const output = runFunctions(['Assert-Pixels', 'Confirm-MessageAutoClose'], `
$script:Checks=0; $script:Failures=0; $script:InputSteps=0
$script:Events=[System.Collections.Generic.List[string]]::new()
$refs=@{ 'message-base'='base.png'; 'message-open'='open.png'; 'message-closed'='closed.png' }
$regions=@{ message=@(680,12,268,40); messageSuccessIcon=@(744,22,20,20); messageCloseIcon=@(912,25,16,16) }
$OutDir='target/message-probe-test'
$failure=${quote(failure)}
function Assert-IconColor([string]$Label,[string]$Actual,[int[]]$Rect,[int[]]$Expected,[int]$Minimum) {
  $script:Checks++
  if ($Label -eq 'message/success-color' -and ($Expected -join ',') -ne '99,226,183') { throw 'Success expectation is not the real theme' }
  if ($Label -eq 'message/close-color' -and ($Expected -join ',') -ne '167,167,170') { throw 'Close expectation did not account for alpha' }
  if ($Label -eq "message/$failure") { $script:Failures++ }
}
Add-Type 'public static class CrabPadScaffoldLive { public static void Capture(string path, int x, int y, int w, int h) {} }'
function Assert-LiveWindow { return [pscustomobject]@{X=0;Y=0} }
function Click-Target([string]$Name,[int]$AfterMs) {
  if ($Name -ne 'message' -or $AfterMs -ne 200) { throw 'Unexpected message trigger' }
  $script:Events.Add('click'); $script:InputSteps++
}
function Start-Sleep([int]$Milliseconds) { $script:Events.Add("wait:$Milliseconds") }
function Compare-Region([string]$Actual,[string]$Expected,[int[]]$Rect) {
  $name=[IO.Path]::GetFileName($Actual); $script:Events.Add("compare:$name")
  $changed=0
  if ($name -eq 'base.png' -and [IO.Path]::GetFileName($Expected) -eq 'open.png') { $changed=if($failure -eq 'reference'){0}else{9000} }
  elseif ($name -eq 'closed.png' -and $failure -eq 'wrong-closed') { $changed=9000 }
  elseif ($failure -eq 'missing' -and $name -match '^(input-00-message|scaffold-message-visible-[0-9]+)[.]png$') { $changed=9000 }
  elseif ($failure -eq 'entry-in-progress' -and $name -in @('input-00-message.png', 'scaffold-message-visible-01.png')) { $changed=9000 }
  elseif ($name -eq 'scaffold-message-auto-closed.png' -and $failure -eq 'stuck') { $changed=9000 }
  return [pscustomobject]@{Changed=$changed;Total=10720;Max=$(if($changed){220}else{0})}
}
$rejected=$false
try { Confirm-MessageAutoClose } catch { $rejected=$true }
if($failure -in @('reference', 'wrong-closed')) {
  if(-not $rejected -or $script:InputSteps -ne 0){throw 'Invalid message reference accepted'}
} elseif($failure -eq 'missing') {
  if(-not $rejected -or $script:Checks -ne 2 -or $script:Failures -ne 1 -or ($script:Events -join ',') -match 'wait:2200'){throw 'Message absence did not fail closed before auto-close'}
  if(($script:Events -join ',') -notmatch 'click,compare:input-00-message[.]png,.*wait:100,compare:scaffold-message-visible-08[.]png'){throw "Missing message did not stop after the bounded retry count: $script:Events"}
} elseif($failure -in @('success-color', 'close-color')) {
  if(-not $rejected -or $script:Failures -ne 1 -or ($script:Events -join ',') -match 'wait:2200'){throw 'Missing or wrong-colored message accepted as automatic close'}
} else {
  $want=if($failure -eq 'stuck'){1}else{0}
  if($rejected -or $script:Checks -ne 5 -or $script:Failures -ne $want){throw "Wrong message verdict: checks=$script:Checks failed=$script:Failures rejected=$rejected"}
  if(($script:Events -join ',') -notmatch 'click,compare:input-00-message[.]png,.*wait:2200,compare:scaffold-message-auto-closed[.]png'){throw "Wrong idle sequence: $script:Events"}
  if($failure -eq 'entry-in-progress' -and ($script:Events -join ',') -notmatch 'wait:100,compare:scaffold-message-visible-01[.]png,.*wait:100,compare:scaffold-message-visible-02[.]png'){throw "No bounded resample of the entry frame: $script:Events"}
}
'message probe behavior: PASS'
`)
    assert.match(output, /message probe behavior: PASS/)
  })
}

test('live scaffold icon pixels: theme colors reject shared black or empty references', () => {
  fs.mkdirSync(testTempRoot(root), { recursive: true })
  const dir = fs.mkdtempSync(path.join(testTempRoot(root), 'message-color-gate-'))
  try {
    const output = runFunctions(['Assert-IconColor'], `
Add-Type -AssemblyName System.Drawing
$script:Checks=0; $script:Failures=0
$path=${quote(path.join(dir, 'pixels.png'))}
foreach ($expected in @(@(99,226,183), @(167,167,170))) {
  foreach ($kind in @('correct','black','empty','one-black','white','solid-color')) {
    $im=[Drawing.Bitmap]::new(960,640)
    $g=[Drawing.Graphics]::FromImage($im)
    try {
      $g.Clear([Drawing.Color]::FromArgb(72,72,78))
      if ($kind -ne 'empty') {
        $rgb=if($kind -eq 'black'){@(0,0,0)}elseif($kind -eq 'white'){@(255,255,255)}else{$expected}
        for($y=20;$y -lt 30;$y++){for($x=40;$x -lt 50;$x++){$im.SetPixel($x,$y,[Drawing.Color]::FromArgb($rgb[0],$rgb[1],$rgb[2]))}}
      }
      if($kind -eq 'one-black'){$im.SetPixel(50,20,[Drawing.Color]::Black)}
      if($kind -eq 'solid-color'){$g.Clear([Drawing.Color]::FromArgb($expected[0],$expected[1],$expected[2]))}
      $im.Save($path,[Drawing.Imaging.ImageFormat]::Png)
    } finally {$g.Dispose();$im.Dispose()}
    $before=$script:Failures
    Assert-IconColor $kind $path @(40,20,20,20) $expected 100
    $want=if($kind -eq 'correct'){0}else{1}
    if($script:Failures-$before -ne $want){throw "Wrong icon color verdict: $kind"}
  }
}
if($script:Checks -ne 12 -or $script:Failures -ne 10){throw 'Every color case must affect the verdict'}
foreach($bad in @(@(0,0,0,20),@(955,0,20,20),@(-1,0,20,20))) {
  $rejected=$false
  try {Assert-IconColor 'invalid' $path $bad @(99,226,183) 100} catch {$rejected=$true}
  if(-not $rejected){throw 'Invalid icon ROI accepted'}
}
'icon colors real pixels: PASS'
`)
    assert.match(output, /icon colors real pixels: PASS/)
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
})
