// CrabPad 单一前端入口（双仓单轨定稿）：先注入 editor-shim（真定时器 /
// document / URL 桩 / __kb 编辑内核桥），再调 SDK mountNative 挂载真实
// App.vue 整壳与 menu/picker/dialog 浮层。
//
// 机制面（假 DOM、ops 通道、drainActs/takeOutbound/pushHost 传输、
// input/textarea/select 值面同步、keydown 冒泡、tap/outsidePointer、
// window/host API）全部内建在 `crabpad-sdk/runtime`（starter-runtime）；
// 本文件只保留业务面：
//   - Pinia 装配与「活动标签 model → 内核桥 tab.switch」同步
//   - 宿主探针（probeStore/probeUi/probeMeeting/probeFind/...）
//   - 确认弹窗 ask/esc、原生编辑回灌 setProps(nativeEdit)
//   - editor.action 转发（菜单「转为大写/小写/首字母大写」）
import './native/editor-shim.js'
import { watch } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import { mountNative } from 'crabpad-sdk/runtime'
import App from './App.vue'
import { msgState, confirmBox, settleMsgBox } from './msgbox'
import { useDocuments } from './stores/documents'
import { useSettings } from './stores/settings'
import { useUi } from './stores/ui'
import { useMeeting } from './meeting/store'
import { matchLines as matchLinesInText } from './find/engine'
import { sendSearchFile as sendSearchFileRaw } from './bridge/client'
import { bindOverlayTransport, menuOverlay, pickerOverlay, dialogOverlay } from './native/overlays'

// —— Pinia 单例（每 runtime 一份；主壳与浮层对话框共用装配钩子）——
let pinia: ReturnType<typeof createPinia> | null = null
function ensurePinia() {
  if (!pinia) {
    pinia = createPinia()
    setActivePinia(pinia)
  }
  return pinia
}

let mode = ''
let stopModelWatch: (() => void) | null = null

/** 探针赋值标量归一：宿主 call_str 只能传字符串，'null'/'true'/'-1' 按字面量
 *  解析成真正的 null/布尔/数字，其余原样（路径等含引号字符串不应被改写）。 */
function coerceScalar(v: any): any {
  if (typeof v !== 'string') return v
  if (v === 'null') return null
  if (v === 'undefined') return undefined
  if (v === 'true') return true
  if (v === 'false') return false
  if (/^-?\d+(\.\d+)?$/.test(v)) return Number(v)
  return v
}

mountNative(App, {
  // 定时器归 editor-shim：一次性定时器宿主逐帧 pump（__editorShimTick），
  // 循环定时器由业务节拍驱动——预览调度器不得覆盖这条产品策略。
  installTimers: false,
  // 产品外点收起链走物理边缘口径（控件本地 press 由 tap 链供给）
  physicalOutsideTap: true,
  setupApp(app: any, ctx: any) {
    app.use(ensurePinia())
    if (ctx.mode !== 'root') return
    mode = 'app-full'
    // 主壳同步：活动标签切到哪份 rope，宿主编辑视口就画哪份（单一 rope）。
    const docs = useDocuments()
    const stop = watch(
      () => docs.activeTab?.model,
      model => {
        if (model) ctx.act('tab.switch', JSON.stringify({ handle: (model as any).__kbHandle }))
      },
      { immediate: true },
    )
    stopModelWatch = () => stop()
  },
  overlays: {
    menu: (props: Record<string, any>) => menuOverlay(props),
    picker: (props: Record<string, any>) => pickerOverlay(props),
    dialog: (props: Record<string, any>) => dialogOverlay(props),
  },
  extendVline(ctx: any) {
    // 浮层组件的出站通道绑定（menu.item / picker.pick / menu.dismiss / ...）
    bindOverlayTransport({ act: ctx.act })
    // 编辑命令桥：shim 的 editor.getAction(id).run() → act → 宿主 run_editor_action
    ;(globalThis as any).__crabpadEditorAction = (id: string) => ctx.act('editor.action', String(id))
    // 卸载收尾：停掉「活动标签 → tab.switch」同步 watch
    ctx.onDispose(() => stopModelWatch?.())
    return {
      /** 宿主推送：目前只承载原生编辑回灌（nativeEdit），不计入 props 面 */
      setProps(json: string) {
        const edit = JSON.parse(json).nativeEdit
        if (edit) (globalThis as any).__crabpadNativeEdit(edit.handle, edit.revision)
        return ctx.shell.join()
      },
      /** 宿主动作：编辑区点击收菜单（真实链路归 App.vue 内部状态） */
      act(json: string) {
        const o = JSON.parse(json)
        if (o.name === 'ui.clickAway') ctx.act('ui.clickAway', '')
      },
      /** 宿主请求确认弹窗：confirmBox → settle 后回 act answer */
      ask(json: string) {
        const o = JSON.parse(json)
        confirmBox(o.message, { title: o.title, danger: o.danger === true }).then((ok: boolean) => {
          ctx.act('answer', JSON.stringify({ tag: o.tag, ok }))
        })
      },
      /** 宿主转发 Escape：未决弹窗按「取消」结算 */
      esc() {
        settleMsgBox(false)
      },
      /** 编辑器 shim 的一次性定时器泵（宿主每帧调用；has_fn('pumpTimers') 探测） */
      pumpTimers() {
        return typeof (globalThis as any).__editorShimTick === 'function' ? (globalThis as any).__editorShimTick() : 0
      },
      /** 距下一个待执行一次性定时器的真实毫秒；-1 = 无待办（零唤醒闸） */
      timerWaitMs() {
        return String(
          typeof (globalThis as any).__vlineTimerWaitMs === 'function' ? (globalThis as any).__vlineTimerWaitMs() : -1,
        )
      },
      /** 截图档：虚拟时钟前跳 + 排空到期链（帧序确定可复现） */
      advanceTimers(ms: string) {
        return String(
          typeof (globalThis as any).__vlineAdvanceTimers === 'function' ? (globalThis as any).__vlineAdvanceTimers(ms) : -1,
        )
      },
      /** 闸门/单测探针：排一个 ms 后自增的一次性定时器，证明通道真的会跑 */
      armProbeTimer(ms: string) {
        ;(globalThis as any).__vlineProbeTimer = 0
        ;(globalThis as any).setTimeout(() => {
          ;(globalThis as any).__vlineProbeTimer = ((globalThis as any).__vlineProbeTimer || 0) + 1
        }, Number(ms) || 0)
        return 'ok'
      },
      probeTimerCount() {
        return String((globalThis as any).__vlineProbeTimer || 0)
      },
      tick() {
        return typeof (globalThis as any).__editorShimTick === 'function' ? (globalThis as any).__editorShimTick() : 0
      },
      /** 冒烟对账（诊断面比 starter 基础版多业务态） */
      diag() {
        return JSON.stringify({
          mode,
          acts: ctx.shell.ACTS.length,
          outbound: ((globalThis as any).__vlineOut || []).length,
          listeners: ((globalThis as any).__vlineInHandlers || []).length,
          msgOpen: msgState.current !== null,
          error: ctx.shell.errs.error,
          warn: ctx.shell.errs.warn,
        })
      },
      // —— 以下为宿主驱动真实 store 的探针面（截图档 / 冒烟 / 回归）——

      probeStore(what: string) {
        try {
          const docs = useDocuments()
          const ui = useUi()
          const settings = useSettings()
          // setTheme（菜单批）：宿主约定单字符串参数，带参走 JSON——
          // probeStore('{"op":"setTheme","theme":"dark"}')。截图档的主题帧经宿主
          // settings_put 直写落盘/应用链，但前端 store 不感知 ⇒ naiveTheme 的
          // watchEffect 永远等不到播种（真实对话框保存会经 store.$patch 走到这）。
          if (what && what.startsWith('{"op":"setTheme"')) {
            const o = JSON.parse(what)
            settings.setTheme(String(o.theme || 'light') as any)
            return String(settings.editor.theme)
          }
          switch (what) {
            case 'tabs':
              return JSON.stringify(docs.tabs.map((t: any) => ({ id: t.id, title: t.title, dirty: t.dirty })))
            case 'count':
              return String(docs.tabs.length)
            // 标签**身份**探针：title 在 store 里是 undefined，count 也无法区分
            // 「打开的文件标签」与「newTab 造的空标签」——回归断言必须按路径对账
            case 'paths':
              return JSON.stringify(docs.tabs.map((t: any) => t.path))
            // 单一 rope 探针：前端**活动标签 model 的全文**（经 editor-shim →
            // __kb → 宿主 rope）。与宿主 Surface 文本比对即证「是否共用一份 rope」。
            case 'activeText':
              return docs.activeTab && docs.activeTab.model ? String(docs.activeTab.model.getValue()) : ''
            case 'activeUri':
              return docs.activeTab && docs.activeTab.model ? String(docs.activeTab.model.uri || '') : ''
            // 全部标签的 {path, uri, chars}（诊断：证明 file 标签的 model 有真 URI）
            case 'tabUris':
              return JSON.stringify(
                docs.tabs.map((t: any) => ({
                  path: t.path,
                  uri: t.model ? String(t.model.uri || '') : null,
                  chars: t.model ? String(t.model.getValue()).length : null,
                })),
              )
            case 'active':
              return JSON.stringify({ index: docs.activeIndex, id: docs.activeTab ? docs.activeTab.id : null })
            case 'theme':
              return String(settings.editor.theme)
            case 'settings':
              return JSON.stringify(settings.editor)
            case 'ui':
              return JSON.stringify({
                workspace: ui.workspaceVisible,
                preview: ui.previewVisible,
                find: ui.findPanelVisible,
              })
            case 'newTab':
              docs.newTab()
              return 'ok'
            // 关脏标签必须走真实确认框结算——这三条是 store 驱动链的收口判据。
            case 'closeActive':
              docs.closeTab(docs.activeIndex)
              return 'ok'
            case 'msgState':
              return JSON.stringify(
                msgState.current
                  ? { isConfirm: msgState.current.isConfirm === true, danger: msgState.current.danger === true }
                  : null,
              )
            case 'settleMsgYes':
              settleMsgBox(true)
              return 'ok'
            case 'hasModel':
              return String(!!(docs.activeTab && docs.activeTab.model))
            case 'modelLines':
              return String(docs.activeTab && docs.activeTab.model ? docs.activeTab.model.getLineCount() : -1)
            case 'kernelStats':
              return String((globalThis as any).__kb ? (globalThis as any).__kb.kernelStats() : 'none')
            default:
              if (what.startsWith('modelLine:')) {
                const m = docs.activeTab && docs.activeTab.model
                const line = Number(what.slice('modelLine:'.length)) || 1
                return m ? String(m.getLineContent(line)) : 'ERR: no model'
              }
              return 'null'
          }
        } catch (e: any) {
          return 'ERR: ' + String((e && e.message) || e)
        }
      },
      /** 按路径取标签 model 全文（断言不受「谁是活动标签」影响）。JSON 入参 {path} */
      probeTextOfPath(json: string) {
        try {
          const o = JSON.parse(String(json || '{}'))
          const docs = useDocuments()
          const want = String(o.path || '')
          const t = docs.tabs.find((x: any) => String(x.path || '') === want)
          return t && t.model ? String(t.model.getValue()) : ''
        } catch (e: any) {
          return 'ERR: ' + String((e && e.message) || e)
        }
      },
      /** 反向探针：前端写 model → 宿主 Surface 应立刻可见（同一份 rope）。
       *  JSON 入参 {op:'setValue'|'replace', text, start?, end?, path?} */
      probeWrite(json: string) {
        try {
          const o = JSON.parse(String(json || '{}'))
          const docs = useDocuments()
          const tab = o.path ? docs.tabs.find((x: any) => String(x.path || '') === String(o.path)) : docs.activeTab
          if (!tab || !tab.model) return 'ERR: no model'
          const m = tab.model
          if (o.op === 'replace') {
            m.applyEdits([{ range: { start: o.start, end: o.end }, text: String(o.text == null ? '' : o.text) }] as any)
          } else {
            m.setValue(String(o.text == null ? '' : o.text))
          }
          return 'ok'
        } catch (e: any) {
          return 'ERR: ' + String((e && e.message) || e)
        }
      },
      /** 直接驱动真实 store 的宿主打开链路（冒烟用：绕过文件对话框） */
      openFromHost(payloadJson: string) {
        try {
          const msg = JSON.parse(payloadJson)
          void useDocuments().openFromHost(msg)
          return 'ok'
        } catch (e: any) {
          return 'ERR: ' + String((e && e.message) || e)
        }
      },
      /** 直接驱动真实 ui store（冒烟用：打开设置/查找/预览等面板，不经 DOM 点击）。
       *  参数形态：'methodName' 或 '["methodName", arg]'。 */
      probeUi(method: string, arg?: string) {
        try {
          let name = method
          let value = arg
          if (typeof method === 'string' && method.trim().startsWith('[')) {
            const arr = JSON.parse(method)
            name = arr[0]
            value = arr.length > 1 ? arr[1] : undefined
          }
          const ui = useUi() as any
          if (typeof ui[name] === 'function') {
            ui[name](value)
            return 'ok'
          }
          if (name in ui) {
            ui[name] = coerceScalar(value)
            return 'ok'
          }
          return 'ERR: 无此成员 ' + name
        } catch (e: any) {
          return 'ERR: ' + String((e && e.message) || e)
        }
      },
      /** 会议域探针（截图档驱动真实 store 的会议首页/新建弹窗；宿主键入回读用 state） */
      probeMeeting(what: string) {
        try {
          const meeting = useMeeting() as any
          const ui = useUi() as any
          switch (what) {
            case 'open':
              ui.openMeetingMode()
              // 首页惰性视图：openMode 只拉数据，不强制切视图（会重进上次的工作台）
              meeting.view = 'list'
              return 'ok'
            case 'create':
              meeting.openCreateDialog()
              return String(meeting.createDialogOpen)
            case 'closeCreate':
              meeting.closeCreateDialog()
              return String(meeting.createDialogOpen)
            // 工作台空壳（不建会话、不写盘）：只切视图验两栏布局几何
            case 'workbench':
              meeting.closeCreateDialog()
              meeting.view = 'workbench'
              return 'ok'
            // 回编辑区（会议视图退出，映在下一帧）
            case 'list':
              meeting.view = 'list'
              return 'ok'
            case 'state':
              return JSON.stringify({
                view: meeting.view,
                create: meeting.createDialogOpen,
                title: meeting.title,
                project: meeting.project,
                participants: meeting.participants.map((p: any) => p.name),
              })
            default:
              return 'null'
          }
        } catch (e: any) {
          return 'ERR: ' + String((e && e.message) || e)
        }
      },
      /** 菜单编辑动作（大小写/注释/移动行）真实链路：documents.runEditorAction
       *  → shim getAction().run() → editor.action act → 宿主 run_editor_action。 */
      probeEditorAction(actionId: string) {
        try {
          useDocuments().runEditorAction(String(actionId))
          return 'ok'
        } catch (e: any) {
          return 'ERR: ' + String((e && e.message) || e)
        }
      },
      /** 直接驱动真实 settings store（冒烟用：改主题/字号/键位） */
      probeSettings(method: string, arg?: string) {
        try {
          const st = useSettings() as any
          if (typeof st[method] === 'function') {
            st[method](arg === '' ? undefined : arg)
            return 'ok'
          }
          if (arg !== undefined && method in st) {
            st[method] = coerceScalar(arg)
            return 'ok'
          }
          return 'null'
        } catch (e: any) {
          return 'ERR: ' + String((e && e.message) || e)
        }
      },
      /** 建测试标签（探针用）。newTab 是 async（await loadEditorApi）——
       *  建标签与写文本必须分两拍，故返回 'pending' 而非最终态。 */
      seedText() {
        try {
          useDocuments().newTab()
          return 'pending'
        } catch (e: any) {
          return 'ERR: ' + String((e && e.message) || e)
        }
      },
      /** 写文本到活动标签（seedText 的第二拍） */
      seedApply(text: string) {
        try {
          const tab = useDocuments().activeTab
          if (!tab) return 'ERR: 无标签'
          ;(tab as any).model.setValue(text)
          return 'ok'
        } catch (e: any) {
          return 'ERR: ' + String((e && e.message) || e)
        }
      },
      /** 真实 find 引擎 / 查找桥命令探针（走真实 ui/src/find/engine 与 bridge/client） */
      probeFind(what: string) {
        try {
          const docs = useDocuments()
          switch (what) {
            case 'matchLines': {
              const tab = docs.activeTab
              if (!tab) return 'ERR: 无活动标签'
              const text = (tab as any).model.getValue()
              if (typeof text !== 'string') return 'ERR: model 文本非字符串'
              // FindCondition 形状 { id, connector, rule, text, caseSensitive }；matchLines 返回 0-based 下标
              const conditions = [{ id: 'probe', connector: null, rule: 'contains', text: '匹配', caseSensitive: false }] as any
              return JSON.stringify(matchLinesInText(conditions, text.split('\n')))
            }
            case 'sendSearchFile': {
              sendSearchFileRaw(1, 'C:\\demo\\big.log', 'UTF-8', [
                { connector: null, rule: 'contains', text: 'x', caseSensitive: false },
              ])
              return 'ok'
            }
            default:
              return 'null'
          }
        } catch (e: any) {
          return 'ERR: ' + String((e && e.message) || e)
        }
      },
    }
  },
})

