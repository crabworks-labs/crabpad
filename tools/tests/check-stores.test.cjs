// Run directly: node tools/tests/check-stores.test.cjs
// VM executes the real checker with injected esbuild failures; no child process.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const test = require('node:test')
const { format } = require('node:util')
const vm = require('node:vm')

const scriptPath = path.resolve(__dirname, '..', 'check-stores.cjs')
const source = fs.readFileSync(scriptPath, 'utf8')

function runBuildFailure(error, toolsDir = path.dirname(scriptPath), passthrough = false) {
  const exitSignal = Symbol('process.exit')
  const result = { exitCodes: [], requiredPaths: [], builds: [], output: [] }
  const context = {
    __dirname: toolsDir,
    __filename: path.join(toolsDir, 'check-stores.cjs'),
    require(id) {
      if (id === 'path') return path
      if (id === 'fs') return {}
      result.requiredPaths.push(id)
      return {
        buildSync(options) {
          result.builds.push(options)
          throw error
        },
      }
    },
    console: passthrough ? console : { log: (...args) => result.output.push(format(...args)) },
    process: {
      cwd: () => path.parse(toolsDir).root,
      exit(code) {
        if (passthrough) process.exit(code)
        result.exitCodes.push(code)
        throw exitSignal
      },
    },
  }
  try {
    vm.runInNewContext(source, context, { filename: scriptPath })
    assert.fail('checker must stop after a failed build')
  } catch (caught) {
    if (caught !== exitSignal) throw caught
  }
  result.output = result.output.join('\n')
  assert.deepEqual(result.exitCodes, [1], 'a failed build must exit nonzero')
  return result
}

function spawnError() {
  const error = new Error('worker process creation denied')
  error.code = 'EPERM'
  error.stack = 'Error: worker process creation denied\n    at startService (esbuild-stub.cjs:12:3)'
  return error
}

if (process.argv.includes('--emit-build-failure')) {
  console.log('Injected esbuild error (no child process is started)')
  runBuildFailure(spawnError(), path.dirname(scriptPath), true)
} else {
  test('esbuild is resolved from this worktree, not the main checkout', () => {
    const result = runBuildFailure(spawnError())
    const expectedUi = path.resolve(__dirname, '..', '..', 'ui')
    assert.deepEqual(result.requiredPaths, [path.join(expectedUi, 'node_modules', 'esbuild')])
  })

  // 融合后（2026-10-19）工具直接位于 <repo>/tools/：ui 就在上一级，不再有 gui/ 这一层。
  test('store source and nodePaths follow the script directory after relocation', () => {
    const worktree = path.join(path.parse(__dirname).root, 'isolated checkout', '.worktrees', 'branch test')
    const toolsDir = path.join(worktree, 'tools')
    const result = runBuildFailure(spawnError(), toolsDir)
    const expectedUi = path.join(worktree, 'ui')
    const options = result.builds[0]
    const expectedSource = path.join(expectedUi, 'src', 'stores', 'documents.ts').replace(/\\/g, '/')
    assert.ok(options.stdin.contents.includes(`'${expectedSource}'`), options.stdin.contents)
    assert.deepEqual(Array.from(options.nodePaths), [path.join(expectedUi, 'node_modules')])
    assert.equal(options.stdin.resolveDir, toolsDir)
  })

  test('an error without esbuild errors retains its message, code and stack', () => {
    const error = spawnError()
    const result = runBuildFailure(error)
    for (const detail of [error.message, error.code, error.stack]) {
      assert.ok(result.output.includes(detail), `missing ${detail} in ${result.output}`)
    }
  })

  test('an empty esbuild errors array does not hide the original diagnostics', () => {
    const error = Object.assign(spawnError(), { errors: [] })
    const result = runBuildFailure(error)
    for (const detail of [error.message, error.code, error.stack]) {
      assert.ok(result.output.includes(detail), `missing ${detail} in ${result.output}`)
    }
  })

  test('structured esbuild errors remain visible and fail the checker', () => {
    const error = Object.assign(new Error('Build failed with 2 errors'), {
      errors: [{ text: 'Expected ";" but found "}"' }, { text: 'Could not resolve "pinia"' }],
    })
    const result = runBuildFailure(error)
    for (const detail of error.errors) assert.ok(result.output.includes(detail.text), result.output)
  })

  test('a non-Error throw still emits a diagnostic and exits nonzero', () => {
    const result = runBuildFailure('deliberate build failure')
    assert.ok(result.output.includes('deliberate build failure'), result.output)
  })
}
