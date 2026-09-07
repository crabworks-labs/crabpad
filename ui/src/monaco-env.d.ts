/**
 * Monaco 0.56（AMD vendored，ui/public/vendor/monaco/）极简类型声明。
 * 仅声明本项目使用的 API 面；禁止引入 monaco-editor npm 包 / @types/monaco。
 */

declare interface MonacoUri {
  toString(): string
}

declare interface MonacoDisposable {
  dispose(): void
}

declare interface MonacoTextModel extends MonacoDisposable {
  readonly uri: MonacoUri
  getValue(): string
  setValue(newValue: string): void
  getLineCount(): number
  getLineContent(lineNumber: number): string
  /** 行末列号（P4 行操作：区块替换的 endColumn） */
  getLineMaxColumn(lineNumber: number): number
  onDidChangeContent(listener: () => void): MonacoDisposable
  /** 模型级编辑（P3 截图回填：非激活标签追加到文末用） */
  applyEdits(edits: MonacoEditOperation[]): void
  /** 当前语言 id（统一格式化分发 / 嗅探单向升级守卫用） */
  getLanguageId(): string
  /** 全文长度（UTF-16 单元；选区格式化回包越界防御用） */
  getValueLength(): number
  /** 区间文本（PluginContext.getSelection 用） */
  getValueInRange(range: MonacoRange): string
  /** 位置 → 偏移（UTF-16 单元；选区格式化请求记录用） */
  getOffsetAt(position: MonacoCursorPosition): number
  /** 偏移 → 位置（选区格式化回包写回定位用） */
  getPositionAt(offset: number): MonacoCursorPosition
  /** 模型级编辑（undo 栈可回退；选区格式化回写用——applyEdits 不进 undo 栈不可用） */
  pushEditOperations(
    beforeCursorState: MonacoSelection[] | null,
    edits: MonacoEditOperation[],
    cursorStateComputer: () => MonacoSelection[] | null,
  ): MonacoSelection[] | null
}

/** 区间（IRange 形状；setSelection / 装饰共用） */
declare interface MonacoRange {
  startLineNumber: number
  startColumn: number
  endLineNumber: number
  endColumn: number
}

/** 装饰选项：className = 整行级（配 isWholeLine）；inlineClassName = 行内文本 span
 * （词级高亮用——className 无 isWholeLine 时行级路径不渲染，词级高亮会静默失效） */
declare interface MonacoDecorationOptions {
  isWholeLine?: boolean
  className?: string
  inlineClassName?: string
}

declare interface MonacoDeltaDecoration {
  range: MonacoRange
  options: MonacoDecorationOptions
}

/** 单条编辑操作（P3 截图回填：executeEdits / applyEdits 共用） */
declare interface MonacoEditOperation {
  range: MonacoRange
  text: string
  forceMoveMarkers?: boolean
}

/** 编辑器装饰集合（createDecorationsCollection 返回；set 整体替换、clear 清空） */
declare interface MonacoDecorationsCollection extends MonacoDisposable {
  set(decorations: MonacoDeltaDecoration[]): void
  clear(): void
}

declare interface MonacoCursorPosition {
  lineNumber: number
  column: number
}

/** 选区（ISelection 形状；P4 行操作判定选区范围用） */
declare interface MonacoSelection {
  startLineNumber: number
  startColumn: number
  endLineNumber: number
  endColumn: number
  /** 选区是否为空（光标点，无选中内容） */
  isEmpty(): boolean
}

/** setSelections 入参形状（Selection.isISelection 校验 selectionStart/position 四字段；
 * start/end 四字段为 Range 形状冗余携带——纯对象即可，无须 isEmpty 方法） */
declare interface MonacoISelection {
  selectionStartLineNumber: number
  selectionStartColumn: number
  positionLineNumber: number
  positionColumn: number
  startLineNumber: number
  startColumn: number
  endLineNumber: number
  endColumn: number
}

declare interface MonacoEditorOptions {
  model?: MonacoTextModel | null
  fontFamily?: string
  fontSize?: number
  lineHeight?: number
  automaticLayout?: boolean
  wordWrap?: 'off' | 'on' | 'wordWrapColumn' | 'bounded'
  minimap?: { enabled: boolean }
  theme?: string
  /** 大文件只读窗口模式（P3 Task 6） */
  readOnly?: boolean
  /** 列模式（P4：true = 拖拽/Shift+方向键为列选择） */
  columnSelection?: boolean
  /** 彩虹括号（成对括号按嵌套层级着色） */
  bracketPairColorization?: { enabled: boolean }
  /** 滚动条（自绘部件；槽位尺寸与全局 10px 对齐，形状/配色覆写见 styles.css） */
  scrollbar?: { verticalScrollbarSize?: number; horizontalScrollbarSize?: number }
  /** 右键菜单（false = 禁用 Monaco 内置英文菜单，右键由 ContextMenu.vue 自定义接管） */
  contextmenu?: boolean
  /** 行号渲染：字符串模式或回调（大文件窗口 model 行号 → 真实文件行号映射用） */
  lineNumbers?: 'on' | 'off' | 'relative' | 'interval' | ((lineNumber: number) => string)
  /** 词出现处高亮（光标词在全文件的出现处画框——本项目关闭，防数据文件同值列满屏框） */
  occurrencesHighlight?: 'off' | 'singleFile' | 'multiFile'
  /** 选中文本出现处高亮（关闭，理由同上） */
  selectionHighlight?: boolean
  /** 括号匹配框（关闭——彩虹括号已着色，不再需要匹配框） */
  matchBrackets?: 'never' | 'near' | 'always'
  /** 当前行高亮盒（'none' 关闭——边框盒观感嘈杂；行定位由十字阴影承担） */
  renderLineHighlight?: 'none' | 'gutter' | 'line' | 'all'
  /** Unicode 高亮（ambiguousCharacters 默认给全角标点：；（）等画框——中文数据文件满屏框，关闭） */
  unicodeHighlight?: { ambiguousCharacters?: boolean; invisibleCharacters?: boolean }
}

/** 编辑器动作（getAction 取得；如查找 actions.find） */
declare interface MonacoEditorAction {
  run(): Promise<void>
}

/** 编辑器布局信息（P3 滚动同步：height = 视口像素高） */
declare interface MonacoLayoutInfo {
  height: number
}

declare interface MonacoStandaloneCodeEditor extends MonacoDisposable {
  setModel(model: MonacoTextModel | null): void
  getModel(): MonacoTextModel | null
  updateOptions(options: Pick<MonacoEditorOptions, 'fontFamily' | 'fontSize' | 'lineHeight' | 'wordWrap' | 'columnSelection' | 'bracketPairColorization' | 'minimap' | 'readOnly' | 'lineNumbers'>): void
  addCommand(keybinding: number, handler: () => void, context?: unknown): string | null
  getAction(id: string): MonacoEditorAction | null
  onDidChangeCursorPosition(listener: (e: { position: MonacoCursorPosition }) => void): MonacoDisposable
  /** 滚动事件（P3 滚动同步：scrollTop = 当前滚动像素偏移） */
  onDidScrollChange(listener: (e: { scrollTop: number }) => void): MonacoDisposable
  /** 鼠标按下（P3 Task 6 大文件占位行点击：position 可为 null——行号间隙/装饰区命中） */
  onMouseDown(listener: (e: { target?: { position?: MonacoCursorPosition | null } }) => void): MonacoDisposable
  /** 鼠标移动（十字阴影悬停定位：position 为文本区命中的行列，行号/滚动条等区域为 null） */
  onMouseMove(listener: (e: { target?: { position?: MonacoCursorPosition | null } }) => void): MonacoDisposable
  /** 鼠标离开编辑区（十字阴影清除时机） */
  onMouseLeave(listener: () => void): MonacoDisposable
  getPosition(): MonacoCursorPosition | null
  setPosition(position: MonacoCursorPosition): void
  /** 客户端坐标 → 编辑器命中目标（拖拽列选择锚定：position 为文本区行列，行号/空白区为 null） */
  getTargetAtClientPoint(clientX: number, clientY: number): { position?: MonacoCursorPosition | null } | null
  setSelection(range: MonacoRange): void
  /** 多选区整体设置（修饰键+滚轮列选择；入参为 ISelection 形状，按行序升序传入） */
  setSelections(selections: MonacoISelection[]): void
  /** 当前全部选区（滚轮列选择会话签名比对：用户改动检测） */
  getSelections(): MonacoSelection[]
  /** 当前选区（P4 行操作：多行选区作用于选中行；null 兜底视作全文） */
  getSelection(): MonacoSelection | null
  /** 光标处插入文本（P3 截图回填；source 仅作 undo 栈来源标记） */
  executeEdits(source: string | null, edits: MonacoEditOperation[]): boolean
  revealLine(lineNumber: number): void
  revealLineInCenter(lineNumber: number): void
  /** 区间居中揭示（折行/不换行长行的命中词本体进视口；水平滚动一并调整） */
  revealRangeInCenter(range: MonacoRange): void
  /** 仅在行位于视口外时居中揭示（滚轮列选择扩展时跟随滚动，不扰动视口内布局） */
  revealLineInCenterIfOutsideViewport(lineNumber: number): void
  createDecorationsCollection(decorations?: MonacoDeltaDecoration[]): MonacoDecorationsCollection
  /** 滚动同步（P3）：内容总高 / 视口高 / 滚动偏移读写 */
  getScrollHeight(): number
  getScrollTop(): number
  setScrollTop(newScrollTop: number): void
  getLayoutInfo(): MonacoLayoutInfo
  /** 大文件滚动驱动换窗（P3 v2）：当前可视行范围（至少 1 个，start/end 为 1-based 行号） */
  getVisibleRanges(): Array<{ startLineNumber: number; endLineNumber: number }>
  /** 行号 → 视口顶部像素偏移（P4 合并：差异箭头绝对定位用） */
  getTopForLineNumber(lineNumber: number): number
}

/** DiffEditor 选项（P4 文件对比；继承普通编辑器选项 + originalEditable 左侧可编辑性） */
declare interface MonacoDiffEditorOptions extends MonacoEditorOptions {
  /** 左侧（original/对比目标）可编辑性——本项目恒 false（右编辑左只读） */
  originalEditable?: boolean
  /** 并排渲染（默认 true；false = 内联手风琴模式，本项目不用） */
  renderSideBySide?: boolean
}

/** 行级差异区间（DiffEditor.getLineChanges 返回元素；start > end = 该侧为空区间
 * （纯插入/删除）。P4 三栏合并：箭头带入的行区间依据） */
declare interface MonacoLineChange {
  originalStartLineNumber: number
  originalEndLineNumber: number
  modifiedStartLineNumber: number
  modifiedEndLineNumber: number
}

/** DiffEditor 实例（P4 文件对比：createDiffEditor 返回；原生 sash 拖宽 +
 * 行级/字符级差异高亮 + 同步滚动，全部内置） */
declare interface MonacoDiffEditor extends MonacoDisposable {
  /** 设置对比模型对（original = 左/对比目标，modified = 右/当前文件） */
  setModel(model: { original: MonacoTextModel; modified: MonacoTextModel } | null): void
  /** 右侧（可编辑）内嵌编辑器（光标上报 / Ctrl+F 接管用） */
  getModifiedEditor(): MonacoStandaloneCodeEditor
  /** 行级差异计算结果（P4 三栏合并：隐藏 DiffEditor 实例当 diff 引擎用）；
   * null = 计算中（首次 setModel 后异步，onDidUpdateDiff 后稳定） */
  getLineChanges(): MonacoLineChange[] | null
  /** diff 重算完成事件（模型内容变更后重算为异步） */
  onDidUpdateDiff(listener: () => void): MonacoDisposable
  updateOptions(options: MonacoDiffEditorOptions): void
}

/** monaco 全局对象（editor.main 加载后由构建挂到 globalThis.monaco） */
declare interface MonacoApi {
  editor: {
    create(domElement: HTMLElement, options?: MonacoEditorOptions): MonacoStandaloneCodeEditor
    /** 差异编辑器（P4 文件对比） */
    createDiffEditor(domElement: HTMLElement, options?: MonacoDiffEditorOptions): MonacoDiffEditor
    createModel(value: string, language?: string, uri?: MonacoUri): MonacoTextModel
    setModelLanguage(model: MonacoTextModel, languageId: string): void
    /** 全局主题（P3 深浅主题：'vs' | 'vs-dark'） */
    setTheme(theme: string): void
    /** 插件 token 级主题定义（P-C-2：ctx.theme.applyTokenColors 落点；inherit 沿底座） */
    defineTheme(
      themeName: string,
      themeData: {
        base: 'vs' | 'vs-dark' | 'hc-black'
        inherit: boolean
        rules: Array<{ token: string; foreground?: string; background?: string; fontStyle?: string }>
        colors: Record<string, string>
      },
    ): void
  }
  /** 注意：本 vendored 构建的 window.monaco.languages 为 editor.api 裁剪版，
   * 仅含 LSP provider 注册器（registerCompletionItemProvider 等），**无 registerLanguage**——
   * 语言注册走 editor.main 模块导出的内核 languages（见 monaco.ts registerBasicLanguages） */
  languages: Record<string, unknown>
  Uri: { parse(value: string): MonacoUri }
  KeyMod: { CtrlCmd: number; WinCtrl: number; chord(firstPart: number, secondPart: number): number }
  KeyCode: { KeyS: number; KeyF: number }
}

/** vs/loader.js 暴露的 AMD require */
declare interface MonacoAmdRequire {
  (dependencies: string[], callback: (...modules: unknown[]) => void, errorCallback?: (err: unknown) => void): void
  config(options: { paths?: Record<string, string>; ignoreDuplicateModules?: string[] }): void
}

/** Monaco worker 装载钩子（0.56 min 构建在 editor.main.js 内自带 getWorker，此处仅声明类型） */
declare interface MonacoEnvironmentConfig {
  getWorkerUrl?(workerId: string, label: string): string
  getWorker?(workerId: string, label: string): Worker
}

interface Window {
  monaco?: MonacoApi
  require?: MonacoAmdRequire
  MonacoEnvironment?: MonacoEnvironmentConfig
  /** Monaco loader.js 注册的 AMD define（UMD 库注入时需临时摘除，见 preview.ts） */
  define?: unknown
}
