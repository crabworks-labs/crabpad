/**
 * 多尺寸矩阵冒烟：CDP 设备模拟逐档缩视口，list/workbench 两相位几何断言 + 截图。
 * 用法：node smoke-matrix.mjs <wsUrl> <outDir>
 */
import WebSocket from 'ws'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'

const wsUrl = process.argv[2]
const outDir = process.argv[3] ?? '.'
const ws = new WebSocket(wsUrl, { perMessageDeflate: false })
let seq = 0
const pending = new Map()

function send(method, params = {}) {
  const id = ++seq
  return new Promise((resolve, reject) => {
    pending.set(id, { resolve, reject })
    ws.send(JSON.stringify({ id, method, params }))
  })
}

async function evaljs(expression) {
  const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true })
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? 'eval error')
  return r.result.value
}

async function shot(name) {
  const r = await send('Page.captureScreenshot', { format: 'png' })
  writeFileSync(join(outDir, name), Buffer.from(r.data, 'base64'))
}

const results = []
function check(name, ok, detail) {
  results.push({ name, ok })
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ' :: ' + detail : ''}`)
}

ws.on('message', (data) => {
  const msg = JSON.parse(data.toString())
  if (msg.id && pending.has(msg.id)) {
    const p = pending.get(msg.id)
    pending.delete(msg.id)
    if (msg.error) p.reject(new Error(msg.error.message))
    else p.resolve(msg.result)
  }
})

const SIZES = [[1455, 975], [1200, 800], [900, 700], [740, 700], [560, 620]]

async function openMeeting() {
  await evaljs(`(async () => {
    const close = [...document.querySelectorAll('button')].find(b => b.textContent.includes('退出会议'))
    if (close) { close.click(); await new Promise(r => setTimeout(r, 200)) }
    const btns = [...document.querySelectorAll('button')]
    const tools = btns.find(b => b.textContent.trim() === '工具')
    if (!tools) return 'no-tools'
    tools.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }))
    tools.click()
    await new Promise(r => setTimeout(r, 200))
    const item = [...document.querySelectorAll('button')].find(b => b.textContent.includes('会议纪要'))
    if (!item) return 'no-item'
    item.click()
    await new Promise(r => setTimeout(r, 300))
    return 'opened'
  })()`)
}

ws.on('open', async () => {
  try {
    await send('Page.enable')
    await send('Runtime.enable')
    check('open-meeting', (await openMeeting()) === 'opened')

    for (const [w, h] of SIZES) {
      await send('Emulation.setDeviceMetricsOverride', {
        width: w, height: h, deviceScaleFactor: 0, mobile: false,
      })
      await new Promise((r) => setTimeout(r, 350))

      // list 相位断言
      const list = await evaljs(`(() => {
        const el = document.querySelector('.meeting-home')
        if (!el) return null
        const rows = [...document.querySelectorAll('.mh-row')]
        return {
          vw: innerWidth,
          docOX: document.documentElement.scrollWidth > document.documentElement.clientWidth,
          listOX: el.querySelector('.mh-list')?.scrollWidth > el.querySelector('.mh-list')?.clientWidth,
          rowOX: rows.some(r => r.scrollWidth > r.clientWidth + 1),
        }
      })()`)
      if (list) {
        check(`[${w}] list no page h-scroll`, !list.docOX)
        check(`[${w}] list no inner h-scroll`, !list.listOX)
        check(`[${w}] list rows fit`, !list.rowOX)
      }

      // 新建弹窗（顶部锚定 + 无横滚）
      await evaljs(`(async () => {
        const b = [...document.querySelectorAll('button')].find(x => x.textContent.includes('新建会议'))
        if (b) b.click()
        await new Promise(r => setTimeout(r, 250))
      })()`)
      const dlg = await evaljs(`(() => {
        const mask = document.querySelector('.mcd-mask')
        if (!mask) return null
        const d = mask.querySelector('.mcd-dialog')
        const r = d.getBoundingClientRect()
        return {
          top: r.top, vh: innerHeight,
          dlgOX: d.scrollWidth > d.clientWidth,
          anchored: r.top >= 30 && r.top <= innerHeight * 0.35,
        }
      })()`)
      if (dlg) {
        check(`[${w}] dialog top-anchored`, dlg.anchored, `top=${Math.round(dlg.top)} vh=${dlg.vh}`)
        check(`[${w}] dialog no h-scroll`, !dlg.dlgOX)
        await shot(`dialog-${w}.png`)
      }
      await evaljs(`(async () => {
        const c = [...document.querySelectorAll('.mcd-foot button')].find(x => x.textContent.includes('取消'))
        if (c) c.click()
        await new Promise(r => setTimeout(r, 200))
      })()`)

      // workbench 相位：新建并进入（保存并开始）
      await evaljs(`(async () => {
        const b = [...document.querySelectorAll('button')].find(x => x.textContent.includes('新建会议'))
        if (b) b.click()
        await new Promise(r => setTimeout(r, 250))
        const title = document.querySelector('.mcd-body input[label], .mcd-body label:nth-of-type(2) input') ??
          [...document.querySelectorAll('.mcd-body input')][1]
        if (title) {
          title.value = '矩阵冒烟'
          title.dispatchEvent(new Event('input', { bubbles: true }))
        }
        await new Promise(r => setTimeout(r, 100))
        const go = [...document.querySelectorAll('.mcd-foot button')].find(x => x.textContent.includes('保存并开始'))
        if (go) go.click()
        await new Promise(r => setTimeout(r, 400))
      })()`)
      const wb = await evaljs(`(() => {
        const mode = document.querySelector('.meeting-mode')
        if (!mode) return null
        const body = mode.querySelector('.mm-body')
        return {
          vw: innerWidth,
          docOX: document.documentElement.scrollWidth > document.documentElement.clientWidth,
          modeOX: mode.scrollWidth > mode.clientWidth,
          dir: body ? getComputedStyle(body).flexDirection : '?',
          capsule: !!mode.querySelector('.mm-capsule'),
        }
      })()`)
      if (wb) {
        check(`[${w}] wb no page h-scroll`, !wb.docOX)
        check(`[${w}] wb no inner h-scroll`, !wb.modeOX)
        check(`[${w}] wb dir=${wb.dir}`, w <= 760 ? wb.dir === 'column' : wb.dir === 'row', `dir=${wb.dir}`)
        check(`[${w}] wb capsule`, wb.capsule)
        await shot(`wb-${w}.png`)
      } else {
        check(`[${w}] workbench`, false, 'no .meeting-mode（可能未进入）')
        await shot(`fail-${w}.png`)
      }

      // 返回列表，准备下一档
      await evaljs(`(async () => {
        const back = [...document.querySelectorAll('button')].find(x => x.textContent.includes('返回列表'))
        if (back) back.click()
        await new Promise(r => setTimeout(r, 300))
      })()`)
    }

    console.log('MATRIX_DONE ' + JSON.stringify({ pass: results.filter(r => r.ok).length, fail: results.filter(r => !r.ok).length }))
  } catch (e) {
    console.error('MATRIX_ERROR', e.message)
    process.exitCode = 1
  } finally {
    ws.close()
  }
})
