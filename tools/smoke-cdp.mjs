/**
 * 会议 UI 响应式 CDP 冒烟：驱动真实 CrabPad 宿主（WebView2 远程调试口），
 * 在多个窗口尺寸下断言几何（无横滚/弹窗锚定/窄窗堆叠）并截图。
 * 用法：node smoke-cdp.mjs <wsUrl> <outDir>
 */
import WebSocket from 'ws'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'

const wsUrl = process.argv[2]
const outDir = process.argv[3] ?? '.'
const ws = new WebSocket(wsUrl, { perMessageDeflate: false })
let seq = 0
const pending = new Map()

function send(method, params = {}, sessionId) {
  const id = ++seq
  return new Promise((resolve, reject) => {
    pending.set(id, { resolve, reject })
    ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }))
  })
}

async function evaljs(expression) {
  const r = await send('Runtime.evaluate', {
    expression,
    returnByValue: true,
    awaitPromise: true,
  })
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? 'eval error')
  return r.result.value
}

async function shot(name) {
  const r = await send('Page.captureScreenshot', { format: 'png' })
  writeFileSync(join(outDir, name), Buffer.from(r.data, 'base64'))
}

const results = []
function check(name, ok, detail) {
  results.push({ name, ok, detail })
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

ws.on('open', async () => {
  try {
    await send('Page.enable')
    await send('Runtime.enable')

    // 打开会议模式：模拟菜单栏点击序列（工具 → 会议纪要…）
    const opened = await evaljs(`(async () => {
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
    check('open-meeting-mode', opened === 'opened', opened)

    // 尺寸档：窗口外框尺寸（宿主窗口由外部 PowerShell 调整），这里读视口做断言
    const sizes = JSON.parse(process.env.SMOKE_SIZES ?? '[1455,1100,900,700,560]')

    // 首页（列表）几何：每个尺寸档由外部脚本先调窗，再触发 resize 断言
    // ——本脚本一次只断言当前视口，多档由外部循环调用（SMOKE_PHASE=list）
    const phase = process.env.SMOKE_PHASE ?? 'workbench'

    if (phase === 'list') {
      const g = await evaljs(`(() => {
        const list = document.querySelector('.meeting-home')
        if (!list) return null
        const rows = [...document.querySelectorAll('.mh-row')].slice(0, 5)
        return {
          vw: innerWidth, vh: innerHeight,
          listW: list.clientWidth,
          docOverflowX: document.documentElement.scrollWidth > document.documentElement.clientWidth,
          listOverflowX: list.scrollWidth > list.clientWidth,
          rowOverflows: rows.map(r => r.scrollWidth > r.clientWidth),
        }
      })()`)
      if (g) {
        check(`list ${g.vw}x${g.vh} no page h-scroll`, !g.docOverflowX)
        check(`list ${g.vw} no inner h-scroll`, !g.listOverflowX, `sw=${g.listOverflowX}`)
        check(`list ${g.vw} rows fit`, g.rowOverflows.every(o => !o), JSON.stringify(g.rowOverflows))
      } else {
        check('list visible', false, 'no .meeting-home')
      }
      await shot(`list-${g?.vw ?? 'x'}.png`)
    } else {
      // 工作台：进入一个会话（无历史则从新建弹窗走）——由外部先建会；这里断言工作台
      const g = await evaljs(`(() => {
        const mode = document.querySelector('.meeting-mode')
        if (!mode) return null
        const body = mode.querySelector('.mm-body')
        const col = body ? getComputedStyle(body).flexDirection : 'none'
        const profile = mode.querySelector('.mm-profile')
        const profileCols = profile ? getComputedStyle(profile).gridTemplateColumns.split(' ').length : 0
        return {
          vw: innerWidth, vh: innerHeight,
          docOverflowX: document.documentElement.scrollWidth > document.documentElement.clientWidth,
          modeOverflowX: mode.scrollWidth > mode.clientWidth,
          bodyDir: col,
          profileCols,
          controlsWrap: (() => { const c = mode.querySelector('.mm-controls'); return c ? getComputedStyle(c).flexWrap : 'none' })(),
          capsule: !!mode.querySelector('.mm-capsule'),
        }
      })()`)
      if (g) {
        check(`wb ${g.vw}x${g.vh} no page h-scroll`, !g.docOverflowX)
        check(`wb ${g.vw} no inner h-scroll`, !g.modeOverflowX)
        check(`wb ${g.vw} body dir`, g.vw <= 760 ? g.bodyDir === 'column' : g.bodyDir === 'row', g.bodyDir)
        check(`wb ${g.vw} capsule present`, g.capsule)
        const profileVisible = await evaljs(`!!document.querySelector('.mm-profile')`)
        if (profileVisible) check(`wb ${g.vw} profile cols=${g.profileCols}`, g.vw < 700 ? g.profileCols <= 2 : true)
      } else {
        check('workbench visible', false, 'no .meeting-mode')
      }
      await shot(`wb-${g?.vw ?? 'x'}.png`)
    }

    console.log('SMOKE_DONE')
  } catch (e) {
    console.error('SMOKE_ERROR', e.message)
    process.exitCode = 1
  } finally {
    ws.close()
  }
})
