/**
 * vendored 浏览器构建（`ui/public/plugins/crabpad-lang-markdown/vendor/{marked,dompurify}/`）极简类型声明。
 * 仅声明本项目使用的 API 面（装载与调用见 ui/src/preview.ts）；不引入 npm 包/@types。
 * 命名遵循 editor-env.d.ts 惯例（-env 后缀避免与 preview.ts 同基名——TS 会
 * 排除与 .ts 同名的 .d.ts 兄弟文件）。
 */

/** marked UMD 全局（marked.umd.js 挂到 globalThis.marked） */
declare interface MarkedApi {
  parse(md: string): string
  setOptions(options: { gfm?: boolean; breaks?: boolean }): void
}

/** DOMPurify UMD 全局（purify.min.js 挂到 globalThis.DOMPurify） */
declare interface DomPurifyApi {
  sanitize(html: string, config?: Record<string, unknown>): string
}

interface Window {
  marked?: MarkedApi
  DOMPurify?: DomPurifyApi
}
