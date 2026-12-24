/**
 * 文档标签页 store：标签数据（含编辑器 model）+ 激活态 + 打开/关闭/保存流转。
 * model 用 markRaw 存储（避免 Vue 代理包裹编辑器内部对象）；
 * dirty 由各 model 自身的 onDidChangeContent 精确置位（与激活态解耦）。
 * P2 Task 3：path=null 的未保存标签（虚拟 URI 建模）+ 会话快照/恢复/退出。
 * P3 Task 6：大文件只读窗口模式（tab.large + largeState——按需 readLines 分窗加载，
 * 占位行点击/查找命中跳转加载相邻窗口）与切片编辑（tab.sliceOf——当前窗口抽为
 * 可编辑草稿标签，Ctrl+S 走 writeSlice 原子写回原文件区间）。
 */

import { defineStore } from 'pinia'
import { markRaw, nextTick } from 'vue'
import {
  sendClearBackups,
  sendFileOpen,
  sendFileReinterpret,
  sendFileSave,
  sendFileSaveAs,
  sendReadBackup,
  sendReadLines,
  sendSessionSave,
  sendWriteSlice,
} from '../bridge/client'
import type {
  FileLargeMessage,
  FileOpenedMessage,
  FileReopenedMessage,
  LinesReadMessage,
  SessionPayload,
  SessionTabPayload,
  SliceSavedMessage,
} from '../bridge/protocol'
import { loadEditorApi } from '../editor'
import { langIdFromPath, pluginLangName, pluginFormatterForLang, sniffViaRegistry, executePluginCommand } from '../plugins/registry'
import { removeDuplicateLines, removeEmptyLines, sortAscending, sortDescending, transposeWithPrevious } from '../lineOps'
import { resolveRestoredActiveIndex } from './sessionFocus'
import { canAddBom, canRemoveBom } from './bomRules'
import { canConvert, canReinterpret } from './encRules'
import { useUi } from './ui'
import { t, tf } from '../i18n'
import { alertBox, confirmBox } from '../msgbox'

/** 大文件只读窗口的默认行数（每次 readLines 请求量；宿主上限 2000） */
export const LARGE_WINDOW_LINES = 500

/** 大文件标签的窗口状态（P3 Task 6；v2 滚动驱动换窗） */
export interface LargeState {
  /** 当前窗口首行（1-based 文件行号） */
  startLine: number
  /** 当前窗口实际行数 */
  windowLines: number
  /** 全文件总行数（linesRead 回填） */
  totalLines: number
  /** 窗口尺寸（readLines 请求行数） */
  windowSize: number
  /** 在途换窗请求互斥（true = 已发 readLines 未回，抑制滚动重复触发） */
  pending: boolean
  /** 换窗完成后的定位行（滚动触发=衔接旧行；跳转=命中行；undefined=窗口首行） */
  revealLine?: number
  /** pending 期间被合并的换窗请求（起点；回包落地即补发，保持「同标签在途仅一个」）。
   * 宿主 readLines 每请求一个后台线程扫全文件，并发请求的回包顺序不定——旧窗口
   * 后到将覆写新窗口（跳转目标行落出最终窗口，命中永不亮） */
  queuedStart?: number
  /** 与 queuedStart 配对的定位行（undefined = 落窗后定位窗口首行） */
  queuedReveal?: number
}

/** 切片标签的映射信息（P3 Task 6）：path 为「原路径#L起-止」标记，写回走 writeSlice */
export interface SliceInfo {
  originalPath: string
  startLine: number
  endLine: number
  totalLinesBefore: number
}

export interface DocTab {
  /** 标签唯一 id（未保存标签的虚拟 URI / TabBar key） */
  id: number
  /** null = 未保存的临时标签（无磁盘文件，保存需走另存为）；切片标签为「原路径#L起-止」标记 */
  path: string | null
  /** 打开时的初始文本快照（当前内容以 model 为准） */
  text: string
  encoding: string
  format: string
  dirty: boolean
  /** 内存 BOM 标志（状态栏菜单切换 + 置脏，随下次保存落盘；打开时来自宿主检出） */
  bom: boolean
  model: EditorTextModel
  /** 大文件只读窗口模式（P3 Task 6；true 时编辑器 readOnly、永不置脏、不入会话快照） */
  large?: boolean
  /** 大文件窗口状态（large 为 true 时存在） */
  largeState?: LargeState
  /** 切片映射（P3 Task 6；存在时 Ctrl+S 走 writeSlice 而非 fileSave） */
  sliceOf?: SliceInfo | null
  /** 文件对比目标（P4 文件对比；存在 = 该标签处于对比模式，EditorHost 切 DiffEditor：
   * 左侧 original = 此 model（只读），右侧 modified = 标签自身 model） */
  diffTarget?: { path: string; model: EditorTextModel }
  /** 三栏合并状态（P4 迭代 2；存在 = 合并进行中，MergePane 三栏视图。
   * model = 中间合并结果（可编辑）；左=本标签 model、右=diffTarget model 只读） */
  merge?: { model: EditorTextModel }
  /** 嗅探防抖定时器 id（未保存标签 plaintext 期内容变更 800ms 后嗅探） */
  sniffTimer?: number
}

/** 标签 id 发号器（模块级单调递增；未保存标签虚拟 URI 亦用之保证唯一） */
let nextTabId = 1

/** 在途插件格式化目标 model（防连点重入占位；finally 释放） */
let formattingModel: EditorTextModel | null = null

export function basename(path: string | null): string {
  if (path === null) return t('doc.unsaved')
  const i = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'))
  return i >= 0 ? path.slice(i + 1) : path
}

export const useDocuments = defineStore('documents', {
  state: () => ({
    tabs: [] as DocTab[],
    activeIndex: -1,
    /** 另存为发起时记录的原 model（fileSaved 回包据此替换标签路径；model 比对不受 null 路径歧义影响） */
    saveAsModel: null as EditorTextModel | null,
    /** 手动保存发起时记录的路径（fileSaveMissing 回包据此区分手动/自动保存：
     * 匹配才弹确认框；自动保存 tick 不设标记 → 静默跳过保持 dirty） */
    missingConfirmPath: null as string | null,
    /** 最近文件（宿主 recentFiles 回包；文件菜单子菜单消费） */
    recentFiles: [] as string[],
    /** 最近工作区（宿主 recentWorkspacesList 回包；文件菜单子菜单消费） */
    recentWorkspaces: [] as string[],
    /** 最近工作区别名映射（path→别名，仅含已设项；随 recentWorkspacesList 整体替换，
     * 缺省 = 空映射——宿主空映射省略键） */
    workspaceAliases: {} as Record<string, string>,
    /** 编辑器实例（EditorHost 挂载时注册；格式化写回时保持光标位置用） */
    editor: null as EditorInstance | null,
    /** 在途切片写回请求：目标 model（sliceSaved 回包据此定位标签，防激活切换错位） */
    sliceModel: null as EditorTextModel | null,
    /** 内容版本号：任一 model 内容变更即自增（P3 预览防抖重渲染的轻量信号） */
    contentVersion: 0,
    /** 崩溃恢复候选（P3 Task 5）：recoveryCandidates 回包写入，横幅消费 */
    recoveryCandidates: [] as string[],
    /** 待应用的备份文本（P3 Task 5）：backupContent 早于标签入列时暂存，appendTab 完成后冲刷 */
    pendingBackups: {} as Record<string, string>,
    /** 待定位行（P4 跨文件跳转）：openAndReveal 对未打开文件记录，标签就绪后冲刷 */
    pendingReveals: {} as Record<string, number>,
    /** 会话恢复是否已收尾（restoreFromSession 执行过）；false 期间 = 启动窗口，
     * 此窗口内的 fileOpened/fileLarge 视为显式打开请求，焦点优先于快照 active */
    sessionRestored: false,
    /** 启动窗口内显式打开请求激活的路径（恢复收尾消费并清空；null = 无请求） */
    pendingFocusPath: null as string | null,
  }),
  getters: {
    activeTab(state): DocTab | null {
      return state.activeIndex >= 0 ? state.tabs[state.activeIndex] ?? null : null
    },
  },
  actions: {
    /** 新建空白标签（Ctrl+N / 文件菜单 / 标签栏 +）：path=null 的未保存标签，
     * Ctrl+S 自动转另存为；format 沿用宿主纯文本识别名（内容嗅探命中后单向升级） */
    newTab(): void {
      void this.appendTab(null, '', 'UTF-8', '纯文本', false)
    },

    /** 建标签并入列（fileOpened 与会话恢复共用）：建模 + dirty 监听 + 激活。
     * 返回新建的标签；二次去重命中既有标签时返回 undefined（调用方勿按尾部索引取） */
    async appendTab(
      path: string | null,
      text: string,
      encoding: string,
      format: string,
      dirty: boolean,
      plainLang = false,
      bom = false,
    ): Promise<DocTab | undefined> {
      const editorApi = await loadEditorApi()
      // 异步等待期间可能已打开同路径（快速重复打开/恢复撞车），二次去重防 model URI 冲突
      if (path !== null) {
        const dup = this.tabs.findIndex((t) => t.path === path)
        if (dup >= 0) {
          this.activeIndex = dup
          return undefined
        }
      }
      const id = nextTabId++
      const uri = path !== null
        ? editorApi.Uri.parse(`file:///${path.replace(/\\/g, '/')}`)
        : editorApi.Uri.parse(`inmemory://unsaved-${id}`)
      // plainLang（大文件只读标签）强制 plaintext：500 行窗口高频换窗时
      // 语言 tokenize 是纯开销（Log 高亮价值低且重），换取滚动流畅
      const langId = plainLang ? 'plaintext' : (path !== null ? langIdFromPath(path) : 'plaintext')
      const model = editorApi.editor.createModel(text, langId, uri)
      // 未保存标签初始嗅探（会话恢复的未保存内容即此路径）：命中即升级语言（单向）
      let sniffed: string | null = null
      if (path === null && !plainLang) {
        const hit = sniffViaRegistry(text)
        if (hit !== null) {
          editorApi.editor.setModelLanguage(model, hit)
          sniffed = pluginLangName(hit) ?? hit
        }
      }
      // 宿主对 xml/yaml 等发「纯文本」：languageId 可识别时状态栏显示专名（仅显示层；
      // 预览门控走插件预览器注册表，不受显示名影响）
      const displayName = sniffed ?? (
        format === '纯文本' && langId !== 'plaintext'
          ? (pluginLangName(langId) ?? format)
          : format
      )
      const tab: DocTab = {
        id,
        path,
        text,
        encoding,
        format: displayName,
        dirty,
        bom,
        model: markRaw(model),
      }
      // 经 store 代理置 dirty，保证标签栏响应式刷新；contentVersion 供预览防抖重渲染；
      // 大文件只读标签永不置脏（窗口重载的 setValue 不是用户编辑）
      model.onDidChangeContent(() => {
        const t = this.tabs.find((x) => x.model === model)
        if (t && !t.large) t.dirty = true
        this.contentVersion += 1
        // 未保存标签内容变更防抖嗅探（已升级具体语言的不再嗅探——单向）
        if (t && !t.large && t.path === null && model.getLanguageId() === 'plaintext') {
          if (t.sniffTimer !== undefined) window.clearTimeout(t.sniffTimer)
          t.sniffTimer = window.setTimeout(() => {
            t.sniffTimer = undefined
            if (model.getLanguageId() === 'plaintext') {
              this.upgradeSniffLanguage(t, sniffViaRegistry(model.getValue()))
            }
          }, 800)
        }
      })
      this.tabs.push(tab)
      this.activeIndex = this.tabs.length - 1
      // P3 Task 5：恢复流程中 backupContent 可能早于标签入列（编辑器装载等待期）——
      // 暂存的备份文本在标签真正建好后回填（setValue 触发 dirty 监听自动置脏）
      const pending = this.pendingBackups[path === null ? '' : path]
      if (path !== null && pending !== undefined) {
        delete this.pendingBackups[path]
        model.setValue(pending)
      }
      return tab
    },

    /** fileOpened → 建标签（同路径去重激活）；编辑器未就绪时先等单例装载 */
    async openFromHost(msg: FileOpenedMessage): Promise<void> {
      // 启动窗口（会话恢复未收尾）内的显式打开：登记焦点路径，恢复收尾时优先激活——
      // 否则 restoreFromSession 末尾回填快照 active 会把它抢回（双击启动文件 +
      // 多标签慢恢复时必现「打开了但没定位到标签」）
      if (!this.sessionRestored) this.pendingFocusPath = msg.path
      const dup = this.tabs.findIndex((t) => t.path === msg.path)
      if (dup >= 0) {
        const tab = this.tabs[dup]
        this.activeIndex = dup
        const wasLarge = tab.large === true
        if (wasLarge) {
          const editorApi = await loadEditorApi()
          const currentIndex = this.tabs.indexOf(tab)
          if (currentIndex < 0) return
          this.activeIndex = currentIndex
          delete tab.large
          delete tab.largeState
          editorApi.editor.setModelLanguage(tab.model, langIdFromPath(msg.path))
        }
        if ((wasLarge || !tab.dirty) && tab.model.getValue() !== msg.text) {
          tab.model.setValue(msg.text)
          tab.dirty = false
        }
        tab.encoding = msg.encoding
        tab.format = msg.format
        tab.bom = msg.bom
        this.flushPendingReveal(msg.path)
        return
      }
      await this.appendTab(msg.path, msg.text, msg.encoding, msg.format, false, false, msg.bom)
      this.flushPendingReveal(msg.path)
    },

    /** fileLarge → 大文件只读标签（P3 Task 6）：不整体载入，先请求首屏窗口 */
    async openLargeFromHost(msg: FileLargeMessage): Promise<void> {
      // 同 openFromHost：启动窗口内的显式打开登记焦点路径，恢复收尾优先激活
      if (!this.sessionRestored) this.pendingFocusPath = msg.path
      const dup = this.tabs.findIndex((t) => t.path === msg.path)
      if (dup >= 0) {
        const tab = this.tabs[dup]
        this.activeIndex = dup
        const editorApi = await loadEditorApi()
        const currentIndex = this.tabs.indexOf(tab)
        if (currentIndex < 0) return
        this.activeIndex = currentIndex
        tab.encoding = msg.encoding
        tab.format = msg.format
        tab.bom = msg.bom
        tab.dirty = false
        tab.large = true
        tab.largeState = { startLine: 1, windowLines: 0, totalLines: 0, windowSize: LARGE_WINDOW_LINES, pending: true }
        editorApi.editor.setModelLanguage(tab.model, 'plaintext')
        sendReadLines(msg.path, msg.encoding, 1, LARGE_WINDOW_LINES)
        this.flushPendingReveal(msg.path)
        return
      }
      // 标签取 appendTab 返回值而非尾部索引——与会话恢复交错时尾部可能已被新恢复的标签占据
      const tab = await this.appendTab(msg.path, t('common.loading'), msg.encoding, msg.format, false, true, msg.bom)
      if (tab === undefined) return // 二次去重命中既有标签（上方 dup 已拦，此处仅防御）
      tab.large = true
      tab.largeState = { startLine: 1, windowLines: 0, totalLines: 0, windowSize: LARGE_WINDOW_LINES, pending: true }
      const revealLine = this.pendingReveals[msg.path]
      if (revealLine !== undefined) {
        // P4 跳转目标是大文件：直接以命中行为中心开窗（代替首屏窗口请求）
        delete this.pendingReveals[msg.path]
        tab.largeState.pending = false
        this.loadLargeWindow(revealLine)
        return
      }
      sendReadLines(msg.path, msg.encoding, 1, LARGE_WINDOW_LINES)
    },

    /** diffLoaded → 活动标签进入对比模式（P4 文件对比）：为对比目标建独立 model
     * （语言按路径扩展名嗅探，同 appendTab；URI 用 inmemory 防与真实打开同文件的
     * 标签 model 撞 URI）；已有对比目标时先 dispose 替换。
     * 同类型限制：目标语言 id 与当前 model 语言不一致 → 拒绝并提示（不进入对比） */
    async startDiff(path: string, text: string): Promise<void> {
      const tab = this.activeTab
      if (tab === null || tab.large === true) return
      const targetLang = langIdFromPath(path)
      const currentLang = tab.model.getLanguageId()
      if (targetLang !== currentLang) {
        void alertBox(tf('diff.typeMismatch', currentLang, targetLang), { kind: 'warn' })
        return
      }
      const editorApi = await loadEditorApi()
      const uri = editorApi.Uri.parse(`inmemory://diff-${nextTabId++}`)
      const model = markRaw(editorApi.editor.createModel(text, targetLang, uri))
      if (tab.diffTarget !== undefined) tab.diffTarget.model.dispose()
      tab.diffTarget = { path, model }
    },

    /** 退出对比模式：清状态（EditorHost/MergePane 随即卸载并摘除 model 引用），
     * model 延迟到 nextTick 后 dispose——编辑器严格模式要求 model dispose 晚于
     * DiffEditor 摘除（否则报 "TextModel got disposed before DiffEditorWidget model got reset"） */
    stopDiff(): void {
      const tab = this.activeTab
      if (tab?.diffTarget === undefined) return
      const diffModel = tab.diffTarget.model
      const mergeModel = tab.merge?.model ?? null
      delete tab.diffTarget
      delete tab.merge
      void nextTick(() => {
        mergeModel?.dispose()
        diffModel.dispose()
      })
    },

    /** 进入三栏合并（P4 迭代 2，IDEA 式）：中间结果 model 初始 = 当前文件内容
     * （左=当前文件只读、右=对比目标只读；带入动作改中间） */
    async enterMerge(): Promise<void> {
      const tab = this.activeTab
      if (tab === null || tab.diffTarget === undefined || tab.merge !== undefined) return
      const editorApi = await loadEditorApi()
      const uri = editorApi.Uri.parse(`inmemory://merge-${nextTabId++}`)
      const model = markRaw(editorApi.editor.createModel(tab.model.getValue(), tab.model.getLanguageId(), uri))
      tab.merge = { model }
    },

    /** 退出合并：apply=true 时把中间结果全文写回当前标签 model（pushEditOperations
     * 保 undo 栈，且自然置脏走既有保存通路）；中间 model 延迟 dispose（同 stopDiff 时序） */
    exitMerge(apply: boolean): void {
      const tab = this.activeTab
      if (tab?.merge === undefined) return
      const mergeModel = tab.merge.model
      const mergeText = mergeModel.getValue()
      delete tab.merge
      if (apply) {
        const m = tab.model
        const full = { startLineNumber: 1, startColumn: 1, endLineNumber: m.getLineCount(), endColumn: m.getLineMaxColumn(m.getLineCount()) }
        m.pushEditOperations(null, [{ range: full, text: mergeText }], () => null)
      }
      void nextTick(() => mergeModel.dispose())
    },

    /** P4 跳转统一入口：在已激活就绪的标签内定位行（大文件走窗口加载） */
    revealInTab(path: string, line: number): void {
      const tab = this.tabs.find((t) => t.path === path)
      const editor = this.editor
      if (tab === undefined || this.activeTab !== tab || editor === null) return
      if (tab.large === true) {
        this.loadLargeWindow(line)
        return
      }
      const maxLine = tab.model.getLineCount()
      const target = Math.min(Math.max(1, line), maxLine)
      editor.setPosition({ lineNumber: target, column: 1 })
      editor.revealLineInCenter(target)
    },

    /** P4 跨文件跳转：pendingReveals 冲刷到已就绪标签 */
    flushPendingReveal(path: string): void {
      const line = this.pendingReveals[path]
      if (line === undefined) return
      delete this.pendingReveals[path]
      this.revealInTab(path, line)
    },

    /** P4 跨文件跳转：未打开则记录待定位行并打开，已打开直接定位 */
    openAndReveal(path: string, line: number): void {
      const existing = this.tabs.findIndex((t) => t.path === path)
      if (existing >= 0) {
        this.activeIndex = existing
        this.revealInTab(path, line)
        return
      }
      this.pendingReveals[path] = line
      sendFileOpen(path)
    },

    /** linesRead → 重建大文件标签的窗口内容（滚动驱动自动换窗）。
     * v2：去掉「⋯ 前/后 N 行」占位行——由 EditorHost 监听滚动位置，
     * 接近窗口边界时自动请求相邻窗口（ensureVisibleWindow）；
     * 换窗后按目标行定位，视觉连续。真像素级虚拟化需编辑器自定义
     * content provider，超出本期范围。
     * v3 修复：revealLine 记录的是文件行号——clamp 本窗区间后必须换算成
     * model 行号再传 reveal API。旧实现漏换算直接传文件行（如 100 万），
     * 被 clamp 到 model 末行 → 视口恒落窗口底部守卫区 → pending 解锁后
     * 立即再换窗 → 连环换窗狂奔（「一直在滚动/一半屏幕空白/跳不到命中行」） */
    handleLinesRead(msg: LinesReadMessage): void {
      if (msg.log !== undefined) return // 独立日志窗口不修改普通标签或大文件编辑窗口
      const tab = this.tabs.find((t) => t.path === msg.path && t.large)
      if (tab === undefined || tab.largeState === undefined) {
        console.info(`[doc:linesRead] 丢弃：无匹配大文件标签 path=${msg.path}`)
        return
      }
      // 诊断门控（与 FindPanel 的 Ctrl+Alt+D 同键约定；localStorage crabpad-diag）
      let diag = false
      try {
        diag = window.localStorage.getItem('crabpad-diag') === '1'
      } catch {
        /* 存储禁用 */
      }
      if (diag) {
        console.info(
          `[doc:linesRead] win=[${msg.startLine}-${msg.startLine + msg.count - 1}] total=${msg.totalLines} reveal=${tab.largeState.revealLine ?? '-'}`,
        )
      }
      const win = msg.text.split('\n')
      tab.largeState.startLine = msg.startLine
      tab.largeState.windowLines = win.length
      tab.largeState.totalLines = msg.totalLines
      tab.model.setValue(win.join('\n'))
      const editor = this.editor
      if (editor !== null && this.activeTab === tab) {
        const target = tab.largeState.revealLine ?? msg.startLine
        tab.largeState.revealLine = undefined
        // 文件行号 clamp 本窗区间 → 换算 model 行号（revealLineInCenter 无动画直落，
        // 避免平滑滚动过程持续触发 onDidScrollChange——换窗风暴诱因之一）
        const fileTarget = Math.min(Math.max(target, msg.startLine), msg.startLine + win.length - 1)
        const modelTarget = fileTarget - msg.startLine + 1
        editor.revealLineInCenter(modelTarget)
        // 折行长行场景：setValue 后编辑器下一帧才完成新内容布局测量，同步 reveal
        // 的 scrollTop 基于旧布局 → raf 校正一次（等高文件同帧已准确，raf 幂等）
        window.requestAnimationFrame(() => {
          const ed = this.editor
          if (ed !== null && this.activeTab === tab && tab.largeState !== undefined) {
            ed.revealLineInCenter(modelTarget)
          }
        })
      }
      // pending 期间被合并的换窗请求立即补发（保持 pending 锁，不经下方 50ms 解锁——
      // 否则解锁间隙会放进新并发请求，破坏「同标签在途仅一个」不变式）
      if (tab.largeState.queuedStart !== undefined) {
        const qs = tab.largeState.queuedStart
        const qr = tab.largeState.queuedReveal
        tab.largeState.queuedStart = undefined
        tab.largeState.queuedReveal = undefined
        tab.largeState.revealLine = qr
        tab.largeState.pending = true
        sendReadLines(msg.path, tab.encoding, qs, tab.largeState.windowSize)
        return
      }
      // pending 解锁延后两帧：让 reveal 引发的 scroll 事件先被（pending=true 状态下的）
      // ensureVisibleWindow 直接忽略，防止换窗-定位-再换窗的回声
      window.setTimeout(() => {
        if (tab.largeState !== undefined) tab.largeState.pending = false
      }, 50)
    },

    /** 滚动驱动换窗：当前可视行接近窗口边界（阈值行数）时自动加载相邻窗口。
     * 由 EditorHost 的 onDidScrollChange 调用；一次仅在途一个请求（pending 互斥），
     * 未越界/无标签/非大文件时为轻量空操作。
     * 防风暴设计：换窗后视口定位到新窗口中部（而非边缘衔接行）——若定位在
     * 边缘守卫区内会立即再次满足换窗条件，形成 setValue→scroll→换窗死循环 */
    ensureVisibleWindow(visibleTopLine: number, visibleBottomLine: number): void {
      const tab = this.activeTab
      if (tab === null || tab.large !== true || tab.largeState === undefined || tab.path === null) return
      const ls = tab.largeState
      if (ls.pending) return
      // 守卫阈值 = 窗口行数的 25%（比例随 windowSize 缩放；定位在新窗中部后
      // 两侧均余半窗，不会落入对方守卫区）
      const GUARD = Math.max(40, Math.floor(ls.windowLines * 0.25))
      const end = ls.startLine + ls.windowLines - 1
      let center = 0
      if (visibleTopLine <= ls.startLine + GUARD && ls.startLine > 1) {
        // 接近窗口顶 → 向上换窗（中心 = 当前窗口起点前移半窗）
        center = Math.max(1, ls.startLine - Math.floor(ls.windowSize / 2))
        ls.revealLine = Math.max(1, center) // 新窗口中部，远离两侧守卫区
      } else if (visibleBottomLine >= end - GUARD && end < ls.totalLines) {
        // 接近窗口底 → 向下换窗（中心 = 当前窗口终点后移半窗）
        center = Math.min(ls.totalLines, end + Math.floor(ls.windowSize / 2))
        ls.revealLine = center
      } else {
        return
      }
      ls.pending = true
      const half = Math.floor(ls.windowSize / 2)
      const maxStart = Math.max(1, ls.totalLines - ls.windowSize + 1)
      const start = Math.min(Math.max(1, center - half), maxStart)
      sendReadLines(tab.path, tab.encoding, start, ls.windowSize)
    },

    /** 以 centerLine 为中心加载大文件窗口（查找命中跳转/编辑此区域刷新共用）。
     * pending 在途期间不直发新请求——coalesce 为最新目标（queuedStart/queuedReveal），
     * 回包落地（handleLinesRead）即补发：宿主 readLines 每请求一个后台线程扫全文件，
     * 并发请求回包乱序时旧窗口后到会覆写新窗口，跳转目标行落出最终窗口永不亮
     * （大文件查找「最后一条没有高亮」根因） */
    loadLargeWindow(centerLine: number): void {
      const tab = this.activeTab
      if (tab === null || tab.large !== true || tab.largeState === undefined || tab.path === null) return
      const ls = tab.largeState
      let diag = false
      try {
        diag = window.localStorage.getItem('crabpad-diag') === '1'
      } catch {
        /* 存储禁用 */
      }
      const half = Math.floor(ls.windowSize / 2)
      const maxStart = Math.max(1, ls.totalLines - ls.windowSize + 1)
      const start = Math.min(Math.max(1, centerLine - half), maxStart)
      if (diag) console.info(`[doc:loadWindow] center=${centerLine} pending=${ls.pending} total=${ls.totalLines}${ls.pending ? ` -> 合并入队 start=${start}` : ''}`)
      if (ls.pending) {
        ls.queuedStart = start
        ls.queuedReveal = centerLine
        return
      }
      ls.revealLine = centerLine // 跳转场景：定位到命中行
      ls.pending = true
      sendReadLines(tab.path, tab.encoding, start, ls.windowSize)
    },

    /** 「编辑此区域」：当前窗口抽为可编辑草稿标签（path = 原路径#L起-止 标记，
     * dirty 跟踪；Ctrl+S 走 writeSlice 原子写回） */
    async editLargeRegion(): Promise<void> {
      const tab = this.activeTab
      if (tab === null || tab.large !== true || tab.largeState === undefined || tab.path === null) return
      const ls = tab.largeState
      const end = ls.startLine + ls.windowLines - 1
      const marker = `${tab.path}#L${ls.startLine}-${end}`
      const dup = this.tabs.findIndex((t) => t.path === marker)
      if (dup >= 0) {
        this.activeIndex = dup
        return
      }
      // v2：窗口内容即纯文本（无占位行），直接取用
      const text = tab.model.getValue()
      const slice = (await this.appendTab(marker, text, tab.encoding, tab.format, false))
        ?? this.tabs[this.tabs.length - 1] // 二次去重命中时保持旧语义（取尾部）
      slice.sliceOf = {
        originalPath: tab.path,
        startLine: ls.startLine,
        endLine: end,
        totalLinesBefore: ls.totalLines,
      }
    },

    /** sessionRestore → 按快照重建标签（含未保存标签；内容以快照为准不重读磁盘，
     * 磁盘文件被外部改动时展示上次会话内容——P2 取舍，见任务设计） */
    async restoreFromSession(session: SessionPayload): Promise<void> {
      for (const st of session.tabs) {
        // 未保存标签强制 dirty（其内容只存在于快照中）；空文本的新建标签除外（无内容可丢）
        await this.appendTab(st.path, st.text, st.encoding, st.format, st.path === null ? st.text !== '' || st.dirty : st.dirty, false, st.bom)
      }
      // 焦点仲裁（sessionFocus.ts）：启动窗口内的显式打开（双击启动文件经 fileOpened/
      // fileLarge 到达）优先于快照 active——否则此处回填会把已激活的启动文件标签抢回
      const focus = this.pendingFocusPath
      this.pendingFocusPath = null
      this.sessionRestored = true
      this.activeIndex = resolveRestoredActiveIndex(this.tabs, focus, session.active)
    },

    /** 当前标签全集 → 会话快照载荷（全量文本入快照；超大文本由宿主 2MB 上限截断）。
     * P3 Task 6 取舍：大文件只读标签（内容在磁盘）与切片草稿标签（瞬态编辑区，
     * 恢复后映射失效）不入快照；active 相对纳入集合重算 */
    toSessionPayload(): { tabs: SessionTabPayload[]; active: number } {
      const included = this.tabs.filter((t) => !t.large && !t.sliceOf)
      const activeTab = this.activeTab
      const active = activeTab !== null && !activeTab.large && !activeTab.sliceOf
        ? included.indexOf(activeTab)
        : -1
      return {
        tabs: included.map((t) => ({
          path: t.path,
          text: t.model.getValue(),
          encoding: t.encoding,
          format: t.format,
          dirty: t.dirty,
          bom: t.bom,
        })),
        active: Math.max(0, active),
      }
    },

    /** 退出前落盘当前会话快照（供 SDK onCloseRequested 守卫调用） */
    saveSessionForExit(): void {
      const payload = this.toSessionPayload()
      sendSessionSave(payload.tabs, payload.active)
    },

    /** 退出前落会话快照并经 SDK 窗口通道请求强关（无守卫直退或独立测试环境调用） */
    closeAllForExit(): void {
      this.saveSessionForExit()
      window.crabpad?.window?.destroy()
    },

    /** 关闭标签：脏标签先弹确认（danger 主按钮「关闭」；await 期间用户可继续操作，
     * 确认后按关闭瞬间重查标签位置——索引可能已变化） */
    async closeTab(i: number): Promise<void> {
      const tab = this.tabs[i]
      if (!tab) return
      if (tab.dirty && !(await confirmBox(tf('doc.closeConfirm', basename(tab.path)), { kind: 'warn', danger: true, confirmLabel: t('common.close') }))) return
      this.disposeTab(tab)
    },

    /** 摘除单个标签（确认后执行）：按对象身份重查位置（弹窗期间可能被移动/关闭），
     * 清理在途请求引用与嗅探定时器 → 摘标签 → dispose model → 修正激活索引 */
    disposeTab(tab: DocTab): void {
      const idx = this.tabs.indexOf(tab)
      if (idx < 0) return
      if (this.saveAsModel === tab.model) this.saveAsModel = null
      if (this.sliceModel === tab.model) this.sliceModel = null
      if (formattingModel === tab.model) formattingModel = null
      if (tab.sniffTimer !== undefined) window.clearTimeout(tab.sniffTimer) // 嗅探防抖定时器随标签终止
      // P4 文件对比/合并：diffTarget/merge model 被 DiffEditor 与隐藏引擎引用，
      // 延迟到视图卸载（post flush）后再 dispose（编辑器严格模式时序要求）
      const diffModel = tab.diffTarget?.model ?? null
      const mergeModel = tab.merge?.model ?? null
      this.tabs.splice(idx, 1) // 先摘标签（EditorHost 的 sync watcher 随即切走 model）
      tab.model.dispose()
      if (diffModel !== null || mergeModel !== null) {
        void nextTick(() => {
          mergeModel?.dispose()
          diffModel?.dispose()
        })
      }
      if (this.tabs.length === 0) {
        this.activeIndex = -1
      } else if (idx < this.activeIndex) {
        this.activeIndex -= 1
      } else if (idx === this.activeIndex) {
        this.activeIndex = Math.min(idx, this.tabs.length - 1)
      }
    },

    /** 批量关闭（标签右键菜单：其他/左侧/右侧/全部）：集合含脏标签时整体确认一次
     * （danger），确认后逐个静默摘除；全部干净则直接关。refs 为调用瞬间的标签快照，
     * 确认弹窗期间已关闭的跳过、新开的无关（不含在快照内） */
    async closeTabsByRef(refs: DocTab[]): Promise<void> {
      const targets = refs.filter((r) => this.tabs.includes(r))
      if (targets.length === 0) return
      const dirtyCount = targets.filter((r) => r.dirty).length
      if (dirtyCount > 0
        && !(await confirmBox(tf('doc.closeBatchConfirm', String(targets.length), String(dirtyCount)), { kind: 'warn', danger: true, confirmLabel: t('common.close') }))) {
        return
      }
      for (const tab of targets) this.disposeTab(tab)
    },

    /** 关闭指定标签之外的全部标签（标签右键「关闭其他」） */
    async closeOtherTabs(tabId: number): Promise<void> {
      const i = this.tabs.findIndex((t) => t.id === tabId)
      if (i < 0) return
      await this.closeTabsByRef(this.tabs.filter((_, j) => j !== i))
    },

    /** 关闭指定标签左侧的全部标签（标签右键「关闭左侧」） */
    async closeLeftTabs(tabId: number): Promise<void> {
      const i = this.tabs.findIndex((t) => t.id === tabId)
      if (i <= 0) return
      await this.closeTabsByRef(this.tabs.slice(0, i))
    },

    /** 关闭指定标签右侧的全部标签（标签右键「关闭右侧」） */
    async closeRightTabs(tabId: number): Promise<void> {
      const i = this.tabs.findIndex((t) => t.id === tabId)
      if (i < 0 || i === this.tabs.length - 1) return
      await this.closeTabsByRef(this.tabs.slice(i + 1))
    },

    /** 关闭全部标签（标签右键「全部关闭」） */
    async closeAllTabs(): Promise<void> {
      await this.closeTabsByRef([...this.tabs])
    },

    setActive(i: number): void {
      if (i >= 0 && i < this.tabs.length) this.activeIndex = i
    },

    /** recentFiles 回包 → 刷新文件菜单子菜单数据 */
    setRecentFiles(files: string[]): void {
      this.recentFiles = files
    },

    /** recentWorkspacesList 回包 → 刷新文件菜单子菜单数据；aliases = path→别名映射
     * （整体替换；缺省 = 空映射，即宿主空映射省略键语义） */
    setRecentWorkspaces(paths: string[], aliases?: Record<string, string>): void {
      this.recentWorkspaces = paths
      this.workspaceAliases = aliases ?? {}
    },

    /** 工作区别名查询：精确匹配优先，大小写不敏感兜底（防对话框选择与历史记录
     * 大小写差异漏显）；未设置返回 null（显示方回退文件夹名） */
    aliasFor(path: string | null): string | null {
      if (path === null) return null
      const exact = this.workspaceAliases[path]
      if (exact !== undefined) return exact
      const lower = path.toLowerCase()
      for (const [k, v] of Object.entries(this.workspaceAliases)) {
        if (k.toLowerCase() === lower) return v
      }
      return null
    },

    /* ---- P3 Task 5：崩溃恢复（横幅「逐个恢复 / 忽略并清除」） ---- */

    /** recoveryCandidates 回包 → 记录候选路径（横幅显示依据） */
    setRecoveryCandidates(paths: string[]): void {
      this.recoveryCandidates = paths
    },

    /** 逐个恢复：每条 = 先开原文件（保留编码/格式识别）再读备份覆盖内容并置脏；
     * postMessage FIFO 保证 fileOpened 先于 backupContent 被处理 */
    startRecovery(): void {
      for (const path of this.recoveryCandidates) {
        sendFileOpen(path)
        sendReadBackup(path)
      }
      this.recoveryCandidates = []
    },

    /** 忽略并清除：删除全部 .bak 后收起横幅 */
    dismissRecovery(): void {
      sendClearBackups()
      this.recoveryCandidates = []
    },

    /** backupContent 回包：备份文本覆盖对应标签（置脏，交由用户/自动保存落盘）；
     * 标签尚未入列时暂存（appendTab 完成后回填） */
    applyBackup(path: string, text: string): void {
      const tab = this.tabs.find((t) => t.path === path)
      if (tab === undefined) {
        this.pendingBackups[path] = text
        return
      }
      tab.model.setValue(text)
    },

    /** Ctrl+S / 工具栏保存：当前内容 + 原编码写回；未保存标签转另存为；
     * 切片标签走 writeSlice 原子写回原文件区间（P3 Task 6） */
    saveActive(): void {
      if (useUi().logViewActive) return
      const tab = this.activeTab
      if (!tab) return
      if (tab.sliceOf !== undefined && tab.sliceOf !== null) {
        const s = tab.sliceOf
        this.sliceModel = tab.model
        sendWriteSlice(
          s.originalPath,
          tab.encoding,
          s.startLine,
          s.endLine,
          s.totalLinesBefore,
          tab.model.getValue(),
        )
        return
      }
      if (tab.path === null) {
        this.saveAsActive()
        return
      }
      this.missingConfirmPath = tab.path
      sendFileSave(tab.path, tab.model.getValue(), tab.encoding, undefined, tab.bom)
    },

    /** BOM 标志切换（状态栏菜单）：仅改内存标志 + 置脏，随下次保存落盘（IDEA 语义，
     * 不直接写盘、不进 undo 栈）；不可用态（GBK/大文件/切片）静默拒绝 */
    setBom(target: boolean): void {
      if (useUi().logViewActive) return
      const tab = this.activeTab
      if (!tab) return
      if (target ? !canAddBom(tab) : !canRemoveBom(tab)) return
      tab.bom = target
      tab.dirty = true
    },

    /** 编码转换「以指定编码重读」（状态栏/右键编码菜单）：宿主按目标编码重读字节重新解释
     * （乱码修复入口）。脏标签先确认（重读丢弃未保存编辑）；成功回包经 applyReopened 落标签 */
    async reinterpretAs(target: string): Promise<void> {
      if (useUi().logViewActive) return
      const tab = this.activeTab
      if (!tab || !canReinterpret(tab, target)) return
      if (tab.dirty) {
        const go = await confirmBox(tf('enc.rereadConfirm', target), {
          kind: 'warn',
          confirmLabel: t('enc.reinterpret'),
        })
        if (!go) return
      }
      if (useUi().logViewActive) return
      sendFileReinterpret(tab.path as string, target)
    },

    /** fileReopened 回包（按 path 对账找标签）：全量替换 model 内容 + 编码/BOM/快照改目标值
     * + 置脏（重读即内容变更，保存才真正以新编码落盘）；undo 栈随 setValue 重置属 reload 语义 */
    applyReopened(msg: FileReopenedMessage): void {
      const tab = this.tabs.find((t0) => t0.path === msg.path)
      if (!tab || tab.large === true || tab.sliceOf !== undefined) return
      tab.model.setValue(msg.text)
      tab.text = msg.text
      tab.encoding = msg.encoding
      tab.bom = msg.bom
      tab.dirty = true
    },

    /** 编码转换「转为指定编码」（保存时生效）：仅改内存保存编码 + 置脏（IDEA 语义，
     * 不重解释内容、不直接写盘）；不可用态（同编码/大文件/切片）静默拒绝 */
    convertEncoding(target: string): void {
      if (useUi().logViewActive) return
      const tab = this.activeTab
      if (!tab || !canConvert(tab, target)) return
      tab.encoding = target
      tab.dirty = true
    },

    /** 另存为：fileSaved 回包携带新路径后由 handleFileSaved 替换 */
    saveAsActive(): void {
      if (useUi().logViewActive) return
      const tab = this.activeTab
      if (!tab) return
      this.saveAsModel = tab.model
      sendFileSaveAs(tab.model.getValue(), tab.encoding, tab.bom)
    },

    /** 另存为取消或写入失败：只释放在途 model，保留原路径和 dirty。 */
    clearPendingSaveAs(): void {
      this.saveAsModel = null
    },

    /** fileSaved → 清 dirty；另存为场景替换标签路径（model URI 保持不变，P1 可接受） */
    handleFileSaved(path: string): void {
      if (this.missingConfirmPath === path) this.missingConfirmPath = null
      if (this.saveAsModel !== null) {
        const model = this.saveAsModel
        this.saveAsModel = null
        const i = this.tabs.findIndex((t) => t.model === model)
        if (i >= 0) {
          this.tabs[i].path = path
          this.tabs[i].dirty = false
          return
        }
      }
      const tab = this.tabs.find((t) => t.path === path)
      if (tab) tab.dirty = false
    },

    /** fileSaveMissing → 原路径文件已被移动/删除：仅手动保存（missingConfirmPath 匹配）
     * 弹确认，确定后 force 重发在原路径重建；自动保存 tick 静默跳过（标签保持 dirty） */
    async handleFileSaveMissing(path: string): Promise<void> {
      if (path !== this.missingConfirmPath) return
      this.missingConfirmPath = null
      const rebuild = await confirmBox(tf('doc.saveMissing', basename(path)), {
        kind: 'warn',
        confirmLabel: t('doc.saveMissingRebuild'),
      })
      if (!rebuild) return
      const tab = this.tabs.find((tp) => tp.path === path)
      if (tab === undefined) return // 确认期间标签可能已关闭
      sendFileSave(path, tab.model.getValue(), tab.encoding, true, tab.bom)
    },

    /** EditorHost 挂载/卸载时注册编辑器实例（markRaw 避免 Vue 代理包裹编辑器内部对象） */
    setEditor(editor: EditorInstance | null): void {
      this.editor = editor === null ? null : markRaw(editor)
    },

    /** 嗅探结果落地：升级语言 + 状态栏显示名（单向；plaintext 守卫双重检查防竞态） */
    upgradeSniffLanguage(tab: DocTab, hit: string | null): void {
      if (hit === null || tab.model.getLanguageId() !== 'plaintext') return
      tab.format = pluginLangName(hit) ?? hit
      void loadEditorApi().then((m) => {
        if (tab.model.getLanguageId() === 'plaintext') m.editor.setModelLanguage(tab.model, hit)
      })
    },

    /** 统一格式化入口（IDEA 风格）：有非空选区格式化选区，无选区格式化全文；
     * 纯查表分发（内置格式已插件化）——plaintext 先嗅探（未保存标签顺带单向升级语言，
     * .txt 等有扩展名标签仅本次借用嗅探结果不改语言），再按语言查 formatCommand
     * 插件命令；无格式化器提示不支持 */
    formatUnified(): void {
      const tab = this.activeTab
      if (!tab || tab.large === true || useUi().logViewActive || formattingModel !== null) return
      const editor = this.editor
      if (editor === null || editor.getModel() !== tab.model) return
      const model = tab.model
      let langId = model.getLanguageId()
      if (langId === 'plaintext') {
        const hit = sniffViaRegistry(model.getValue())
        if (hit === null) {
          void alertBox(t('doc.formatUnsupported'), { kind: 'warn' })
          return
        }
        if (tab.path === null) this.upgradeSniffLanguage(tab, hit)
        langId = hit
      }
      const sel = editor.getSelection()
      const fmt = pluginFormatterForLang(langId)
      if (fmt?.commandId !== undefined) {
        void this.formatViaPlugin(fmt.commandId, sel)
        return
      }
      void alertBox(t('doc.formatUnsupported'), { kind: 'warn' })
    },

    /** 插件格式化器执行（P-B）：命令 handler 入参 { text, selection }，返回新文本
     *  （string；非 string 视为未处理）；写回保 undo——选区单步 pushEditOperations
     *  替换（undo 一步回退），全文 setValue 保光标。在途防重入（formattingModel 占位）；
     *  handler 异常/超时弹窗不崩溃 */
    async formatViaPlugin(commandId: string, sel: EditorSelection | null): Promise<void> {
      const tab = this.activeTab
      if (!tab || tab.large === true || useUi().logViewActive || formattingModel !== null) return
      const editor = this.editor
      if (editor === null || editor.getModel() !== tab.model) return
      const model = tab.model
      let range: { from: number; to: number } | undefined
      let text: string
      if (sel !== null && !sel.isEmpty()) {
        const s = model.getOffsetAt({ lineNumber: sel.startLineNumber, column: sel.startColumn })
        const e = model.getOffsetAt({ lineNumber: sel.endLineNumber, column: sel.endColumn })
        range = s <= e ? { from: s, to: e } : { from: e, to: s }
        text = model.getValue().slice(range.from, range.to)
      } else {
        text = model.getValue()
      }
      formattingModel = model // 在途占位（防连点重入；finally 释放）
      try {
        const ret = await executePluginCommand(commandId, { text, selection: range !== undefined })
        if (typeof ret !== 'string') return // handler 未返回文本 = 不动文档
        if (!this.tabs.some((x) => x.model === model)) return // 标签已关闭，丢弃
        if (useUi().logViewActive && this.activeTab?.model === model) return
        if (ret === text) return // 无变化
        if (range !== undefined) {
          if (range.from > model.getValueLength() || range.to > model.getValueLength()) return // 在途期间内容被删
          const from = model.getPositionAt(range.from)
          const to = model.getPositionAt(range.to)
          model.pushEditOperations(
            null,
            [
              {
                range: { startLineNumber: from.lineNumber, startColumn: from.column, endLineNumber: to.lineNumber, endColumn: to.column },
                text: ret,
              },
            ],
            () => null,
          )
          return
        }
        const pos = editor.getPosition()
        model.setValue(ret)
        if (pos !== null) {
          editor.setPosition(pos) // 超界位置由编辑器自动收敛；reveal 到实际落点
          const clamped = editor.getPosition()
          if (clamped !== null) editor.revealLine(clamped.lineNumber)
        }
      } catch (err) {
        void alertBox(tf('plugin.cmdFail', commandId, err instanceof Error ? err.message : String(err)), { kind: 'error' })
      } finally {
        formattingModel = null
      }
    },

    /** 右键插件命令执行（系统插件三件套等格式化协议命令）：走 formatViaPlugin
     *  选区感知管线（{text, selection} 契约；命令自写回的返回非 string 同样兼容） */
    formatPluginCommand(commandId: string): void {
      const editor = this.editor
      const sel = editor !== null && editor.getModel() !== null ? editor.getSelection() : null
      void this.formatViaPlugin(commandId, sel)
    },

    /** sliceSaved 回包（P3 Task 6）：清切片标签 dirty 并按新总行数重算映射
     * （切片行数可能变化），随后刷新同路径的大文件只读窗口 */
    handleSliceSaved(msg: SliceSavedMessage): void {
      const model = this.sliceModel
      this.sliceModel = null
      const tab = this.tabs.find((t) => t.model === model && t.sliceOf !== undefined && t.sliceOf !== null)
      if (tab !== undefined && tab.sliceOf !== undefined && tab.sliceOf !== null) {
        tab.dirty = false
        tab.sliceOf.endLine = tab.sliceOf.startLine + tab.model.getLineCount() - 1
        tab.sliceOf.totalLinesBefore = msg.totalLines
      }
      // 原文件行数已变：重载大文件标签当前窗口（起点按新总行数收敛）。
      // 与 loadLargeWindow 同规：在途换窗未回时不并发直发，coalesce 登记回包后补发
      for (const t of this.tabs) {
        if (t.large === true && t.path === msg.path && t.largeState !== undefined) {
          const ls = t.largeState
          const maxStart = Math.max(1, msg.totalLines - ls.windowSize + 1)
          const start = Math.min(ls.startLine, maxStart)
          if (ls.pending) {
            ls.queuedStart = start
            ls.queuedReveal = undefined // 重载语义：落窗定位窗口首行（沿用既有 revealLine 缺省路径）
            continue
          }
          ls.pending = true
          sendReadLines(msg.path, t.encoding, start, ls.windowSize)
        }
      }
    },

    /* ---- P4 编辑菜单：行操作 / 编辑器内置编辑动作 ---- */

    /** 行操作（排序/去重/删空行）：多行选区作用于选中行，无选区/单行选区作用于全文；
     * 变换无变化时不动 model（避免空编辑进 undo 栈）；大文件只读标签禁用 */
    applyLineTransform(kind: 'sortAsc' | 'sortDesc' | 'dedup' | 'rmEmpty'): void {
      const editor = this.editor
      const tab = this.activeTab
      if (editor === null || tab === null || tab.large === true || useUi().logViewActive) return
      const model = editor.getModel()
      if (model === null) return
      const sel = editor.getSelection()
      const total = model.getLineCount()
      const full = sel === null || (sel.startLineNumber === sel.endLineNumber && sel.isEmpty())
      const start = full ? 1 : sel.startLineNumber
      const end = full ? total : sel.endLineNumber
      const lines: string[] = []
      for (let i = start; i <= end; i++) lines.push(model.getLineContent(i))
      const transformed =
        kind === 'sortAsc' ? sortAscending(lines)
        : kind === 'sortDesc' ? sortDescending(lines)
        : kind === 'dedup' ? removeDuplicateLines(lines)
        : removeEmptyLines(lines)
      if (
        transformed.length === lines.length
        && transformed.every((l, i) => l === lines[i])
      ) return
      editor.executeEdits('line-ops', [
        {
          range: {
            startLineNumber: start,
            startColumn: 1,
            endLineNumber: end,
            endColumn: model.getLineMaxColumn(end),
          },
          text: transformed.join('\n'),
        },
      ])
      // 选区跟随变换块（下次同类操作继续作用于该块）
      const lastLine = Math.max(1, start + transformed.length - 1)
      editor.setSelection({ startLineNumber: start, startColumn: 1, endLineNumber: lastLine, endColumn: 1 })
    },

    /** 行转置：当前行与上一行交换（首行 no-op）；大文件只读标签禁用 */
    transposeLines(): void {
      const editor = this.editor
      const tab = this.activeTab
      if (editor === null || tab === null || tab.large === true || useUi().logViewActive) return
      const model = editor.getModel()
      const sel = editor.getSelection()
      if (model === null || sel === null) return
      const lineNo = sel.startLineNumber
      if (lineNo <= 1) return
      const out = transposeWithPrevious(
        [model.getLineContent(lineNo - 1), model.getLineContent(lineNo)],
        1,
      )
      if (out === null) return
      editor.executeEdits('line-ops', [
        {
          range: {
            startLineNumber: lineNo - 1,
            startColumn: 1,
            endLineNumber: lineNo,
            endColumn: model.getLineMaxColumn(lineNo),
          },
          text: out.join('\n'),
        },
      ])
      // 光标跟随原内容行（现位于上一行）
      editor.setPosition({ lineNumber: lineNo - 1, column: sel.startColumn })
    },

    /** 编辑器内置编辑动作统一入口（大小写/注释/复制行/移动行/删除行）：
     * 大文件只读标签禁用；动作不存在静默忽略（语言无块注释支持等） */
    runEditorAction(actionId: string): void {
      const editor = this.editor
      if (editor === null || this.activeTab?.large === true || useUi().logViewActive) return
      void editor.getAction(actionId)?.run()
    },
  },
})
