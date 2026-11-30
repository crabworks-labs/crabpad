#!/usr/bin/env node
'use strict'
// 默认保留最新产物与闸门输入；--all 清空编译产物。证据须先搬出选定 target。
// 相对 CARGO_TARGET_DIR 相对仓库根，链接与源码目录在任何删除之前拒绝。
const fs = require('node:fs')
const path = require('node:path')
const { resolveSdkBuildPaths, resolveApplicationBuildPaths, assertPlainTree } = require('../lib/build-paths.cjs')
const ROOT = path.resolve(__dirname, '../../../..')
const KEEP = ['release', 'bundles', 'webref', 'layoutref', 'native-styles.json', '.rustc_info.json', 'cachedir.tag']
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
  for (let current = target; ; current = path.dirname(current)) {
    if (!ordinary(current).isDirectory()) throw new Error(`构建目录不是目录：${current}`)
    if (path.dirname(current) === current) break
  }
  for (const key of ['CRABPAD_WEBREF_BROWSER_RESULTS', 'CRABPAD_LAYOUT_BROWSER_RESULTS']) {
    if (!env[key]) continue
    const file = path.resolve(root, env[key])
    if (inside(target, file) && fs.existsSync(file)) throw new Error(`采集输入不可清理：${key}=${file}`)
  }
  const selected = fs.readdirSync(target).filter(name => !keep.has(name.toLowerCase()))
  for (const name of selected) inspectTree(path.join(target, name))
  return selected
}

function resetTarget(root, env, scope) {
  const target = scope === 'sdk' ? resolveSdkBuildPaths(root, env).target : targetDirectory(root, env)
  const selected = inspectRemovableEntries(root, env, target, new Set())
  if (selected === null) return
  fs.rmSync(target, { recursive: true })
  console.log(`clean-target: ${target} 已清理 ${selected.length} 项`)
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
module.exports = { cleanTarget, resetTarget, targetDirectory }
if (require.main === module) {
  try {
    const args = process.argv.slice(2)
    const [mode] = args
    if (args.length > 1 || (args.length === 1 && !['--all', '--check-only', '--fresh-app', '--fresh-sdk'].includes(mode))) {
      throw new Error('用法：node packages/crabpad-sdk/crabpad/build/clean-target.cjs [--all | --check-only | --fresh-app | --fresh-sdk]')
    }
    if (mode === '--fresh-app' || mode === '--fresh-sdk') {
      resetTarget(ROOT, process.env, mode === '--fresh-app' ? 'app' : 'sdk')
    } else {
      process.exitCode = cleanTarget(ROOT, process.env, mode === '--all', mode === '--check-only').errors ? 1 : 0
    }
  } catch (error) { console.error(`clean-target: ${error.message}`); process.exitCode = 1 }
}
