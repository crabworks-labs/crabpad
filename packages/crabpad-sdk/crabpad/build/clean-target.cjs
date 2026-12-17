#!/usr/bin/env node
'use strict'
// 默认保留最新产物与闸门输入；--all 清空编译产物；--fresh-sdk 保留 Cargo 缓存（见 KEEP_SDK）。证据须先搬出选定 target。
// 相对 CARGO_TARGET_DIR 相对仓库根，链接与源码目录在任何删除之前拒绝。
const fs = require('node:fs')
const path = require('node:path')
const { resolveSdkBuildPaths, resolveApplicationBuildPaths, assertPlainTree } = require('../lib/build-paths.cjs')
const ROOT = path.resolve(__dirname, '../../../..')
const KEEP = ['release', 'bundles', 'webref', 'layoutref', 'native-styles.json', 'ui-metafile.json', '.rustc_info.json', 'cachedir.tag']
const CAPTURE_NAMES = new Set(['capture-manifest.json', 'browser-results.json', 'layout-results.json', 'crabpad-check-handoff.json'])

function inside(root, file) {
  const relative = path.relative(root, file)
  return relative !== '..' && !relative.startsWith('..' + path.sep) && !path.isAbsolute(relative)
}
function targetDirectory(root, env) {
  return resolveApplicationBuildPaths(root, '', env).target
}
function ordinary(file) {
  const stat = fs.lstatSync(file)
  if (stat.isSymbolicLink() || !stat.isDirectory() && !stat.isFile()) {
    throw new Error(`构建目录含链接或非普通文件，拒绝递归删除：${file}`)
  }
  return stat
}
function inspectTree(file) {
  if (ordinary(file).isDirectory()) {
    for (const name of fs.readdirSync(file)) inspectTree(path.join(file, name))
  } else if (CAPTURE_NAMES.has(path.basename(file).toLowerCase())) {
    throw new Error(`采集输入不可清理：${file}；请保全原件或选择全新的 target，不会迁移或重用旧图`)
  }
}
function inspectRemovableEntries(root, env, target, keep) {
  if (!fs.existsSync(target)) {
    assertPlainTree(target)
    return null
  }
  // The deletion root itself must be an ordinary directory (never a junction: removing it would
  // drop the link, following it would delete the referenced tree); its ancestors are the user's
  // filesystem and are not re-validated.
  if (!ordinary(target).isDirectory()) throw new Error(`构建目录不是目录：${target}`)
  for (const key of ['CRABPAD_WEBREF_BROWSER_RESULTS', 'CRABPAD_LAYOUT_BROWSER_RESULTS']) {
    if (!env[key]) continue
    const file = path.resolve(root, env[key])
    if (inside(target, file) && fs.existsSync(file)) throw new Error(`采集输入不可清理：${key}=${file}`)
  }
  const selected = fs.readdirSync(target).filter(name => !keep.has(name.toLowerCase()))
  for (const name of selected) inspectTree(path.join(target, name))
  return selected
}

// A fresh SDK build keeps Cargo's caches so unchanged dependencies are not rebuilt from zero:
// release/ holds the workspace build and dependency artifacts, tools-tests/ the Node-side test
// compilation. Cargo's own fingerprints still rebuild any workspace crate whose sources changed.
// Everything else under the target (bundles, tmp, verify, isolated test targets) is removed.
const KEEP_SDK = Object.freeze(['release', 'tools-tests', '.rustc_info.json', 'cachedir.tag'])

const HASHED_ARTIFACT = /^(.+)-([0-9a-f]{16})\.(exe|rlib|rmeta|pdb|d|lib|dll)$/i

// Cargo never deletes older content-hashed artifacts in deps/, so release/ and tools-tests/
// accumulate gigabytes of stale .exe/.rlib generations across builds. Keep only the newest
// generation per (stem, ext) inside each deps/ directory.
function pruneStaleCargoArtifacts(target) {
  if (!fs.existsSync(target)) return { removed: 0, freedBytes: 0 }
  const depsDirs = [path.join(target, 'release', 'deps')]
  const toolsTests = path.join(target, 'tools-tests')
  if (fs.existsSync(toolsTests) && ordinary(toolsTests).isDirectory()) {
    for (const entry of fs.readdirSync(toolsTests, { withFileTypes: true })) {
      if (!entry.isDirectory() || entry.isSymbolicLink()) continue
      for (const profile of ['release', 'debug']) {
        depsDirs.push(path.join(toolsTests, entry.name, profile, 'deps'))
      }
    }
  }
  let removed = 0
  let freedBytes = 0
  for (const dir of depsDirs) {
    if (!fs.existsSync(dir)) continue
    if (!ordinary(dir).isDirectory()) continue
    const groups = new Map()
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      if (!entry.isFile() || entry.isSymbolicLink()) continue
      const match = HASHED_ARTIFACT.exec(entry.name)
      if (!match) continue
      const full = path.join(dir, entry.name)
      const stat = fs.lstatSync(full)
      const key = `${match[1].toLowerCase()}.${match[3].toLowerCase()}`
      if (!groups.has(key)) groups.set(key, [])
      groups.get(key).push({ full, mtimeMs: stat.mtimeMs, size: stat.size })
    }
    for (const items of groups.values()) {
      if (items.length <= 1) continue
      items.sort((a, b) => b.mtimeMs - a.mtimeMs || b.full.localeCompare(a.full))
      for (const stale of items.slice(1)) {
        try {
          fs.rmSync(stale.full, { force: true })
          removed += 1
          freedBytes += stale.size
        } catch {}
      }
    }
  }
  return { removed, freedBytes }
}

function resetTarget(root, env, scope) {
  const target = scope === 'sdk' || scope === 'sdk-all' ? resolveSdkBuildPaths(root, env).target : targetDirectory(root, env)
  const keep = new Set(scope === 'sdk' ? KEEP_SDK.map(name => name.toLowerCase()) : [])
  const selected = inspectRemovableEntries(root, env, target, keep)
  if (selected === null) return
  // Links and protected capture files in the removable set were rejected above; the kept
  // caches must themselves be ordinary entries.
  for (const name of keep.size ? fs.readdirSync(target) : []) {
    if (keep.has(name.toLowerCase())) ordinary(path.join(target, name))
  }
  if (!keep.size) {
    fs.rmSync(target, { recursive: true })
    console.log(`clean-target: ${target} 已清理 ${selected.length} 项`)
    return
  }
  for (const name of selected) fs.rmSync(path.join(target, name), { recursive: true, force: true })
  const pruned = pruneStaleCargoArtifacts(target)
  const pruneNote = pruned.removed ? `，修剪旧哈希产物 ${pruned.removed} 个（${(pruned.freedBytes / 1048576).toFixed(1)} MB）` : ''
  console.log(`clean-target: ${target} 已清理 ${selected.length} 项，保留 Cargo 缓存 ${[...keep].join('/')}${pruneNote}`)
}

function cleanTarget(root = ROOT, env = process.env, all = false, checkOnly = false) {
  const target = targetDirectory(root, env)
  const keep = new Set(checkOnly ? [] : all ? ['.rustc_info.json', 'cachedir.tag'] : KEEP)
  const selected = inspectRemovableEntries(root, env, target, keep)
  if (selected === null) console.log(`clean-target: 构建目录不存在，无需清理：${target}`)
  if (selected === null || checkOnly) return { target, removed: [], errors: 0 }
  const removed = []
  let errors = 0
  for (const name of selected) {
    try {
      fs.rmSync(path.join(target, name), { recursive: true, force: true })
      removed.push(name)
    } catch (error) {
      errors++
      console.error(`clean-target: 无法删除 ${name}: ${error.message}`)
    }
  }
  console.log(`clean-target: target=${target} 已清理 ${removed.length} 项${all ? '（--all 含 release/bundles）' : '（保留 release/bundles/闸门输入）'}${removed.length ? '：\n  ' + removed.join('\n  ') : ''}`)
  if (errors) console.error(`clean-target: ${errors} 项删除失败；请关闭占用进程后重跑`)
  return { target, removed, errors }
}
module.exports = { cleanTarget, resetTarget, targetDirectory, pruneStaleCargoArtifacts }
if (require.main === module) {
  try {
    const args = process.argv.slice(2)
    const [mode] = args
    if (args.length > 1 || (args.length === 1 && !['--all', '--check-only', '--fresh-app', '--fresh-sdk', '--all-sdk'].includes(mode))) {
      throw new Error('用法：node packages/crabpad-sdk/crabpad/build/clean-target.cjs [--all | --check-only | --fresh-app | --fresh-sdk | --all-sdk]')
    }
    if (mode === '--fresh-app' || mode === '--fresh-sdk' || mode === '--all-sdk') {
      resetTarget(ROOT, process.env, mode === '--fresh-app' ? 'app' : mode === '--all-sdk' ? 'sdk-all' : 'sdk')
    } else {
      process.exitCode = cleanTarget(ROOT, process.env, mode === '--all', mode === '--check-only').errors ? 1 : 0
    }
  } catch (error) { console.error(`clean-target: ${error.message}`); process.exitCode = 1 }
}
