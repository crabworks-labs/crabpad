declare module '*.vue' {
  import type { DefineComponent } from 'vue'
  const component: DefineComponent<Record<string, never>, Record<string, never>, unknown>
  export default component
}

/** 宿主桥（原生线由 packages/crabpad-sdk/vue-native/runtime/host-shims.js 注入 window.chrome.webview） */
interface HostBridge {
  postMessage(message: unknown): void
  addEventListener(type: 'message', listener: (ev: MessageEvent) => void): void
}
interface Window {
  chrome?: { webview?: HostBridge }
}
