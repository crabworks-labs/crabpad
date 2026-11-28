const { testTempRoot } = require('./helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { ownedScratch } = require('./helpers/cargo-target.cjs')

const ROOT = path.resolve(__dirname, '../..')
const HELPER = path.join(ROOT, 'tools/build-paths.ps1')
const engines = ['powershell.exe', 'pwsh.exe']
const normalize = file => path.resolve(file).replace(/\\/g, '/').toLowerCase()
function run(engine, body, env = {}) {
  const code = `$ErrorActionPreference = 'Stop'\n$ProgressPreference = 'SilentlyContinue'\n[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)\n$OutputEncoding = [Console]::OutputEncoding\n. $env:CRABPAD_BUILD_TEST_HELPER\n${body}`
  const result = spawnSync(engine, ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', Buffer.from(code, 'utf16le').toString('base64')], {
    cwd: path.join(ROOT, 'backend'), encoding: 'utf8', timeout: 60000,
    env: { ...process.env, CRABPAD_BUILD_TEST_HELPER: HELPER, CRABPAD_BUILD_TEST_ROOT: ROOT,
      CARGO_TARGET_DIR: '', ...env },
  })
  assert.ifError(result.error)
  return result
}
function success(result) {
  assert.equal(result.status, 0, result.stderr + result.stdout)
  return JSON.parse(result.stdout.trim().replace(/^\uFEFF/, ''))
}
for (const engine of engines) {
  for (const [name, selected, expected] of [
    ['unset', undefined, path.join(ROOT, 'target')],
    ['empty', '', path.join(ROOT, 'target')],
    ['relative from backend cwd', path.relative(ROOT, path.join(testTempRoot(ROOT), 'build path with 空格')), path.join(testTempRoot(ROOT), 'build path with 空格')],
    ['absolute', path.join(testTempRoot(ROOT), 'absolute build path'), path.join(testTempRoot(ROOT), 'absolute build path')],
  ]) {
    test(`${engine}: selected build, bundle, package and installer paths share the checkout root (${name})`, () => {
      const result = success(run(engine, `Resolve-BuildPaths $env:CRABPAD_BUILD_TEST_ROOT | ConvertTo-Json -Compress`,
        selected === undefined ? {} : { CARGO_TARGET_DIR: selected }))
      assert.equal(normalize(result.Target), normalize(expected))
      for (const [key, suffix] of Object.entries({ Bundles: 'bundles', Distribution: 'dist-app',
        Package: 'dist-app/crabpad-vline', Installer: 'installer' })) {
        assert.equal(normalize(result[key]), normalize(path.join(expected, suffix)), key)
      }
      assert.equal(normalize(result.ProductManifest), normalize(path.join(ROOT, 'backend/Cargo.toml')))
    })
  }
  test(`${engine}: build root and source-directory aliases cannot become cleanup targets`, () => {
    const result = success(run(engine, `
$rejected = @()
foreach ($name in @('.', '..', 'backend', 'backend/child', 'ui', '.tmp/evidence')) {
    $env:CARGO_TARGET_DIR = $name
    try { [void](Resolve-BuildPaths $env:CRABPAD_BUILD_TEST_ROOT); throw "unsafe target accepted: $name" }
    catch { if ($_.Exception.Message -like 'unsafe target accepted:*') { throw }; $rejected += $name }
}
$env:CARGO_TARGET_DIR = [System.IO.Path]::GetPathRoot($env:CRABPAD_BUILD_TEST_ROOT)
try { [void](Resolve-BuildPaths $env:CRABPAD_BUILD_TEST_ROOT); throw 'drive root accepted' }
catch { if ($_.Exception.Message -eq 'drive root accepted') { throw }; $rejected += 'drive-root' }
ConvertTo-Json -InputObject $rejected -Compress`))
    assert.deepEqual(result, ['.', '..', 'backend', 'backend/child', 'ui', '.tmp/evidence', 'drive-root'])
  })
  test(`${engine}: package output cannot escape or overlap release and bundle inputs`, () => {
    const result = success(run(engine, `
$rejected = @()
foreach ($name in @('outside', 'target', 'target/release', 'target/release/child', 'target/bundles', 'target/bundles/child')) {
    try { [void](Resolve-BuildPaths $env:CRABPAD_BUILD_TEST_ROOT $name); throw "unsafe package accepted: $name" }
    catch { if ($_.Exception.Message -like 'unsafe package accepted:*') { throw }; $rejected += $name }
}
ConvertTo-Json -InputObject $rejected -Compress`))
    assert.deepEqual(result, ['outside', 'target', 'target/release', 'target/release/child', 'target/bundles', 'target/bundles/child'])
  })
  test(`${engine}: waited process preserves empty, quoted and trailing-slash arguments and the real exit code`, () => {
    const values = ['with 空格', 'C:' + String.fromCharCode(92) + 'tail' + String.fromCharCode(92), 'embedded"quote', '']
    const script = `
$values = @(ConvertFrom-Json -InputObject $env:CRABPAD_BUILD_TEST_ARGS | ForEach-Object { $_ })
$argsForChild = @('-e', 'process.stdout.write("CHILD="+JSON.stringify(process.argv.slice(1)));process.exit(7)') + $values
$code = Invoke-WaitedBuildProcess -FilePath $env:CRABPAD_BUILD_TEST_NODE -ArgumentList $argsForChild -WorkingDirectory $env:CRABPAD_BUILD_TEST_ROOT
Write-Output "EXIT=$code"`
    const result = run(engine, script, { CRABPAD_BUILD_TEST_NODE: process.execPath, CRABPAD_BUILD_TEST_ARGS: JSON.stringify(values) })
    assert.equal(result.status, 0, result.stderr + result.stdout)
    const match = /CHILD=(.*)EXIT=7/.exec(result.stdout.trim())
    assert.ok(match, result.stdout)
    assert.deepEqual(JSON.parse(match[1]), values)
  })
}

test('PowerShell build, package and installer scripts parse without errors after moving the product manifest', () => {
  const result = success(run('powershell.exe', `
$parsed = @()
foreach ($name in @('build-paths.ps1', 'build-all.ps1', 'package-app.ps1', 'build-installer-vline.ps1', 'winprobe-lib.ps1')) {
    $tokens = $null; $problems = $null
    $file = Join-Path $env:CRABPAD_BUILD_TEST_ROOT "tools/$name"
    [void][System.Management.Automation.Language.Parser]::ParseFile($file, [ref]$tokens, [ref]$problems)
    if ($problems.Count) { throw ($problems | Out-String) }
    $parsed += $name
}
ConvertTo-Json -InputObject $parsed -Compress`))
  assert.deepEqual(result, ['build-paths.ps1', 'build-all.ps1', 'package-app.ps1', 'build-installer-vline.ps1', 'winprobe-lib.ps1'])
})

test('clean pipeline actually forwards the selected target to every subprocess and reports its package path', t => {
  const fixture = ownedScratch(t, 'build-pipeline-paths-')
  fs.mkdirSync(path.join(fixture, 'tools'))
  for (const name of ['build-all.ps1', 'build-paths.ps1']) fs.copyFileSync(path.join(ROOT, 'tools', name), path.join(fixture, 'tools', name))
  const target = path.join(fixture, 'target/selected path')
  fs.mkdirSync(target, { recursive: true })
  fs.writeFileSync(path.join(target, 'stale.txt'), 'previous output')
  const result = run('powershell.exe', `
$global:Observed = New-Object System.Collections.Generic.List[object]
function global:cargo { $global:Observed.Add(@{ command = 'cargo'; args = @($args); target = $env:CARGO_TARGET_DIR }); $global:LASTEXITCODE = 0 }
function global:node { $global:Observed.Add(@{ command = 'node'; args = @($args); target = $env:CARGO_TARGET_DIR }); $global:LASTEXITCODE = 0 }
function global:powershell { $global:Observed.Add(@{ command = 'powershell'; args = @($args); target = $env:CARGO_TARGET_DIR }); $global:LASTEXITCODE = 0 }
$script = Join-Path $env:CRABPAD_BUILD_TEST_FIXTURE 'tools/build-all.ps1'
$output = @(. $script -SkipStyles -Test)
ConvertTo-Json -Depth 6 -Compress -InputObject @{ calls = @($global:Observed.ToArray()); output = $output; temp = $env:TEMP; tmp = $env:TMP; testTmp = $env:CRABPAD_TEST_TMP }`,
  { CRABPAD_BUILD_TEST_FIXTURE: fixture, CARGO_TARGET_DIR: 'target/selected path' })
  const value = success(result)
  assert.deepEqual(value.calls.map(row => [row.command, row.args[0]]), [
    ['node', 'tools/clean-target.cjs'], ['cargo', 'clean'], ['node', 'tools/build-ui.cjs'], ['cargo', 'test'],
    ['cargo', 'build'], ['node', 'tools/seal-bundles.cjs'],
    ['powershell', '-NoProfile'],
  ])
  assert.deepEqual(value.calls[0].args, ['tools/clean-target.cjs', '--check-only'])
  assert.ok(value.calls.every(row => normalize(row.target) === normalize(target)))
  const testArgs = value.calls.find(row => row.command === 'cargo' && row.args[0] === 'test').args
  assert.ok(testArgs.includes('--workspace') && testArgs.includes('--all-targets') && !testArgs.includes('--lib'),
    `-Test excluded product integration targets: ${testArgs.join(' ')}`)
  assert.equal(normalize(value.temp), normalize(path.join(target, 'tmp')))
  assert.equal(value.tmp, value.temp)
  assert.equal(normalize(value.testTmp), normalize(value.temp))
  assert.ok(fs.statSync(path.join(target, 'tmp')).isDirectory(), 'clean pipeline recreates selected target temp after deleting the prior target tree')
  assert.equal(fs.existsSync(path.join(target, 'stale.txt')), false)
  assert.ok(value.output.some(line => line.includes(path.join(target, 'dist-app/crabpad-vline'))), value.output.join('\n'))
})

for (const [name, failed, counterfactual] of [['success', false, false], ['failed extractor', true, false], ['omitted extractor', false, true]]) {
  test(`pipeline Naive stage preserves dependency and failure boundaries (${name})`, t => {
    const fixture = ownedScratch(t, 'build-pipeline-styles-')
    fs.mkdirSync(path.join(fixture, 'tools'))
    for (const name of ['build-all.ps1', 'build-paths.ps1']) fs.copyFileSync(path.join(ROOT, 'tools', name), path.join(fixture, 'tools', name))
    const script = path.join(fixture, 'tools/build-all.ps1')
    const content = fs.readFileSync(script, 'utf8')
    assert.ok(content.includes('& $toolsExe styles'), 'the actual styles subprocess boundary must exist')
    const stage = "    Invoke-Step '2c Naive 规则表（extract-naive）' { node backend/tools/vue-nativec/extract-naive.mjs }"
    assert.ok(content.includes(stage), 'the actual Naive stage must exist before the negative control')
    fs.writeFileSync(script, (counterfactual ? content.replace(stage, '') : content).replace('& $toolsExe styles', 'styles'))
    const result = run('powershell.exe', `
$global:Observed = New-Object System.Collections.Generic.List[object]
function global:cargo { $global:Observed.Add(@{ command = 'cargo'; args = @($args); target = $env:CARGO_TARGET_DIR }); $global:LASTEXITCODE = 0 }
function global:node {
    $global:Observed.Add(@{ command = 'node'; args = @($args); target = $env:CARGO_TARGET_DIR })
    $global:LASTEXITCODE = if ($env:CRABPAD_BUILD_TEST_FAILURE -eq '1' -and $args[0] -eq 'backend/tools/vue-nativec/extract-naive.mjs') { 7 } else { 0 }
}
function global:styles { $global:Observed.Add(@{ command = 'styles'; args = @($args); target = $env:CARGO_TARGET_DIR }); $global:LASTEXITCODE = 0 }
$script = Join-Path $env:CRABPAD_BUILD_TEST_FIXTURE 'tools/build-all.ps1'
$errorText = $null
try { $null = @(. $script -SkipClean -SkipPackage -Test) }
catch { $errorText = $_.Exception.Message }
ConvertTo-Json -Depth 6 -Compress -InputObject @{ calls = @($global:Observed.ToArray()); error = $errorText }`,
    { CRABPAD_BUILD_TEST_FIXTURE: fixture, CARGO_TARGET_DIR: 'target/selected path', CRABPAD_BUILD_TEST_FAILURE: failed ? '1' : '0' })
    const value = success(result)
    const expected = [['node', 'tools/build-ui.cjs'], ['cargo', 'build'], ['styles', null],
      ['node', 'backend/tools/vue-nativec/extract-naive.mjs']]
    if (!failed) expected.push(['cargo', 'test'], ['cargo', 'build'], ['node', 'tools/seal-bundles.cjs'])
    const assertOrder = () => assert.deepEqual(value.calls.map(row => [row.command, row.args[0] || null]), expected, value.error || 'pipeline calls')
    if (counterfactual) assert.throws(assertOrder, assert.AssertionError)
    else assertOrder()
    assert.ok(value.calls.every(row => normalize(row.target) === normalize(path.join(fixture, 'target/selected path'))))
    if (failed) assert.match(value.error, /2c Naive.*exit=7/)
    else assert.equal(value.error, null)
    assert.ok(value.calls.filter(row => row.command === 'cargo').every(row => row.args.includes('--locked')))
  })
}
