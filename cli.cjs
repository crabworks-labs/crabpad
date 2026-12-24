#!/usr/bin/env node
'use strict'
// CrabPad 业务应用的唯一命令入口：build / test / verify / package / bundle / release 全部转发给独立
// SDK 仓的 crabpad-sdk CLI；sdk:build 与 clean:sdk-cache 只是把它们在 SDK 仓里的等价命令转一次。
// 本仓库不再持有任何平行的构建、门禁或打包脚本。
// SDK 位置：默认同级目录 `../crabkit`（兼容回退 `../crabpad-sdk`），可用 CRABPAD_SDK_DIR 覆盖。

const { spawn } = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')

function resolveDefaultSdkRoot() {
  const preferred = path.resolve(__dirname, '..', 'crabkit')
  if (fs.existsSync(preferred)) return preferred
  const legacy = path.resolve(__dirname, '..', 'crabpad-sdk')
  return fs.existsSync(legacy) ? legacy : preferred
}

const SDK_ROOT = process.env.CRABPAD_SDK_DIR
  ? path.resolve(process.env.CRABPAD_SDK_DIR)
  : resolveDefaultSdkRoot()

// 直接执行的 SDK 脚本（子进程继承 stdio，SDK 自己负责日志与退出码）。
const SCRIPTS = {
  'sdk:build': ['cli/build-sdk.cjs', ['--sdk']],
  'clean:sdk-cache': ['build/clean-target.cjs', ['--all-sdk']],
}

function sdkEntry(relative) {
  const file = path.join(SDK_ROOT, ...relative.split('/'))
  if (!fs.existsSync(file)) throw new Error(`CrabKit SDK is missing: ${file}. Clone crabkit beside this repository or set CRABPAD_SDK_DIR.`)
  return file
}

function runScript(file, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [file, ...args], { stdio: 'inherit', env: process.env })
    child.on('error', reject)
    child.on('exit', code => resolve(code ?? 1))
  })
}

async function main(argv) {
  const [mode, ...rest] = argv
  const script = SCRIPTS[mode]
  if (script) return runScript(sdkEntry(script[0]), [...script[1], ...rest])
  const { main: runApplication } = require(sdkEntry('cli/crabpad-sdk.cjs'))
  return runApplication([mode === undefined ? 'release' : mode, ...rest])
}

if (require.main === module) {
  main(process.argv.slice(2)).then(code => { process.exitCode = code ?? 0 }).catch(error => {
    console.error(`crabpad: ${error.message}`)
    process.exitCode = error.code === 'MEMORY_BUDGET' ? 125 : error.code === 'RUN_DEADLINE' ? 124 : 1
  })
}

module.exports = { main, SDK_ROOT, SCRIPTS }
