#!/usr/bin/env node
'use strict'
// target/ 清理工具（2026-11-19 起）：target 只保留最新编译产物与 bundles，
// 测试证据/批次目录/临时 scratch 一律清理（可再生产物不留在 target）。
//
// 用法：
//   node tools/clean-target.cjs          # 默认：保留 release + bundles + 样式报告，清其余
//   node tools/clean-target.cjs --all    # 全清（连 release/bundles 也删；下次构建全量重编）
//
// 保留清单口径：
//   release/            最新 release 产物（crabpad/crabpad-tools/k0 exe + 依赖增量缓存）
//   bundles/            最新五档 bundle + assets.manifest.json（verify 闸门与运行必需）
//   webref/ layoutref/  闸门消费的孪生/布局构建产物（build-webref/build-layoutref 输出）
//   native-styles.json  styles 命令报告（verify 的 coverage-sheet 直接消费，无独立重跑步骤）
//   .rustc_info.json / CACHEDIR.TAG   cargo 元数据
const fs = require('node:fs')
const path = require('node:path')
const ROOT = path.resolve(__dirname, '..')
const TARGET = path.join(ROOT, 'target')
const ALL = process.argv.includes('--all')
if (!fs.existsSync(TARGET)) {
  console.log('clean-target: target/ 不存在，无需清理')
  process.exit(0)
}
const KEEP_NAMES = ALL
  ? new Set(['.rustc_info.json', 'CACHEDIR.TAG'])
  : new Set(['release', 'bundles', 'webref', 'layoutref', 'native-styles.json', '.rustc_info.json', 'CACHEDIR.TAG'])
const removed = []
let errors = 0
for (const entry of fs.readdirSync(TARGET, { withFileTypes: true })) {
  if (KEEP_NAMES.has(entry.name)) continue
  const item = path.join(TARGET, entry.name)
  try {
    fs.rmSync(item, { recursive: true, force: true })
    removed.push(entry.name)
  } catch (error) {
    errors++
    console.error(`clean-target: 无法删除 ${entry.name}: ${error.message}`)
  }
}
console.log(`clean-target: 已清理 ${removed.length} 项${ALL ? '（--all 含 release/bundles）' : '（保留 release/bundles/样式报告）'}${removed.length ? '：\n  ' + removed.join('\n  ') : ''}`)
if (errors) {
  console.error(`clean-target: ${errors} 项删除失败（常见原因：360/杀软锁定或进程占用；先暂停防护或关闭占用进程后重跑）`)
  process.exit(1)
}
