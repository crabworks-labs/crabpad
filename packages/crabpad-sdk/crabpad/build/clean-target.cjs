#!/usr/bin/env node
'use strict'
// 默认保留最新产物与闸门输入；--all 清空编译产物。证据须先搬出选定 target。
// 相对 CARGO_TARGET_DIR 相对仓库根，链接与源码目录在任何删除之前拒绝。
const fs = require('node:fs')
const path = require('node:path')
const { PROTECTED_SOURCE_DIRS } = require('../lib/build-paths.cjs')
const ROOT = path.resolve(__dirname, '../../../..')
const KEEP = ['sdk', 'app', 'release', 'bundles', 'webref', 'layoutref', 'native-styles.json', '.rustc_info.json', 'CACHEDIR.TAG']
const CAPTURE_NAMES = new Set(['capture-manifest.json', 'browser-results.json', 'layout-results.json', 'crabpad-check-handoff.json'])

function inside(root, file) {
  const relative = path.relative(root, file)
  return relative !== '..' && !relative.startsWith('..' + path.sep) && !path.isAbsolute(relative)
}
function targetDirectory(root, env) {
  root = path.resolve(root)
  const target = path.resolve(root, env.CARGO_TARGET_DIR || 'target')
  if (target === path.parse(target).root || inside(target, root)
      || PROTECTED_SOURCE_DIRS.some(name => inside(path.join(root, name), target))) {
    throw new Error(`构建目录不能覆盖仓库、源码或磁盘根：${target}`)
  }
  return target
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
function cleanTarget(root = ROOT, env = process.env, all = false, checkOnly = false) {
  const target = targetDirectory(root, env)
  if (!fs.existsSync(target)) {
    console.log(`clean-target: 构建目录不存在，无需清理：${target}`)
    return { target, removed: [], errors: 0 }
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
  const keep = new Set(checkOnly ? [] : all ? ['.rustc_info.json', 'CACHEDIR.TAG'] : KEEP)
  const selected = fs.readdirSync(target).filter(name => !keep.has(name))
  for (const name of selected) inspectTree(path.join(target, name))
  if (checkOnly) return { target, removed: [], errors: 0 }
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
module.exports = { cleanTarget, targetDirectory }
if (require.main === module) {
  try {
    const args = process.argv.slice(2)
    if (args.length > 1 || args.some(arg => !['--all', '--check-only'].includes(arg))) throw new Error('用法：node packages/crabpad-sdk/crabpad/build/clean-target.cjs [--all | --check-only]')
    process.exitCode = cleanTarget(ROOT, process.env, args[0] === '--all', args[0] === '--check-only').errors ? 1 : 0
  } catch (error) { console.error(`clean-target: ${error.message}`); process.exitCode = 1 }
}
