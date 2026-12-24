/**
 * 编辑器 API 门面（原生线）。
 * `window.crabpadEditor` 由 `ui/src/native/editor-shim.js` 在入口求值时写入
 * （`ui/src/main.ts` 先注入 editor-shim 再挂载 App.vue），`loadEditorApi()` 只做就绪门控。
 *
 * WebView2 时代的 AMD 装载链与 vendored 资源已删除；原生线的高亮由 Rust Monarch
 * 内核（`src/edit/monarch/`）承担，JS 侧语言注册保留为空操作以维持插件 ctx 契约。
 */

/** 就绪门控；`window.crabpadEditor` 缺失 = 非原生环境（App.vue 记一次装载失败后照常放行） */
export function loadEditorApi(): Promise<EditorApi> {
  return window.crabpadEditor !== undefined
    ? Promise.resolve(window.crabpadEditor)
    : Promise.reject(new Error('window.crabpadEditor 未装载（原生线由 editor-shim 提供）'))
}

/** 插件语言静态注册：原生线空操作（语法高亮由 Rust Monarch 按插件清单装载） */
export function registerPluginLanguage(_id: string, _extensions: string[], _monarchUrl: string): void {}

/** 运行时 Monarch 对象注册：原生线空操作（同上） */
export function registerMonarchObject(_langId: string, _monarch: { conf?: unknown; language?: unknown }): void {}
