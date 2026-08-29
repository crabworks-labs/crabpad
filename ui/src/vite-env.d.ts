/// <reference types="vite/client" />

declare module '*.vue' {
  import type { DefineComponent } from 'vue'
  const component: DefineComponent<Record<string, never>, Record<string, never>, unknown>
  export default component
}

/** WebView2 宿主桥（仅运行于 CrabPad 宿主内；浏览器直接打开时不存在） */
interface ChromeWebview {
  postMessage(message: unknown): void
  addEventListener(type: 'message', listener: (ev: MessageEvent) => void): void
}
interface Window {
  chrome?: { webview?: ChromeWebview }
}
