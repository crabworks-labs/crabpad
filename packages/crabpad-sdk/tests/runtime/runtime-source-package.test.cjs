const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const crypto = require('node:crypto')

const ROOT = path.resolve(__dirname, '../../../..')
const CRATES = ['crabpad-assets', 'crabpad-runtime', 'crabpad-stylec']
// 脱仓源码包里会创建 wgpu 设备的测试二进制（rg `Renderer::new_(offscreen|windowed)|request_adapter`）：
// crabpad-runtime lib / crabpad-native bin 的 #[cfg(test)] 模块、tests/ 下 18 个像素契约、
// message-lifecycle 的 harness 都命中。它们只能在持 gpu-renderer 锁时串行跑，像素断言已由
// runtime-boundary / native-file-author / image-* 等 Node 文件各跑一遍；脱仓这里只需证明它们
// 链接出来（--list 分母闸），运行阶段只跑非 GPU 二进制，不再占 GPU 锁。
const GPU_UNIT = /Renderer::new_(?:offscreen|windowed)\(|request_adapter\(/
const TEST_FN = /#\[test\]/
function files(dir) {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap(entry => {
    const file = path.join(dir, entry.name)
    assert.equal(entry.isSymbolicLink(), false, `source package cannot use a link: ${file}`)
    return entry.isDirectory() ? files(file) : [file]
  })
}
function inside(file, root) {
  const rel = path.relative(root, file)
  return rel !== '..' && !rel.startsWith(`..${path.sep}`) && !path.isAbsolute(rel)
}
function stem(exe) {
  return exe.replace(/-[0-9a-f]{16}\.exe$/, '')
}
// cargo 按执行顺序把 `Running <kind> <path> (<exe>)` 打到 stderr；stdout 的逐二进制块与之间序对齐。
function runningBinaries(stderr) {
  return (stderr || '').split(/\r?\n/).flatMap(line => {
    const match = line.match(/^\s+Running .*\(([^()]+?\.exe)\)/)
    return match ? [path.basename(match[1])] : []
  })
}
// `--list`：每个二进制一块 `name: test` 行 + `N tests, M benchmarks` 收尾行。
function listedByBinary(stdout, stderr) {
  const blocks = (stdout || '').split(/^\d+ tests?, \d+ benchmarks?\r?$/m)
  return runningBinaries(stderr).map((exe, index) => ({
    exe, stem: stem(exe), listed: (blocks[index] || '').split(/\r?\n/).filter(line => line.endsWith(': test')).length,
  }))
}
// `cargo test --no-run --message-format=json` 的 compiler-artifact（profile.test）把测试 exe 映射到
// target.src_path，再经 metadata 得到包根（cargo 跑测试 exe 时 cwd=包根）。
function testExecutables(stdout, metadata) {
  const packageBySource = new Map(metadata.packages.flatMap(pkg => pkg.targets.map(target => [path.resolve(target.src_path), { name: pkg.name, root: path.dirname(pkg.manifest_path) }])))
  return (stdout || '').split(/\r?\n/).flatMap(line => {
    let message
    try { message = JSON.parse(line) } catch { return [] }
    if (message.reason !== 'compiler-artifact' || !message.executable || !message.profile?.test) return []
    const pkg = packageBySource.get(path.resolve(message.target.src_path))
    assert.ok(pkg, `test executable source is not a workspace target: ${message.target.src_path}`)
    return [{ exe: path.basename(message.executable), path: message.executable, ...pkg }]
  })
}
// 按 cargo metadata 的 target 逐个判定：lib 看除 src/bin/ 外的 src/（#[cfg(test)] 模块在里面），
// bin 看整个 src/，tests/<x>.rs 看自身。example 只在「<x>.rs 与 examples/<x>/ 里同时出现 #[test]
// 与 GPU 构造」时才算：`cargo test --example` 只跑 harness 的 #[test]，main() 的 GPU 用法不执行。
// 保守方向：拿不准的宁可多排除。
function gpuTargetStems(metadata, work) {
  const stems = new Set()
  const read = file => { try { return fs.readFileSync(file, 'utf8') } catch { return '' } }
  const walk = dir => fs.existsSync(dir) ? files(dir).filter(file => file.endsWith('.rs')) : []
  const usesGpu = sources => sources.some(file => GPU_UNIT.test(read(file)))
  const harnessGpu = sources => sources.some(file => TEST_FN.test(read(file))) && usesGpu(sources)
  for (const pkg of metadata.packages) {
    const root = path.dirname(pkg.manifest_path)
    assert.ok(inside(root, work), `metadata package escaped the detached workspace: ${root}`)
    for (const target of pkg.targets) {
      const kind = target.kind[0]
      const sources = kind === 'lib' ? walk(path.join(root, 'src')).filter(file => !inside(file, path.join(root, 'src', 'bin')))
        : kind === 'bin' ? walk(path.join(root, 'src'))
          : kind === 'test' ? (path.basename(target.src_path) === 'main.rs' ? walk(path.dirname(target.src_path)) : [target.src_path])
            : kind === 'example' ? [target.src_path, ...walk(path.join(root, 'examples', path.basename(target.src_path, '.rs')))]
              : []
      if (kind === 'example' ? harnessGpu(sources) : usesGpu(sources)) stems.add(target.name.replace(/-/g, '_'))
    }
  }
  return stems
}
function testResult(stdout) {
  const results = (stdout || '').split(/\r?\n/).flatMap(line => {
    const match = line.match(/^test result: (\w+)\. (\d+) passed; (\d+) failed; (\d+) ignored;/)
    return match ? [{ ok: match[1] === 'ok', passed: Number(match[2]), failed: Number(match[3]), ignored: Number(match[4]) }] : []
  })
  return results[results.length - 1]
}

test('shared crates own every explicit Rust module, embedded asset and Cargo target', () => {
  const outside = []
  for (const name of CRATES) {
    const root = path.join(ROOT, 'backend/crates', name)
    for (const file of files(root).filter(file => /\.(rs|toml)$/.test(file))) {
      const source = fs.readFileSync(file, 'utf8')
      const pattern = file.endsWith('.rs')
        ? /#\[path\s*=\s*"([^"]+)"\]|include_(?:str|bytes)!\(\s*"([^"]+)"\s*\)/g
        : /^path\s*=\s*"([^"]+)"/gm
      for (const match of source.matchAll(pattern)) {
        const target = path.resolve(path.dirname(file), match[1] || match[2])
        if (!inside(target, root)) outside.push(`${path.relative(ROOT, file)} -> ${match[1] || match[2]}`)
        else assert.ok(fs.statSync(target).isFile(), `referenced source must exist: ${target}`)
      }
    }
  }
  assert.deepEqual(outside, [], 'a workspace wrapper is not a source-independent SDK')
})

test('detached Cargo output stays inside the selected target tmp directory', () => {
  const tmp = testTempRoot(ROOT)
  const parentTarget = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
  const target = path.join(parentTarget, 'tools-tests', 'source-package')
  assert.ok(target !== parentTarget && inside(target, parentTarget), `detached Cargo output escaped selected target: ${target}`)
  assert.ok(inside(target, path.join(parentTarget, 'tools-tests')), `detached Cargo output escaped target/tools-tests: ${target}`)
})

test('runtime, assets and style compiler compile and test after copying only their source packages', { timeout: 1900000 }, t => {
  const tmp = testTempRoot(ROOT)
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'runtime-source-package-'))
  const work = path.join(out, 'workspace')
  fs.mkdirSync(path.join(work, 'crates'), { recursive: true })
  for (const name of CRATES) fs.cpSync(path.join(ROOT, 'backend/crates', name), path.join(work, 'crates', name), {
    recursive: true, errorOnExist: true, force: false,
  })
  fs.copyFileSync(path.join(ROOT, 'Cargo.lock'), path.join(work, 'Cargo.lock'))
  const fontDirectory = path.join(out, 'test-fonts')
  fs.mkdirSync(fontDirectory)
  const fonts = []
  for (const name of ['NotoSansSC-Regular.ttf', 'NotoSansSC-Bold.ttf', 'OFL.txt']) {
    const source = path.join(ROOT, 'assets/fonts', name)
    const destination = path.join(fontDirectory, name)
    const before = fs.readFileSync(source)
    fs.copyFileSync(source, destination, fs.constants.COPYFILE_EXCL)
    const after = fs.readFileSync(destination)
    assert.deepEqual(after, before, `detached test font byte identity: ${name}`)
    fonts.push({ path: name, size: after.length, sha256: crypto.createHash('sha256').update(after).digest('hex') })
  }
  fs.writeFileSync(path.join(out, 'test-fonts.json'), JSON.stringify(fonts, null, 2) + '\n', { flag: 'wx' })
  fs.writeFileSync(path.join(work, 'Cargo.toml'), '[workspace]\nmembers = ["crates/crabpad-assets", "crates/crabpad-runtime", "crates/crabpad-stylec"]\nresolver = "3"\n\n[profile.dev]\ndebug = 0\n\n[workspace.lints.rust]\nwarnings = "deny"\n')
  assert.equal(fs.existsSync(path.join(work, 'src')), false)
  assert.equal(fs.existsSync(path.join(work, 'ui')), false)
  assert.equal(fs.existsSync(path.join(work, 'tools')), false)
  assert.equal(fs.existsSync(path.join(work, 'assets')), false, 'test fonts are explicit external inputs, not hidden repository assets')
  const parentTarget = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
  // 放在 selected target 的 tools-tests/source-package：与主 release 二进制完全隔离，
  // 又能在 sdk:build 的 KEEP_SDK 中复用三方依赖缓存，且脱仓验证使用 dev profile（debug=0）
  // 避免每次在临时目录对 200+ 三方 crate 做 opt-level=3 全量重优化。
  const target = path.join(parentTarget, 'tools-tests', 'source-package')
  assert.ok(target !== parentTarget && inside(target, parentTarget), 'detached compilation must use a separate child target, not overwrite current release binaries')
  assert.ok(inside(target, path.join(parentTarget, 'tools-tests')), 'detached Cargo outputs must stay under the selected target tools-tests directory')
  const protectedFiles = ['crabpad.exe', 'crabpad-native.exe', 'crabpad-tools.exe', 'crabpad-stylec.exe']
    .map(name => path.join(parentTarget, 'release', name))
  const identities = () => Object.fromEntries(protectedFiles.map(file => {
    try { return [file, { sha256: crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex') }] }
    catch (error) { return [file, { error: error.message }] }
  }))
  const before = identities()
  const options = {
    cwd: work, encoding: 'utf8', timeout: 900000, maxBuffer: 32 * 1024 * 1024,
    env: { ...process.env, CARGO_TARGET_DIR: target, TEMP: tmp, TMP: tmp, CRABPAD_TEST_TMP: tmp, CRABPAD_TEST_FONT_DIR: fontDirectory },
  }
  const compiled = spawnSync('cargo', ['test', '--offline', '--workspace', '--all-targets', '--no-run'], options)
  fs.writeFileSync(path.join(out, 'compile.stdout.log'), compiled.stdout || '')
  fs.writeFileSync(path.join(out, 'compile.stderr.log'), compiled.stderr || '')
  const cargo = (args, log) => {
    const result = compiled.status === 0 && !compiled.error ? spawnSync('cargo', args, options)
      : { status: null, stdout: '', stderr: '', error: new Error('test execution blocked by failed source compilation') }
    fs.writeFileSync(path.join(out, `${log}.stdout.log`), result.stdout || '')
    fs.writeFileSync(path.join(out, `${log}.stderr.log`), result.stderr || '')
    return result
  }
  // 运行阶段不持 gpu-renderer 锁，也不再经 cargo 按包选择（`-p` 会改变 feature 统一并重编依赖、换 exe 哈希）：
  // --all-targets --list 枚举分母，再直接执行枚举出的非 GPU 测试 exe（cwd=包根，线程数由 RUST_TEST_THREADS 决定）。
  const enumerated = cargo(['test', '--offline', '--workspace', '--all-targets', '--', '--list'], 'list')
  const metadata = JSON.parse(cargo(['metadata', '--offline', '--format-version', '1', '--no-deps'], 'metadata').stdout || '{"packages":[]}')
  const artifacts = cargo(['test', '--offline', '--workspace', '--all-targets', '--no-run', '--message-format=json'], 'artifacts')
  const gpu = gpuTargetStems(metadata, work)
  const executables = testExecutables(artifacts.stdout, metadata)
  // 与 cargo 跑测试 exe 同款环境：cwd=包根、CARGO_MANIFEST_DIR、PATH 前置 debug/deps 与 debug。
  const runEnv = {
    ...options.env,
    PATH: `${path.join(target, 'debug', 'deps')}${path.delimiter}${path.join(target, 'debug')}${path.delimiter}${options.env.PATH || ''}`,
  }
  const runs = []
  for (const executable of executables.filter(entry => !gpu.has(stem(entry.exe)))) {
    const result = spawnSync(executable.path, [], { cwd: executable.root, env: { ...runEnv, CARGO_MANIFEST_DIR: executable.root, CARGO_PKG_NAME: executable.name }, encoding: 'utf8', timeout: 900000, maxBuffer: 32 * 1024 * 1024 })
    runs.push({ ...executable, result, ...testResult(result.stdout) })
  }
  for (const name of metadata.packages.map(pkg => pkg.name)) {
    const own = runs.filter(run => run.name === name)
    fs.writeFileSync(path.join(out, `subset-${name}.log`), own.map(run => `=== ${run.exe} cwd=${run.root} exit=${run.result.status}\n${run.result.stdout || ''}${run.result.stderr || ''}`).join('\n'))
  }
  fs.writeFileSync(path.join(out, 'targets.json'), JSON.stringify({ gpu: [...gpu], executed: runs.map(run => run.exe) }, null, 2) + '\n')
  const after = identities()
  fs.writeFileSync(path.join(out, 'target-identity.json'), JSON.stringify({ parentTarget, target, before, after }, null, 2) + '\n')
  t.diagnostic(`detached source packages evidence=${out}; original product/ui/tools are not copied; isolated target=${target}; explicit test fonts=${fontDirectory}; GPU binaries enumerated but not executed here=${gpu.size}`)
  const failures = []
  if (compiled.error) failures.push(`source compilation launch/error: ${compiled.error.message}`)
  if (compiled.status !== 0) failures.push(`source compilation exit=${compiled.status}\n${compiled.stdout || ''}${compiled.stderr || ''}`)
  if (enumerated.error) failures.push(`test enumeration launch/error: ${enumerated.error.message}`)
  if (enumerated.status !== 0) failures.push(`test enumeration exit=${enumerated.status}\n${enumerated.stdout || ''}${enumerated.stderr || ''}`)
  const binaries = listedByBinary(enumerated.stdout, enumerated.stderr)
  // summaries = 枚举出的逐二进制收尾行：library, binary, integration and examples must all be enumerated.
  const summaries = ((enumerated.stdout || '').match(/^\d+ tests?, \d+ benchmarks?\r?$/gm) || []).length
  if (summaries !== binaries.length) failures.push(`enumeration parse mismatch: summaries=${summaries} running=${binaries.length}`)
  if (summaries <= 5) failures.push(`target coverage incomplete: summaries=${summaries}; library, binary, integration and examples must all be enumerated`)
  const listed = binaries.reduce((sum, binary) => sum + binary.listed, 0)
  if (listed < 300) failures.push(`shared test coverage incomplete: listed=${listed}, expected at least 300`)
  if (artifacts.error) failures.push(`test executable inventory launch/error: ${artifacts.error.message}`)
  if (artifacts.status !== 0) failures.push(`test executable inventory exit=${artifacts.status}\n${artifacts.stdout || ''}${artifacts.stderr || ''}`)
  const inventory = new Set(executables.map(entry => entry.exe))
  if (inventory.size !== executables.length || inventory.size !== binaries.length || binaries.some(binary => !inventory.has(binary.exe))) {
    failures.push(`test executable inventory must match the enumeration one-to-one: inventory=${inventory.size} artifacts=${executables.length} enumerated=${binaries.length}`)
  }
  const excluded = binaries.filter(binary => gpu.has(binary.stem))
  const unenumerated = [...gpu].filter(name => !binaries.some(binary => binary.stem === name))
  if (unenumerated.length) failures.push(`GPU classification names targets that enumeration did not list: ${unenumerated.join(', ')}`)
  for (const file of protectedFiles) {
    if (before[file].error) failures.push(`selected input unreadable before: ${file}: ${before[file].error}`)
    if (after[file].error) failures.push(`selected input unreadable after: ${file}: ${after[file].error}`)
    if (before[file].sha256 !== after[file].sha256) {
      failures.push(`selected binary changed: ${file}: before=${before[file].sha256 || 'unreadable'} after=${after[file].sha256 || 'unreadable'}`)
    }
  }
  const subsetSummaries = runs.filter(run => run.ok !== undefined).length
  const passed = runs.reduce((sum, run) => sum + (run.passed || 0), 0)
  const failed = runs.reduce((sum, run) => sum + (run.failed || 0), 0)
  const ignored = runs.reduce((sum, run) => sum + (run.ignored || 0), 0)
  if (subsetSummaries <= 5) failures.push(`subset coverage incomplete: summaries=${subsetSummaries}; library, binary, integration and examples must all run`)
  if (passed < 250) failures.push(`shared test coverage incomplete: non-GPU passed=${passed}, expected at least 250`)
  if (failed !== 0) failures.push(`subset test failures=${failed}`)
  const enumeratedBy = new Map(binaries.map(binary => [binary.exe, binary]))
  for (const run of runs) {
    const expected = enumeratedBy.get(run.exe)
    if (!expected) failures.push(`subset ran a binary that enumeration did not list: ${run.exe}`)
    else if (run.result.error || run.result.status !== 0 || !run.ok || run.passed + run.ignored !== expected.listed) {
      const tail = `${run.result.stdout || ''}${run.result.stderr || ''}`.slice(-4000)
      failures.push(`subset binary did not execute every enumerated test: ${run.exe} exit=${run.result.status} error=${run.result.error?.message || ''} passed=${run.passed} failed=${run.failed} ignored=${run.ignored} listed=${expected.listed}\n${tail}`)
    }
  }
  if (runs.length + excluded.length !== binaries.length) {
    failures.push(`every enumerated binary must be executed or excluded as GPU: executed=${runs.length} gpu=${excluded.length} enumerated=${binaries.length}`)
  }
  fs.writeFileSync(path.join(out, 'verdict.json'), JSON.stringify({
    childStatus: Object.fromEntries(runs.map(run => [run.exe, run.result.status])), childError: runs.filter(run => run.result.error).map(run => run.result.error.message),
    summaries, listed, gpuExcluded: excluded.map(binary => binary.exe), subsetSummaries, passed, failed, ignored,
    testThreads: process.env.RUST_TEST_THREADS || null, failures,
  }, null, 2) + '\n')
  assert.equal(failures.length, 0, failures.join('\n\n'))
})
