// monaco shim（R1-B）：让真实 ui/src/stores/documents.ts 在 QuickJS 零改动装载。
//
// 设计判据（tools/probe-stores.cjs 实测，非推测）：
//   - documents.ts 的 Monaco 耦合面是**闭合的 13 个 model 方法**：
//     getValue/setValue/getValueLength/getLineContent/getLineCount/getLineMaxColumn/
//     getOffsetAt/getPositionAt/getLanguageId/onDidChangeContent/pushEditOperations/dispose
//     + editor.createModel / editor.setModelLanguage / Uri.parse
//   - 浏览器依赖仅 window.* 与 localStorage，无 document/Worker/fetch
//
// 架构定位：本 shim **不是模拟 Monaco**，而是把「文档模型」这层转发给 Rust 编辑
// 内核（gui/src/edit 的 rope + txn）。真实 documents store 因此只承担它真正该做的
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

  // —— 内核桥（宿主注入 __kb；缺失时退化为纯内存模型，供 Node 预检）——
  var kb = G.__kb || null
  var nextModelId = 1
  /** id → { text, langId, uriStr, listeners: [], disposed } */
  var models = new Map()

  function kbCreate(text, langId) {
    if (kb && typeof kb.kernelCreate === 'function') {
      return kb.kernelCreate(text, langId)
    }
    return nextModelId++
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
  }

  /** 模型内容变更后广播（documents.ts 的 onDidChangeContent → 置脏/状态刷新） */
  function fireContentChanged(id, isFlush, changes) {
    var m = models.get(id)
    if (!m) return
    for (var i = 0; i < m.listeners.length; i++) {
      var fn = m.listeners[i]
      if (typeof fn === 'function') {
        fn({
          isFlush: isFlush === true,
          changes: changes || [],
        })
      }
    }
  }

  // —— 文本工具（与 Monaco 语义对齐）——
  /** 行数（Monaco：空文本 = 1 行；末尾换行不额外计一行） */
  function lineCount(text) {
    if (text.length === 0) return 1
    var n = 1
    for (var i = 0; i < text.length; i++) {
      if (text.charCodeAt(i) === 10) n++
    }
    // Monaco 语义：以 \n 结尾时行数 = 分隔符数（不额外加一）
    if (text.charCodeAt(text.length - 1) === 10) n--
    return n
  }
  /** 第 lineNumber(1-based) 行内容（不含换行） */
  function lineContent(text, lineNumber) {
    var lines = text.split('\n')
    var idx = lineNumber - 1
    if (idx < 0 || idx >= lines.length) return ''
    var s = lines[idx]
    // 去尾部 \r（CRLF 归属换行，不计入行内容）
    if (s.length > 0 && s.charCodeAt(s.length - 1) === 13) s = s.slice(0, -1)
    return s
  }
  /** 行最大列（Monaco：1 + 视觉长度；用码点计以避免代理对错位） */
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
    models.set(handle, { langId: langId, uriStr: uriStr, listeners: listeners })

    var model = {
      __kbHandle: handle,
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
        return lineCount(kbGetValue(handle))
      },
      getLineContent: function (lineNumber) {
        return lineContent(kbGetValue(handle), lineNumber)
      },
      getLineMaxColumn: function (lineNumber) {
        return lineMaxColumn(kbGetValue(handle), lineNumber)
      },
      getPositionAt: function (offset) {
        return positionAt(kbGetValue(handle), offset)
      },
      getOffsetAt: function (pos) {
        return offsetAt(kbGetValue(handle), pos)
      },
      getLanguageId: function () {
        return kbGetLanguage(handle)
      },
      setLanguageId: function (id) {
        kbSetLanguage(handle, id)
      },
      /** 编辑操作：以「整段替换」语义落到 rope（R1 面；R2 细化增量） */
      pushEditOperations: function (_sel, ops, _cursorState) {
        if (disposed) return null
        var text = kbGetValue(handle)
        for (var i = 0; i < (ops ? ops.length : 0); i++) {
          var op = ops[i]
          var range = op.range
          if (!range) continue
          var start = offsetAt(text, range.getStartPosition())
          var end = offsetAt(text, range.getEndPosition())
          if (end < start) {
            var t = start
            start = end
            end = t
          }
          text = text.slice(0, start) + (op.text || '') + text.slice(end)
        }
        kbSetValue(handle, text)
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
    return model
  }

  // —— monaco 全局形状 ——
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
      var handle = kbCreate(String(text == null ? '' : text), langId || 'plaintext')
      var uriStr = uri && uri.toString ? uri.toString() : 'inmemory://model-' + handle
      return createTextModel(handle, langId || 'plaintext', uriStr)
    },
    setModelLanguage: function (model, langId) {
      if (model && typeof model.setLanguageId === 'function') model.setLanguageId(langId)
    },
    /** 编辑器实例面（R1：控件树由 vline 承载，此处只满足 store 的调用点） */
    create: function () {
      return {
        getModel: function () { return null },
        setModel: function () {},
        onDidChangeModelContent: function () { return { dispose: function () {} } },
        getPosition: function () { return { lineNumber: 1, column: 1 } },
        setPosition: function () {},
        focus: function () {},
        dispose: function () {},
        updateOptions: function () {},
        layout: function () {},
      }
    },
    defineTheme: function () {},
    setTheme: function () {},
    createDiffEditor: function () {
      return {
        setModel: function () {},
        getLineChanges: function () { return [] },
        onDidUpdateDiff: function () { return { dispose: function () {} } },
        dispose: function () {},
        layout: function () {},
      }
    },
  }

  var monacoApi = {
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
  monacoApi.Range.prototype.getStartPosition = function () {
    return { lineNumber: this.startLineNumber, column: this.startColumn }
  }
  monacoApi.Range.prototype.getEndPosition = function () {
    return { lineNumber: this.endLineNumber, column: this.endColumn }
  }

  G.monaco = monacoApi
  // loadMonaco() 里 `if (window.monaco) return Promise.resolve(window.monaco)` 的命中点
  G.__monacoShimInstalled = true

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

  // —— 真定时器（documents.ts 的未保存标签嗅探依赖；原计数桩回调不执行 ——
  //    → 嗅探永不触发。宿主 pump 每帧调 __monacoShimTick 驱动到期回调）——
  var timers = []
  var nextTimerId = 1
  var nowFn = function () {
    return typeof G.__nowMs === 'function' ? G.__nowMs() : Date.now()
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
  /** 宿主 pump 每帧调用：执行到期回调（回调内可再排定时器） */
  G.__monacoShimTick = function () {
    var now = nowFn()
    var due = []
    for (var i = timers.length - 1; i >= 0; i--) {
      if (timers[i].due <= now) {
        var t = timers[i]
        if (t.repeat > 0) {
          t.due = now + t.repeat
        } else {
          timers.splice(i, 1)
        }
        due.push(t.fn)
      }
    }
    for (var j = 0; j < due.length; j++) {
      try {
        due[j]()
      } catch (e) {
        if (G.console && G.console.warn) G.console.warn('[monaco-shim] 定时器回调异常')
      }
    }
    return due.length
  }

  // —— document 最小实现（R1-C：真实 chrome 组件的全局监听器 + 剪贴板兜底）——
  //
  // 实测依赖面（probe-chrome.cjs）：MenuBar/StatusBar 的 onMounted 注册
  // document.addEventListener('mousedown'|'keydown'|'pointerdown')，
  // clipboard.ts 回退路径用 createElement('textarea') + execCommand。
  // QuickJS 无 document → 组件 setup 抛 ReferenceError（整个 chrome 渲染中断），
  // 故必须提供。语义：监听器登记到宿主可在需要时派发（点外部收起菜单等），
  // 元素面是最小桩（真实布局/命中由 Rust 控件层负责，这里不模拟 DOM）。
  if (!G.document) {
    var docListeners = Object.create(null)
    var docEl = {
      style: {},
      setAttribute: function () {},
      removeAttribute: function () {},
      appendChild: function () {},
      removeChild: function () {},
      addEventListener: function () {},
      removeEventListener: function () {},
      classList: { add: function () {}, remove: function () {}, toggle: function () {} },
    }
    G.document = {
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
      createElement: function () {
        return docEl
      },
      createTextNode: function () {
        return {}
      },
      querySelector: function () {
        return null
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
    /** 宿主派发文档级事件（点外部收起菜单/Escape 等；控件层命中后调用） */
    G.__monacoShimDispatchDoc = function (type, ev) {
      var arr = docListeners[type]
      if (!arr) return 0
      var n = 0
      for (var i = 0; i < arr.slice().length; i++) {
        try {
          arr[i](ev || { type: type, target: null, preventDefault: function () {}, stopPropagation: function () {} })
          n++
        } catch (e) {
          if (G.console && G.console.warn) G.console.warn('[monaco-shim] document 监听器异常')
        }
      }
      return n
    }
  }

  // —— navigator 最小实现（clipboard 通道）——
  if (!G.navigator) {
    G.navigator = {
      clipboard: {
        writeText: function () {
          return Promise.resolve()
        },
        readText: function () {
          return Promise.resolve('')
        },
      },
      userAgent: 'CrabPad/QuickJS',
    }
  }

  // —— 诊断面（冒烟断言用）——
  G.__monacoShimDiag = function () {
    return JSON.stringify({
      models: models.size,
      timers: timers.length,
      hasKb: kb !== null,
      installed: true,
    })
  }
})()
