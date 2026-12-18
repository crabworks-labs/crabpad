const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')

const root = path.resolve(__dirname, '../../../..')
const crates = path.join(root, 'backend/crates')
const normalize = file => path.resolve(file).replace(/\\/g, '/').toLowerCase()

function metadata() {
  const result = spawnSync('cargo', ['metadata', '--offline', '--locked', '--format-version', '1'], {
    cwd: root, encoding: 'utf8', timeout: 120000, maxBuffer: 16 * 1024 * 1024,
  })
  assert.ifError(result.error)
  assert.equal(result.status, 0, result.stderr)
  return JSON.parse(result.stdout)
}

function ownedLibrary(data, name) {
  const item = data.packages.find(item => item.name === name)
  assert.ok(item, `missing responsibility crate: ${name}`)
  const target = item.targets.find(target => target.kind.includes('lib'))
  assert.ok(target, `missing compiled library: ${name}`)
  assert.equal(normalize(target.src_path), normalize(path.join(crates, name, 'src/lib.rs')),
    `${name} must compile its own source, not a product path proxy`)
  return item
}

function noDependency(data, name, forbidden) {
  const packages = new Map(data.packages.map(item => [item.id, item]))
  const nodes = new Map(data.resolve.nodes.map(item => [item.id, item]))
  const pending = [ownedLibrary(data, name).id]
  const seen = new Set()
  while (pending.length) {
    const id = pending.pop()
    if (seen.has(id)) continue
    seen.add(id)
    const item = packages.get(id)
    assert.ok(item, `missing package: ${id}`)
    assert.equal(forbidden.has(item.name), false, `${name} depends on ${item.name}`)
    const node = nodes.get(id)
    assert.ok(node, `missing resolved node: ${item.name}`)
    pending.push(...node.dependencies)
  }
}

function moved(file, original) {
  const target = path.join(crates, file)
  assert.ok(fs.statSync(target).isFile(), `responsibility source missing: ${file}`)
  assert.equal(fs.existsSync(path.join(root, 'backend/src', original)), false,
    `product still owns the moved implementation: ${original}`)
  return fs.readFileSync(target, 'utf8')
}

test('editor golden diff harness is owned and compiled by the independent editor crate', () => {
  noDependency(metadata(), 'crabpad-editor', new Set(['crabpad', 'crabpad-host', 'crabpad-runtime']))
  const source = moved('crabpad-editor/src/golden.rs', 'golden.rs')
  assert.match(source, /pub fn diff_expect\(/)
  assert.match(fs.readFileSync(path.join(crates, 'crabpad-editor/src/lib.rs'), 'utf8'), /^pub mod golden;/m)
})

test('PNG screenshot output is owned by rendering without a product dependency', () => {
  noDependency(metadata(), 'crabpad-runtime', new Set(['crabpad', 'crabpad-host', 'crabpad-editor', 'crabpad-plugins']))
  const source = moved('crabpad-runtime/src/render/shot.rs', 'shot.rs')
  assert.match(source, /pub fn write\(path: &str, w: u32, h: u32, px: &\[u8\]\) -> String/)
  assert.match(fs.readFileSync(path.join(crates, 'crabpad-runtime/src/render/mod.rs'), 'utf8'), /^pub mod shot;/m)
})

test('product host owns the editor/plugin adapter while the runtime stays independent', () => {
  const data = metadata()
  noDependency(data, 'crabpad-host', new Set(['crabpad', 'crabpad-tools']))
  noDependency(data, 'crabpad-runtime', new Set(['crabpad-host', 'crabpad-editor', 'crabpad-plugins']))
  moved('crabpad-host/src/vline/host.rs', 'vline/host.rs')
  moved('crabpad-host/src/surface.rs', 'surface.rs')
  moved('crabpad-host/src/appshell/mod.rs', 'appshell.rs')
})

test('product host reuses SDK runtime desktop base instead of duplicating Win32 dialogs or window control', () => {
  const appio = fs.readFileSync(path.join(crates, 'crabpad-host/src/appio.rs'), 'utf8')
  assert.match(appio, /crabpad_runtime::platform::message_box/, 'fatal_message_box must delegate to crabpad-runtime::platform')
  assert.match(appio, /crabpad_runtime::platform::save_file/, 'save_dialog must delegate to crabpad-runtime::platform')
  assert.match(appio, /crabpad_runtime::platform::open_folder/, 'open_dir_dialog must delegate to crabpad-runtime::platform')
  assert.doesNotMatch(appio, /\b(?:MessageBoxW|GetSaveFileNameW|SHBrowseForFolderW)\b/,
    'crabpad-host/src/appio.rs must not duplicate Win32 dialogs owned by crabpad-runtime::platform')

  const events = fs.readFileSync(path.join(crates, 'crabpad-host/src/appshell/events.rs'), 'utf8')
  assert.match(events, /crabpad_runtime::window::create_configured_window/, 'appshell window creation must use SDK WindowConfig')
  assert.match(events, /crabpad_runtime::window::execute_window_command/, 'appshell window commands must delegate to SDK executor')
  assert.match(events, /crabpad_runtime::host_api::dispatch_host_request/, 'appshell must dispatch SDK host_api RPC requests')

  const bridge = fs.readFileSync(path.join(crates, 'crabpad-host/src/appshell/bridge.rs'), 'utf8')
  assert.match(bridge, /execute_sdk_window_command\(&crabpad_runtime::window::WindowCommand::Minimize\)/)
  assert.match(bridge, /execute_sdk_window_command\(&crabpad_runtime::window::WindowCommand::ToggleMaximize\)/)
  assert.match(bridge, /execute_sdk_window_command\(&crabpad_runtime::window::WindowCommand::StartDragging\)/)

  const entry = fs.readFileSync(path.join(root, 'crabpad.js'), 'utf8')
  assert.match(entry, /createWindowApi/)
  assert.match(entry, /createHostApi/)
  assert.match(entry, /globalThis\.crabpad\s*=/)
})

test('tool implementations have their own crate and product source contains only entry wrappers', () => {
  noDependency(metadata(), 'crabpad-tools', new Set(['crabpad']))
  moved('crabpad-tools/src/lib.rs', 'tools/mod.rs')
  assert.deepEqual(fs.readdirSync(path.join(root, 'backend/src')).sort(), ['bin', 'lib.rs', 'main.rs'])
})

test('console tools binary delegates to owning library without product business dependencies', () => {
  const data = metadata()
  const product = data.packages.find(item => item.name === 'crabpad')
  assert.ok(product)
  assert.deepEqual(product.dependencies.filter(item => item.kind === null).map(item => item.name).sort(),
    ['crabpad-host', 'crabpad-tools'])
  assert.ok(product.dependencies.some(item => item.name === 'crabpad-editor' && item.kind === 'dev'),
    'real shipped-language integration tests must retain the editor dependency')
  const source = fs.readFileSync(path.join(root, 'backend/src/bin/crabpad-tools.rs'), 'utf8').replace(/\r\n/g, '\n')
  assert.ok(source.includes('std::process::exit(crabpad_tools::main(std::env::args().skip(1)))'), 'crabpad-tools: owning-library entry missing')
  assert.equal(source.replace(/^\/\/.*$/gm, '').trim(),
    'fn main() {\n    std::process::exit(crabpad_tools::main(std::env::args().skip(1)))\n}')
  assert.equal(fs.existsSync(path.join(root, 'backend/src/bin/k0.rs')), false, 'legacy bin/k0.rs must stay retired')
  assert.match(fs.readFileSync(path.join(crates, 'crabpad-tools/src/golden.rs'), 'utf8'), /pub fn run_cli\(repo: &crate::Repo, args: &\[String\]\) -> i32/)
})

test('responsibility oracle rejects a product-source proxy in otherwise valid Cargo metadata', () => {
  const data = metadata()
  const item = data.packages.find(item => item.name === 'crabpad-editor')
  assert.ok(item)
  item.targets.find(target => target.kind.includes('lib')).src_path = path.join(root, 'backend/src/lib.rs')
  assert.throws(() => ownedLibrary(data, 'crabpad-editor'), /must compile its own source/)
})
