// editor shim（R1-B）：让真实 ui/src/stores/documents.ts 在 QuickJS 零改动装载。
//
// 设计判据（`crabpad-tools check-stores` 末段的依赖面 survey 实测，非推测；
//   原 probe-stores.cjs → check-stores.cjs，第十五批 D 起住 src/tools/check.rs）：
//   - documents.ts 的编辑器耦合面是**闭合的 13 个 model 方法**：
//     getValue/setValue/getValueLength/getLineContent/getLineCount/getLineMaxColumn/
//     getOffsetAt/getPositionAt/getLanguageId/onDidChangeContent/pushEditOperations/dispose
//     + editor.createModel / editor.setModelLanguage / Uri.parse
//   - 浏览器依赖仅 window.* 与 localStorage，无 document/Worker/fetch
//
// 架构定位：本 shim **不是模拟编辑器**，而是把「文档模型」这层转发给 Rust 编辑
// 内核（src/edit 的 rope + txn）。真实 documents store 因此只承担它真正该做的
// 事——标签集合、脏位、会话快照、编码规则——文本本身始终在 Rust 侧。
//
// 与 Rust 的同步通道：宿主在装载前注入 `__kb` 桥对象（kernel bridge），
// 每个 ITextModel 对应一个 Rust 侧 rope 句柄（id）。文本读写经 __kb 同步调用，
// 不排队、不异步（血训：JS 调用与微任务泵交替，异步会让 store 读到陈旧文本）。
//
// 血训遵守：
//   - 不用箭头函数写会被 QuickJS 跨调用持有的回调（QuickJS 下箭头函数体内引用
//     未声明全局会静默失败——R1 单测实证 fired=0）
//   - globalThis 直接赋值，不写 `var globalThis`（var 提升会遮蔽真正全局）

;(function () {
  var G = globalThis

  // —— 内核桥（宿主注入 __kb；缺失时退化为纯内存模型，由 `crabpad-tools check-kernel` 验）——
  // R1-E：宿主 `install_kernel_bridge` 注入 Rust 编辑内核（rope）的同步函数面。
  // 同步是硬要求：store 在同步路径读 getValue（保存取全文/查找取文本），异步桥会
  // 让 store 读到陈旧文本（表现为「保存写回旧内容」这类难定位故障）。
  var kb = G.__kb || null
  var nextModelId = 1
  /** id → { text, langId, uriStr, listeners: [], disposed }（无 __kb 时的退化表） */
  var models = new Map()

  function kbCreate(text, langId, uriStr) {
    if (kb && typeof kb.kernelCreate === 'function') {
      // A.17 单一 rope：带 URI 时走 kernelCreateAt —— 命中宿主登记（同路径）则
      // **绑定宿主 Surface 的那份 rope**（前端 model 与编辑视口共用一份文本），
      // 未命中（未保存标签 / 无宿主登记）由宿主新建独立 rope。
      if (uriStr && typeof kb.kernelCreateAt === 'function') {
        return kb.kernelCreateAt(text, langId, String(uriStr))
      }
      return kb.kernelCreate(text, langId)
    }
    var id = nextModelId++
    models.set(id, { text: text, langId: langId })
    return id
  }
  function kbGetValue(id) {
    if (kb && typeof kb.kernelGetValue === 'function') return kb.kernelGetValue(id)
    var m = models.get(id)
    return m ? m.text : ''
  }
  function kbSetValue(id, text) {
    if (kb && typeof kb.kernelSetValue === 'function') return kb.kernelSetValue(id, text)
    var m = models.get(id)
    if (m) m.text = text
  }
  function kbReplaceRange(id, start, end, text) {
    if (kb && typeof kb.kernelReplaceRange === 'function') {
      return kb.kernelReplaceRange(id, start, end, text)
    }
    var m = models.get(id)
    if (!m) return false
    m.text = m.text.slice(0, start) + text + m.text.slice(end)
    return true
  }
  function kbGetLanguage(id) {
    if (kb && typeof kb.kernelGetLanguage === 'function') return kb.kernelGetLanguage(id)
    var m = models.get(id)
    return m ? m.langId : 'plaintext'
  }
  function kbSetLanguage(id, langId) {
    if (kb && typeof kb.kernelSetLanguage === 'function') return kb.kernelSetLanguage(id, langId)
    var m = models.get(id)
    if (m) m.langId = langId
  }
  function kbDispose(id) {
    if (kb && typeof kb.kernelDispose === 'function') return kb.kernelDispose(id)
    models.delete(id)
  }
  /** 行/位换算优先走内核（CJK 与编辑器口径由 Rust 单一实现兜底） */
  function kbLineCount(id) {
    if (kb && typeof kb.kernelLineCount === 'function') return kb.kernelLineCount(id)
    return lineCount(kbGetValue(id))
  }
  function kbLineContent(id, line) {
    if (kb && typeof kb.kernelLineContent === 'function') return kb.kernelLineContent(id, line)
    return lineContent(kbGetValue(id), line)
  }
  function kbPositionAt(id, offset) {
    if (kb && typeof kb.kernelPositionAt === 'function') {
      var s = String(kb.kernelPositionAt(id, offset)).split(',')
      return { lineNumber: Number(s[0]), column: Number(s[1]) }
    }
    return positionAt(kbGetValue(id), offset)
  }
  function kbOffsetAt(id, pos) {
    var ln = pos && pos.lineNumber ? pos.lineNumber : 1
    var col = pos && pos.column ? pos.column : 1
    if (kb && typeof kb.kernelOffsetAt === 'function') return kb.kernelOffsetAt(id, ln, col)
    return offsetAt(kbGetValue(id), { lineNumber: ln, column: col })
  }

  /** 模型内容变更后广播（documents.ts 的 onDidChangeContent → 置脏/状态刷新） */
  function fireContentChanged(id, isFlush, changes) {
    var m = models.get(id)
    if (!m) return
    m.version++
    for (var i = 0; i < m.listeners.length; i++) {
      var fn = m.listeners[i]
      if (typeof fn === 'function') {
        fn({
          versionId: m.version,
          isFlush: isFlush === true,
          changes: changes || [],
        })
      }
    }
  }

  // Private AppFull state feedback. This revision counts native edits only; JS
  // writes already fire synchronously below. Never look up by active tab/path.
  G.__crabpadNativeEdit = function (handle, revision) {
    var m = models.get(handle)
    if (!m || !Number.isSafeInteger(revision) || revision <= m.nativeRevision) return
    m.nativeRevision = revision
    fireContentChanged(handle, false, [])
  }

  // —— 文本工具（与编辑器语义对齐）——
  /** 行数（编辑器：空文本 = 1 行；末尾换行不额外计一行）。
   *  入参防御（R3）：句柄未就绪时 kbGetValue 可能返回 undefined——新标签建模型与
   *  store 落位之间有一拍空窗。按空文本处理而非抛错，否则 undefined.length 会把
   *  整壳读炸（实证：probe-find 全链路 error）。 */
  function lineCount(text) {
    if (typeof text !== 'string') return 1
    if (text.length === 0) return 1
    var n = 1
    for (var i = 0; i < text.length; i++) {
      if (text.charCodeAt(i) === 10) n++
    }
    // 编辑器语义：以 \n 结尾时行数 = 分隔符数（不额外加一）
    if (text.charCodeAt(text.length - 1) === 10) n--
    return n
  }
  /** 第 lineNumber(1-based) 行内容（不含换行）；入参防御同 lineCount */
  function lineContent(text, lineNumber) {
    if (typeof text !== 'string') return ''
    var lines = text.split('\n')
    var idx = lineNumber - 1
    if (idx < 0 || idx >= lines.length) return ''
    var s = lines[idx]
    // 去尾部 \r（CRLF 归属换行，不计入行内容）
    if (s.length > 0 && s.charCodeAt(s.length - 1) === 13) s = s.slice(0, -1)
    return s
  }
  /** 行最大列（编辑器：1 + 视觉长度；用码点计以避免代理对错位） */
  function lineMaxColumn(text, lineNumber) {
    var s = lineContent(text, lineNumber)
    var n = 0
    for (var i = 0; i < s.length; i++) {
      var c = s.charCodeAt(i)
      // 高低代理对合一个码点
      if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) i++
      n++
    }
    return n + 1
  }
  /** offset → {lineNumber, column}（均 1-based） */
  function positionAt(text, offset) {
    if (offset < 0) offset = 0
    if (offset > text.length) offset = text.length
    var line = 1
    var lineStart = 0
    for (var i = 0; i < offset; i++) {
      if (text.charCodeAt(i) === 10) {
        line++
        lineStart = i + 1
      }
    }
    return { lineNumber: line, column: offset - lineStart + 1 }
  }
  /** {lineNumber, column} → offset（超出范围钳位） */
  function offsetAt(text, pos) {
    var target = pos && pos.lineNumber ? pos.lineNumber : 1
    var col = pos && pos.column ? pos.column : 1
    var line = 1
    var i = 0
    while (i < text.length && line < target) {
      if (text.charCodeAt(i) === 10) line++
      i++
    }
    if (line < target) return text.length
    var start = i
    var want = col - 1
    var got = 0
    while (i < text.length && got < want && text.charCodeAt(i) !== 10) {
      i++
      got++
    }
    return start + got
  }

  // —— ITextModel 代理 ——
  function createTextModel(handle, langId, uriStr) {
    var listeners = []
    var disposed = false
    // 登记元信息**不得抹掉已有记录**：无 `__kb` 时 `kbCreate` 把文本写进这张表，
    // 这里整体覆盖会让退化路径的 `getValue()` 返回 undefined（血训：Node 预检自带
    // 假 `__kb`，从不走这条分支，所以缺陷一直活着——搬进宿主预检才第一次被跑到）。
    var rec = models.get(handle)
    if (!rec) models.set(handle, rec = {})
    Object.assign(rec, { langId: langId, uriStr: uriStr, listeners: listeners, version: 1, nativeRevision: 0 })

    var model = {
      __kbHandle: handle,
      getVersionId: function () { return rec.version },
      getValue: function () {
        return kbGetValue(handle)
      },
      setValue: function (text) {
        if (disposed) return
        kbSetValue(handle, String(text == null ? '' : text))
        fireContentChanged(handle, false, [])
      },
      getValueLength: function () {
        return kbGetValue(handle).length
      },
      getLineCount: function () {
        return kbLineCount(handle)
      },
      getLineContent: function (lineNumber) {
        return kbLineContent(handle, lineNumber)
      },
      getLineMaxColumn: function (lineNumber) {
        return lineMaxColumn(kbLineContent(handle, lineNumber))
      },
      getPositionAt: function (offset) {
        return kbPositionAt(handle, offset)
      },
      getOffsetAt: function (pos) {
        return kbOffsetAt(handle, pos)
      },
      getLanguageId: function () {
        return kbGetLanguage(handle)
      },
      setLanguageId: function (id) {
        kbSetLanguage(handle, id)
      },
      /** 编辑操作：逐个 op 落到内核 rope（range → offset 换算由内核口径统一）。
       *  多次 op 时按**从后往前**应用，避免前一次编辑使后一次的 offset 漂移
       *  （编辑器的 ops 语义是相对当前内容顺序应用，但它们的 range 都在同一
       *   次调用内按原始文本给出——倒序应用才不互相污染）。 */
      pushEditOperations: function (_sel, ops, _cursorState) {
        if (disposed) return null
        var list = []
        for (var i = 0; i < (ops ? ops.length : 0); i++) {
          var op = ops[i]
          var range = op && op.range
          if (!range) continue
          var start = kbOffsetAt(handle, range.getStartPosition())
          var end = kbOffsetAt(handle, range.getEndPosition())
          if (end < start) {
            var t = start
            start = end
            end = t
          }
          list.push({ start: start, end: end, text: op.text || '' })
        }
        list.sort(function (a, b) {
          return b.start - a.start
        })
        for (var j = 0; j < list.length; j++) {
          kbReplaceRange(handle, list[j].start, list[j].end, list[j].text)
        }
        fireContentChanged(handle, false, [])
        return null
      },
      onDidChangeContent: function (fn) {
        listeners.push(fn)
        return {
          dispose: function () {
            var i = listeners.indexOf(fn)
            if (i >= 0) listeners.splice(i, 1)
          },
        }
      },
      dispose: function () {
        if (disposed) return
        disposed = true
        listeners.length = 0
        models.delete(handle)
        kbDispose(handle)
      },
      uri: { toString: function () { return uriStr } },
      _isDisposed: function () {
        return disposed
      },
    }
    // 模型同样用 Proxy 兜底：编辑器的 ITextModel 面很宽（setProperty/
    // getOptions/detectIndentation/pushStackElement/applyEdits/…），新架构下
    // 文本与编辑语义在 Rust rope，未实现的方法不应让整壳崩。
    // 返回 undefined 的错误用法会在日志里现形（__missing 可诊断）。
    var recorded = model
    return new Proxy(recorded, {
      get: function (target, prop) {
        if (prop in target) return target[prop]
        if (typeof prop !== 'string') return undefined
        if (!target.__missing) target.__missing = []
        target.__missing.push(prop)
        return function () {
          return undefined
        }
      },
    })
  }

  // —— 编辑器全局形状 ——
  var uriStore = Object.create(null)
  function makeUri(str) {
    if (uriStore[str]) return uriStore[str]
    var u = {
      scheme: 'inmemory',
      path: str,
      toString: function () { return str },
    }
    uriStore[str] = u
    return u
  }

  var editorApi = {
    createModel: function (text, langId, uri) {
      var uriStr = uri && uri.toString ? uri.toString() : ''
      // 先定 URI 再建 rope：宿主按 URI 绑定（A.17 单一 rope），无 URI 用 inmemory 占位
      var handle = kbCreate(String(text == null ? '' : text), langId || 'plaintext', uriStr)
      if (!uriStr) uriStr = 'inmemory://model-' + handle
      return createTextModel(handle, langId || 'plaintext', uriStr)
    },
    setModelLanguage: function (model, langId) {
      if (model && typeof model.setLanguageId === 'function') model.setLanguageId(langId)
    },
    /** 编辑器实例面（R1：控件树由 vline 承载，此处只满足 store/组件的调用点）。
     *  键位由宿主 winit 侧按 keys.ts 键位表分发，JS 侧不注册键位命令。 */
    create: function (_element, options) {
      var selected = options && options.model || null
      var inst = {
        getModel: function () { return selected },
        setModel: function (model) { selected = model || null },
        /** 编辑命令：内核在宿主 Rust 侧，转发经入口注入的 __crabpadEditorAction
         *  （chrome 私有 act 通道 → AppShell::run_editor_action）。 */
        getAction: function (id) {
          return {
            run: function () {
              if (typeof G.__crabpadEditorAction === 'function') G.__crabpadEditorAction(String(id))
            },
          }
        },
        trigger: function () {},
        getPosition: function () { return { lineNumber: 1, column: 1 } },
        setPosition: function () {},
        getSelection: function () { return null },
        setSelection: function () {},
        revealLine: function () {},
        revealLineInCenter: function () {},
        revealPosition: function () {},
        focus: function () {},
        hasTextFocus: function () { return false },
        updateOptions: function () {},
        layout: function () {},
        dispose: function () { selected = null },
        getOption: function () { return undefined },
        setValue: function (text) { if (selected) selected.setValue(text) },
        getValue: function () { return selected ? selected.getValue() : '' },
        executeEdits: function () { return true },
        pushUndoStop: function () { return true },
        getScrollTop: function () { return 0 },
        setScrollTop: function () {},
        getVisibleRanges: function () { return [] },
        getDomNode: function () { return null },
        getContribution: function () { return null },
        /** 装饰集合（查找命中高亮/当前行/括号匹配）：新架构下高亮由 Rust 侧
         *  EditorSurface 按 find_hits 绘制，此处返回可 set/clear 的空句柄
         *  ——组件调用后不崩，视觉由 Rust 出（不假装 JS 能画）。 */
        createDecorationsCollection: function (decorations) {
          var current = decorations || []
          return {
            set: function (d) { current = d || [] },
            get: function () { return current },
            clear: function () { current = [] },
            append: function (d) { current = current.concat(d || []) },
            getRanges: function () { return current },
            length: 0,
          }
        },
        deltaDecorations: function (oldDec, newDec) { void oldDec; return (newDec || []).map(function (_, i) { return 'd' + i }) },
        getModelDecorations: function () { return [] },
        /** 视图状态（切标签存/取滚动与光标） */
        saveViewState: function () { return null },
        restoreViewState: function () {},
        setScrollPosition: function () {},
        getScrollHeight: function () { return 0 },
        getLayoutInfo: function () { return { width: 0, height: 0, contentWidth: 0, contentHeight: 0 } },
        onDidLayoutChange: function () { return { dispose: function () {} } },
      }
      // 兜底：编辑器实例有大量 onXxx 事件订阅 + 少量杂项方法。
      // 逐个列举既不可靠（漏一个就 TypeError，且错误信息只给压缩后的属性名）
      // 也无意义——新架构下这些事件全部由 Rust 控件层产出。故用 Proxy 兜底：
      //   · 未定义的 on* 方法 → 返回可 dispose 的订阅句柄
      //   · 其它未定义方法 → 记录到 __missing 供诊断，返回 undefined 不抛
      // 用 Proxy 而非穷举：血训「逐个补 API 会一直漏」。
      var recorded = inst
      return new Proxy(recorded, {
        get: function (target, prop) {
          if (prop in target) return target[prop]
          if (typeof prop !== 'string') return undefined
          if (prop.charCodeAt(0) === 111 /* 'o' */ && prop.charCodeAt(1) === 110 /* 'n' */) {
            return function () {
              return { dispose: function () {} }
            }
          }
          if (!target.__missing) target.__missing = []
          target.__missing.push(prop)
          return function () {
            return undefined
          }
        },
      })
    },
    /** DiffEditor（P4 文件对比/三栏合并）：新架构由 Rust 内核 edit/diff.rs 承担，
     *  此处仅满足组件调用点（getLineChanges 空 = 无差异） */
    createDiffEditor: function () {
      return {
        setModel: function () {},
        getModel: function () { return { original: null, modified: null } },
        getLineChanges: function () { return [] },
        onDidUpdateDiff: function () { return { dispose: function () {} } },
        updateOptions: function () {},
        layout: function () {},
        dispose: function () {},
      }
    },
    /** 编辑器可选项/枚举（组件读取 updateOptions 时可能引用） */
    EditorOption: {},
    ScrollType: { Smooth: 0, Immediate: 1 },
    WrappingIndent: { None: 0, Same: 1, Indent: 2, DeepIndent: 3 },
    CursorChangeReason: { NotSet: 0, ContentFlush: 1, RecoverFromMarkers: 2, Explicit: 3 },
  }

  var editorApi = {
    editor: editorApi,
    Uri: { parse: makeUri },
    languages: {
      register: function () {},
      registerTokensProviderFactory: function () {},
      setLanguageConfiguration: function () {},
      onLanguageEncountered: function () {},
      registerCompletionItemProvider: function () { return { dispose: function () {} } },
    },
    Range: function (a, b, c, d) {
      this.startLineNumber = a
      this.startColumn = b
      this.endLineNumber = c
      this.endColumn = d
    },
    MarkerSeverity: { Error: 8, Warning: 4, Info: 2, Hint: 1 },
  }
  // 便捷方法：range 取位置（pushEditOperations 消费）
  editorApi.Range.prototype.getStartPosition = function () {
    return { lineNumber: this.startLineNumber, column: this.startColumn }
  }
  editorApi.Range.prototype.getEndPosition = function () {
    return { lineNumber: this.endLineNumber, column: this.endColumn }
  }

  G.crabpadEditor = editorApi
  // loadEditorApi() 里 `if (window.crabpadEditor) return Promise.resolve(window.crabpadEditor)` 的命中点
  G.__editorShimInstalled = true

  // —— localStorage 最小实现（documents.ts 3 处 + settings.ts）——
  if (!G.localStorage) {
    var store = Object.create(null)
    G.localStorage = {
      getItem: function (k) {
        return Object.prototype.hasOwnProperty.call(store, k) ? store[k] : null
      },
      setItem: function (k, v) {
        store[k] = String(v)
      },
      removeItem: function (k) {
        delete store[k]
      },
      clear: function () {
        store = Object.create(null)
      },
      key: function (i) {
        return Object.keys(store)[i] || null
      },
      get length() {
        return Object.keys(store).length
      },
    }
  }

  // —— 真定时器（documents.ts 的未保存标签嗅探 + naive 的组件内延时依赖；
  //    计数桩回调不执行 → 嗅探永不触发、`useDeferredTrue` 的子菜单永远不开。
  //    宿主每帧调 `__editorShimTick` 驱动到期回调）——
  var timers = []
  var nextTimerId = 1
  // 虚拟时钟偏移（毫秒）：截图档背靠背出帧，真实墙钟走不满 300ms，组件内延时
  // 永不到期 → 只能按步进前跳（`__vlineAdvanceTimers`）。真实窗口里恒为 0，
  // 宿主逐帧 pump 走墙钟，观感与浏览器一致。
  var clockOffset = 0
  var nowFn = function () {
    return (typeof G.__vlineNowMs === 'function' ? G.__vlineNowMs()
      : typeof G.__nowMs === 'function' ? G.__nowMs() : Date.now()) + clockOffset
  }
  G.setTimeout = function (fn, delay) {
    var id = nextTimerId++
    timers.push({ id: id, fn: fn, due: nowFn() + (delay || 0), repeat: 0 })
    return id
  }
  G.clearTimeout = function (id) {
    for (var i = 0; i < timers.length; i++) {
      if (timers[i].id === id) {
        timers.splice(i, 1)
        return
      }
    }
  }
  G.setInterval = function (fn, delay) {
    var id = nextTimerId++
    timers.push({ id: id, fn: fn, due: nowFn() + (delay || 0), repeat: delay || 0 })
    return id
  }
  G.clearInterval = function (id) {
    G.clearTimeout(id)
  }
  // CSS phases must wait for a later host pump, not host-shims' synchronous rAF.
  G.requestAnimationFrame = function (fn) {
    return G.setTimeout(function () { fn(nowFn()) }, 16)
  }
  G.cancelAnimationFrame = function (id) { G.clearTimeout(id) }
  /** 宿主 pump 每帧调用：执行到期回调（回调内可再排定时器） */
  G.__editorShimTick = function () {
    var now = nowFn()
    var due = []
    for (var i = timers.length - 1; i >= 0; i--) {
      var t = timers[i]
      // 循环定时器**不执行**（留在表里）：会议 5s 状态兜底轮询、自动保存、备份
      // 等长周期任务原本就由宿主自己的节拍驱动，放开 pump 会把它们一起叫醒，
      // 属另一批次。一次性定时器才是组件内延时（子菜单展开、动画收束）的载体。
      if (t.repeat > 0 || t.due > now) continue
      timers.splice(i, 1)
      due.push(t.fn)
    }
    for (var j = 0; j < due.length; j++) {
      try {
        due[j]()
      } catch (e) {
        if (G.console && G.console.warn) G.console.warn('[editor-shim] 定时器回调异常')
      }
    }
    return due.length
  }
  /** 下一个**待执行**一次性定时器的剩余真实毫秒；无待办返回 -1。
   *  宿主据此决定要不要建「到点唤醒帧」——没有定时器时零唤醒、零重绘。 */
  G.__vlineTimerWaitMs = function () {
    var now = nowFn()
    var best = -1
    for (var i = 0; i < timers.length; i++) {
      var t = timers[i]
      if (t.repeat > 0) continue
      var left = t.due - now
      if (left <= 0) return 0
      if (best < 0 || left < best) best = left
    }
    return best
  }
  /** 截图档专用：虚拟时钟前跳 `ms` 毫秒后排空到期链（回调里再排的 0 延时也跑完），
   *  返回执行的回调数。真实窗口不要用——pump 走墙钟即可。 */
  G.__vlineAdvanceTimers = function (ms) {
    var d = Number(ms) || 0
    if (d > 0) clockOffset += d
    var ran = 0
    for (var round = 0; round < 8; round++) {
      var n = G.__editorShimTick()
      ran += n
      if (!n) break
    }
    return ran
  }

  // —— document 最小实现（R1-C：真实 chrome 组件的全局监听器 + 剪贴板兜底）——
  //
  // 实测依赖面（`crabpad-tools check-chrome` 末段的 shim 覆盖清单 survey；
  //   原 probe-chrome.cjs → check-chrome.cjs，第十五批 D 起住 src/tools/check.rs）：
  // MenuBar/StatusBar 的 onMounted 注册
  // document.addEventListener('mousedown'|'keydown'|'pointerdown')，
  // clipboard.ts 回退路径用 createElement('textarea') + execCommand。
  // QuickJS 无 document → 组件 setup 抛 ReferenceError（整个 chrome 渲染中断），
  // 故必须提供。语义：监听器登记到宿主可在需要时派发（点外部收起菜单等），
  // 元素面是最小桩（真实布局/命中由 Rust 控件层负责，这里不模拟 DOM）。
  //
  // 入口的第一个 import 是 host-shims.js，naive 档（ui.js / app.js 那些不装本模块的
  // 入口）在那里就建了一个最小 document。这里**合并而不是让位**：CSS 变量表与文档级
  // 监听器是宿主在读的（`__editorShimCssDiag` 供主题/字体落 Rust 层，
  // `__editorShimDispatchDoc` 供点外部收起浮层），让位等于这两条通道静默断线。
  {
    var docListeners = Object.create(null)
    // CSS 变量表（App.vue 经 document.documentElement.style.setProperty 写主题/字体变量，
    // 经 <style> 元素 textContent 写 :root[data-theme] 覆盖层）——新架构下这些变量
    // 由 Rust 渲染层消费（sheet.rs 的受控样式表按变量取值），故此表**必须真存**
    // 并经 __editorShimCssDiag 暴露给宿主读取，不能做空桩。
    var cssVars = Object.create(null)
    var cssTexts = []
    var styleEl = function () {
      return {
        setProperty: function (k, v) {
          cssVars[k] = String(v)
        },
        removeProperty: function (k) {
          var old = cssVars[k]
          delete cssVars[k]
          return old
        },
        getPropertyValue: function (k) {
          return cssVars[k] || ''
        },
        cssText: '',
      }
    }
    var makeStyleObj = styleEl

    // —— 插件脚本执行（P-A 原生线）——
    // <script> 语义最小实现：src → 宿主 `__crabpadPluginAsset`（只读插件目录内文件）
    // → 间接 eval 于全局作用域。用间接 eval 的两个理由：
    //   1) UMD 顶层 `(function(g){...})(this)` 的 this 必须是 window；
    //   2) 脚本里的 var 声明落全局（浏览器 <script> 同语义），不污染 shim 闭包。
    // 失败（读不到/执行抛错）返回 false，由 appendChild 走 onerror 分支。
    var evalPluginScript = function (src) {
      var reader = G.__crabpadPluginAsset
      if (typeof reader !== 'function') return false
      var code = ''
      try {
        code = reader(String(src))
      } catch (e) {
        code = ''
      }
      if (!code) return false
      // 产品 bundle 使用 CommonJS。插件资源模拟浏览器 <script>，UMD 应走全局分支。
      // 暂时隐藏加载器绑定，保留顶层 this 和全局声明语义，脚本抛错也恢复宿主绑定。
      var loaderGlobals = ['module', 'exports', 'define']
      var savedGlobals = loaderGlobals.map(function (name) {
        return Object.getOwnPropertyDescriptor(G, name)
      })
      try {
        for (var i = 0; i < loaderGlobals.length; i++) {
          if (savedGlobals[i]) Object.defineProperty(G, loaderGlobals[i], { value: undefined })
        }
        ;(0, eval)(code)
        return true
      } catch (e) {
        if (G.console && G.console.warn) {
          G.console.warn('[editor-shim] 插件脚本执行失败: ' + String(src))
        }
        return false
      } finally {
        for (var i = 0; i < loaderGlobals.length; i++) {
          if (savedGlobals[i]) Object.defineProperty(G, loaderGlobals[i], savedGlobals[i])
        }
      }
    }
    // vueuc Follower 的 `ensureViewBoundingRect()` 在文档里找不到
    // `#v-binder-view-measurer` 时现建一个 div 并读它的 rect，用它把 right/bottom
    // 归一成「距视口」。几何权威在 Rust 布局层，视口随 `VLINE.setRects` 同批回传。
    var viewRect = function () {
      var vp = G.__vlineViewport || { w: 0, h: 0 }
      return { x: 0, y: 0, left: 0, top: 0, width: vp.w, height: vp.h, right: vp.w, bottom: vp.h }
    }
    var docEl = {
      style: makeStyleObj(),
      // dataset：App.vue 用 document.documentElement.dataset.theme = 'dark'|'light'|'green'
      // 设主题（CSS 选择器 :root[data-theme]）。新架构下主题由宿主读取后转
      // Rust ThemeKind，故 dataset 必须真存（不能空对象——赋值会 TypeError）。
      dataset: {},
      getBoundingClientRect: viewRect,
      setAttribute: function () {},
      removeAttribute: function () {},
      getAttribute: function () { return null },
      appendChild: function (child) {
        // <script>：同步执行（经 __crabpadPluginAsset 取源码）并按 load/error 回调
        // scriptInject.ts 的挂载 Promise——插件 main.js 与预览库 UMD 都走这条。
        if (child && child.tagName === 'SCRIPT') {
          var ok = evalPluginScript(child.src || '')
          try {
            var cb = ok ? child.onload : child.onerror
            if (typeof cb === 'function') cb({ type: ok ? 'load' : 'error', target: child })
          } catch (e) {
            if (G.console && G.console.warn) {
              G.console.warn('[editor-shim] 脚本回调异常: ' + String(child.src || ''))
            }
          }
          return child
        }
        // <style> 注入：记录其 textContent（主题覆盖层）
        if (child && typeof child.textContent === 'string' && child.textContent) {
          cssTexts.push(child.textContent)
        }
        return child
      },
      removeChild: function () {},
      addEventListener: function () {},
      removeEventListener: function () {},
      classList: { add: function () {}, remove: function () {}, toggle: function () {} },
    }
    var richDocument = {
      addEventListener: function (type, fn) {
        if (!docListeners[type]) docListeners[type] = []
        docListeners[type].push(fn)
      },
      removeEventListener: function (type, fn) {
        var arr = docListeners[type]
        if (!arr) return
        var i = arr.indexOf(fn)
        if (i >= 0) arr.splice(i, 1)
      },
      createElement: function (tag) {
        var el = {
          tagName: String(tag).toUpperCase(),
          style: makeStyleObj(),
          getBoundingClientRect: viewRect,
          textContent: '',
          // <script> 注入字段（scriptInject.ts 写 src/async/onload/onerror，失败路径调 remove）
          src: '',
          async: false,
          onload: null,
          onerror: null,
          parentNode: null,
          remove: function () {},
          setAttribute: function () {},
          removeAttribute: function () {},
          getAttribute: function () { return null },
          appendChild: function () {},
          removeChild: function () {},
          addEventListener: function () {},
          removeEventListener: function () {},
          classList: { add: function () {}, remove: function () {}, toggle: function () {} },
        }
        return el
      },
      createTextNode: function () {
        return {}
      },
      querySelector: function () {
        return null
      },
      querySelectorAll: function () {
        return []
      },
      getElementById: function () {
        return null
      },
      execCommand: function () {
        return true
      },
      body: docEl,
      head: docEl,
      documentElement: docEl,
      baseURI: 'https://app.local/',
    }
    if (G.document) {
      for (var key in richDocument) {
        if (G.document.__vlineDocument && (key === 'addEventListener' || key === 'removeEventListener')) continue
        if (Object.prototype.hasOwnProperty.call(richDocument, key)) G.document[key] = richDocument[key]
      }
    } else {
      G.document = richDocument
    }
    /** 宿主读取 CSS 变量 / 主题 / 注入样式（主题与字体落到 Rust 渲染层） */
    G.__editorShimCssDiag = function () {
      return JSON.stringify({
        vars: cssVars,
        styles: cssTexts,
        theme: docEl.dataset.theme || '',
      })
    }
    /** 宿主派发文档级事件（点外部收起菜单/Escape 等；控件层命中后调用） */
    G.__editorShimDispatchDoc = function (type, ev) {
      if (G.document.__vlineDocument) return G.__vlineDispatchDocument(type, ev || {})
      var arr = docListeners[type]
      if (!arr) return 0
      var n = 0
      for (var i = 0; i < arr.slice().length; i++) {
        try {
          arr[i](ev || { type: type, target: null, preventDefault: function () {}, stopPropagation: function () {} })
          n++
        } catch (e) {
          if (G.console && G.console.warn) G.console.warn('[editor-shim] document 监听器异常')
        }
      }
      return n
    }
  }

  // —— navigator 最小实现（clipboard 通道）——
  // host-shims 的 naive 桩先跑时已建好 navigator（ua/platform/language 供 naive
  // 的浏览器探测求值期读），这里只补自己这条 clipboard 通道，不整体覆盖。
  if (!G.navigator) G.navigator = {}
  if (!G.navigator.clipboard) {
    G.navigator.clipboard = {
      writeText: function () {
        return Promise.resolve()
      },
      readText: function () {
        return Promise.resolve('')
      },
    }
  }
  if (!G.navigator.userAgent) G.navigator.userAgent = 'CrabPad/QuickJS'

  // —— URL（R1-E 实测缺口：QuickJS 无 URL 构造器）——
  //
  // 用途（真实链路，非测试专属）：plugins/host.ts 模块加载期即算
  // `new URL('plugins/', document.baseURI).href`；plugins/registry.ts 用
  // new URL(路径, 根).href 拼主题/图标/monarch 资源 URL。缺它会在**模块求值期**
  // 抛 ReferenceError → 整壳装载失败（不是运行时小故障）。
  //
  // 语义：实现 RFC 3986 的常用子集——绝对 URL 原样返回；相对路径按 base 解析
  // （含 "./" "../" 归一）。新架构下资源由宿主提供（app.local 协议映射），
  // 拼出的 URL 字符串即宿主侧要解析的键，故此处**只需正确拼接**，不需真实取网络。
  if (!G.URL) {
    var parseUrl = function (input, base) {
      var s = String(input == null ? '' : input)
      var b = base == null ? '' : String(base)
      // 已是绝对 URL（scheme:）→ 原样
      if (/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(s)) return s
      // base 的 scheme://host 前缀（含末尾 / 的目录部分）
      var m = /^([a-zA-Z][a-zA-Z0-9+.-]*:\/\/[^/?#]*)([^?#]*)/.exec(b)
      if (!m) {
        // base 非绝对 → 退化为裸拼接（无 scheme 场景）
        return s
      }
      var origin = m[1]
      var basePath = m[2] || '/'
      var merged
      if (s.charAt(0) === '/') {
        merged = s
      } else {
        // 相对：base 目录 + 相对段
        var dir = basePath.slice(0, basePath.lastIndexOf('/') + 1)
        merged = dir + s
      }
      // 归一 "./" 与 "../"
      var segs = merged.split('/')
      var out = []
      for (var i = 0; i < segs.length; i++) {
        var seg = segs[i]
        if (seg === '.' || seg === '') {
          if (i === segs.length - 1) out.push('')
          continue
        }
        if (seg === '..') {
          if (out.length > 0) out.pop()
          continue
        }
        out.push(seg)
      }
      // 血训：origin 不含末尾斜杠，直接拼 out.join('/') 会得到
      // `https://app.localplugins/`（pluginsBase 全错、插件资源全部取不到）。
      var tail = out.join('/')
      if (tail.charAt(0) !== '/') tail = '/' + tail
      return origin + tail
    }
    G.URL = function URL(input, base) {
      this.href = parseUrl(input, base)
      this.toString = function () {
        return this.href
      }
      var mm = /^([a-zA-Z][a-zA-Z0-9+.-]*:)\/\/([^/?#]*)([^?#]*)/.exec(this.href)
      this.protocol = mm ? mm[1] : ''
      this.host = mm ? mm[2] : ''
      this.pathname = mm ? mm[3] : this.href
    }
    G.URL.prototype.toString = function () {
      return this.href
    }
    /** 供宿主取资源键（拼出的 URL 即宿主 app.local 映射键） */
    G.URL.createObjectURL = function () {
      return 'blob:stub'
    }
    G.URL.revokeObjectURL = function () {}
  }

  // —— Blob（仅被 Worker 兜底路径引用；QuickJS 无 Worker，给最小桩防装载期崩）——
  if (!G.Blob) {
    G.Blob = function Blob(parts) {
      this.size = (parts && parts.length) || 0
      this.type = ''
    }
  }

  // —— fetch（插件资源装载用）：经宿主 `__crabpadPluginAsset` 读插件目录内文件 ——
  // 用途：plugins/registry.ts 的 loadPluginTheme（主题 JSON 走 res.json()）。
  // 语义：Response 最小面 {ok,status,url,text(),json()}；取不到资源时 reject
  // （调用方 catch 后告警不阻断——静态贡献保留）。
  if (!G.fetch) {
    G.fetch = function fetch(url) {
      var key = String(url)
      var reader = G.__crabpadPluginAsset
      var body = ''
      if (typeof reader === 'function') {
        try {
          body = reader(key)
        } catch (e) {
          body = ''
        }
      }
      if (!body) return Promise.reject(new Error('fetch 取不到资源: ' + key))
      return Promise.resolve({
        ok: true,
        status: 200,
        url: key,
        text: function () {
          return Promise.resolve(body)
        },
        json: function () {
          return new Promise(function (resolve, reject) {
            try {
              resolve(JSON.parse(body))
            } catch (e) {
              reject(e)
            }
          })
        },
      })
    }
  }

  // —— 诊断面（冒烟断言用）——
  G.__editorShimDiag = function () {
    var ks = null
    try {
      ks = kb && typeof kb.kernelStats === 'function' ? JSON.parse(kb.kernelStats()) : null
    } catch (e) {
      ks = 'ERR'
    }
    return JSON.stringify({
      models: models.size,
      timers: timers.length,
      hasKb: kb !== null,
      kernel: ks,
      installed: true,
    })
  }
})()
