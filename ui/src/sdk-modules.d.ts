declare module 'crabpad-sdk/window' {
  export interface NativeWindowState {
    title: string
    width: number
    height: number
    scaleFactor: number
    maximized: boolean
    minimized: boolean
    focused: boolean
    decorations: boolean
    resizable: boolean
    alwaysOnTop: boolean
    visible: boolean
  }

  export interface CloseRequestedEvent {
    readonly defaultPrevented: boolean
    preventDefault(): void
  }

  export interface NativeWindowApi {
    readonly state: NativeWindowState
    setTitle(title: string): void
    setSize(width: number, height: number): void
    setMinSize(width: number | null, height: number | null): void
    setMaxSize(width: number | null, height: number | null): void
    setResizable(resizable: boolean): void
    setDecorations(decorations: boolean): void
    setAlwaysOnTop(alwaysOnTop: boolean): void
    minimize(): void
    maximize(): void
    unmaximize(): void
    toggleMaximize(): void
    center(): void
    show(): void
    hide(): void
    focus(): void
    startDragging(): void
    close(): void
    destroy(): void
    onStateChange(listener: (state: NativeWindowState) => void): () => void
    onCloseRequested(listener: (event: CloseRequestedEvent) => void | Promise<void>): () => void
  }

  export function useWindow(): NativeWindowApi
}

declare module 'crabpad-sdk/shell' {
  import type { DefineComponent } from 'vue'

  export interface SdkMenuTrailingAction {
    icon?: string
    title?: string
    onClick?: (entry: SdkMenuItem) => void
  }

  export interface SdkMenuItem {
    id?: string
    kind?: 'item' | 'separator' | 'sep' | 'submenu'
    type?: 'divider'
    label?: string
    shortcut?: string
    disabled?: boolean
    checked?: boolean
    action?: (entry?: SdkMenuItem) => void
    trailingAction?: SdkMenuTrailingAction
    children?: SdkMenuItem[]
  }

  export interface SdkMenuGroup {
    id: string
    label: string
    items?: SdkMenuItem[]
    entries?: SdkMenuItem[]
  }

  export const AppTitleBar: DefineComponent<{
    title?: string
    menus?: SdkMenuGroup[]
    showControls?: boolean
    minimizable?: boolean
    maximizable?: boolean
    closable?: boolean
    flat?: boolean
    barClass?: string
    titleClass?: string
    dragClass?: string
    controlsClass?: string
  }>

  export const AppMenuBar: DefineComponent<{
    menus?: SdkMenuGroup[]
    hoverOpenOnEnter?: boolean
    barClass?: string
    buttonClass?: string
    rowClass?: string
    labelClass?: string
    shortcutClass?: string
    tickClass?: string
    trailingClass?: string
  }>
}

declare module 'crabpad-sdk/host' {
  export function invoke<T = unknown>(command: string, params?: Record<string, unknown>): Promise<T>
  export function useClipboard(): {
    readText(): Promise<string>
    writeText(text: string): Promise<void>
  }
  export function useStore(): {
    get<T = unknown>(key: string): Promise<T | null>
    set(key: string, value: unknown): Promise<void>
    remove(key: string): Promise<boolean>
    keys(): Promise<string[]>
    clear(): Promise<void>
  }
  export function useDialog(): {
    saveFile(options?: Record<string, unknown>): Promise<string | null>
    openFolder(options?: Record<string, unknown>): Promise<string | null>
    message(options: string | Record<string, unknown>): Promise<'ok' | 'cancel' | 'yes' | 'no'>
  }
  export function useShell(): {
    openExternal(url: string): Promise<void>
  }
  export function useApp(): {
    getInfo(): Promise<{ identifier: string; name: string; version: string; dataDir?: string; args?: string[] }>
  }
  export function useEvents(): {
    emit(event: string, payload?: unknown): Promise<void>
    emitTo(target: string, event: string, payload?: unknown): Promise<void>
    listen(event: string, handler: (envelope: { event: string; source: string; payload: unknown }) => void): () => void
    once(event: string, handler: (envelope: { event: string; source: string; payload: unknown }) => void): () => void
  }
  export function useWindows(): {
    open(label: string, options?: Record<string, unknown>): Promise<{ label: string }>
    close(label: string): Promise<void>
    focus(label: string): Promise<void>
    list(): Promise<string[]>
  }
}

interface Window {
  crabpad?: {
    window?: {
      close(): void
      destroy(): void
    }
  }
}

declare module 'crabpad-ui' {
  import type { DefineComponent } from 'vue'

  type AnyComponent = DefineComponent<Record<string, any>, Record<string, any>, any>
  export const AppAlert: AnyComponent
  export const AppButton: AnyComponent
  export const AppCard: AnyComponent
  export const AppCheckbox: AnyComponent
  export const AppConfigProvider: AnyComponent
  export const AppTable: AnyComponent
  export const AppDropdown: AnyComponent
  export const AppForm: AnyComponent
  export const AppInput: AnyComponent
  export const AppModal: AnyComponent
  export const AppRadio: AnyComponent
  export const AppRadioGroup: AnyComponent
  export const AppSlider: AnyComponent
  export const AppMessageProvider: AnyComponent
  export const useAppMessage: (...args: any[]) => any
  export const AppNotificationProvider: AnyComponent
  export const useAppNotification: (...args: any[]) => any
  export const AppPopover: AnyComponent
  export const AppSelect: AnyComponent
  export const AppSwitch: AnyComponent
  export const AppTag: AnyComponent
  export const appDarkTheme: Record<string, unknown>
}

declare module 'crabpad-sdk/runtime' {
  export interface NativeMountContext {
    shell: {
      ACTS: Array<{ name: string; arg: string }>
      errs: { error: string; warn: string }
      byId: Map<number, any>
      HANDLERS: Map<number, Record<string, any>>
      join(): string
      take(): string
    }
    act(name: string, arg?: string): void
    byId: Map<number, any>
    handlers: Map<number, Record<string, any>>
    renderer: unknown
    props: Record<string, any>
    timers: unknown
    onBeforeTake(fn: () => void): void
    onDispose(fn: () => void): void
  }

  export interface NativeMountOptions {
    /** 每次 createApp 后、mount 前调用（装 Pinia 等）；mode = 'root' | 'overlay:<name>' */
    setupApp?(app: any, context: { act(name: string, arg?: string): void; mode: string }): void
    /** 浮层组件表：值可为组件或 (props, context) => 组件 */
    overlays?: Record<string, any>
    /** 合并进 VLINE 的业务扩展面（探针、ask/esc 等；同名方法覆盖） */
    extendVline?(context: NativeMountContext): Record<string, any> | void
    /** tap 派发带控件本地 press 标记（物理外点收起链） */
    physicalOutsideTap?: boolean
    /** false = 不装预览定时器（入口自带调度，如产品 editor-shim） */
    installTimers?: boolean
  }

  export function mountNative(Component: unknown, options?: NativeMountOptions): void
}
