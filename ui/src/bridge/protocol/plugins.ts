/* 插件体系 + 关于对话框内存监控域 */

import { isObject } from './shared'

/* ---------- Client → Host ---------- */

/* ---------- 关于对话框内存监控 ---------- */

/** 内存占用查询（关于对话框实时监控；宿主回 memInfoResult） */
export interface MemInfoMessage { t: 'memInfo' }
/** 修剪工作集释放内存（主进程 + webhost 子进程；宿主回 memReleaseResult） */
export interface MemReleaseMessage { t: 'memRelease' }
/** 第三方许可清单查询（宿主读取 exe 同级 third-party/NOTICES.md；回 licenseNoticesResult） */
export interface LicenseNoticesMessage { t: 'licenseNotices' }


/** 查询插件列表（P-A；宿主扫描 data_root\plugins\，回 pluginListResult） */
export interface PluginListMessage { t: 'pluginList' }/** 启用/禁用插件（P-A；写 settings.json，重启生效；宿主回 pluginSetEnabledResult） */
export interface PluginSetEnabledMessage { t: 'pluginSetEnabled'; id: string; enabled: boolean }
/** 卸载插件（P-A；删除插件目录，重启生效；宿主回 pluginUninstallResult） */
export interface PluginUninstallMessage { t: 'pluginUninstall'; id: string }

/** pluginListResult 条目：manifest 为清单原文（宿主已校验，前端二次防御解析）；
 * system = 内嵌系统插件（不可卸载，管理面板徽标） */
export interface PluginSummaryWire {
  id: string
  name: string
  version: string
  description: string
  error: string | null
  enabled: boolean
  system: boolean
  manifest: unknown
}
/** 插件列表回包（P-A）：pluginsDir = 安装目录（管理面板空态指引；null = 数据根不可定位） */
export interface PluginListResultMessage {
  t: 'pluginListResult'
  plugins: PluginSummaryWire[]
  pluginsDir: string | null
}
/** 插件启用/禁用结果（P-A）：成功无 error 字段 */
export interface PluginSetEnabledResultMessage { t: 'pluginSetEnabledResult'; ok: boolean; error?: string }
/** 插件卸载结果（P-A）：成功无 error 字段 */
export interface PluginUninstallResultMessage { t: 'pluginUninstallResult'; ok: boolean; error?: string }

export type PluginsClientMessage =
  | PluginListMessage | PluginSetEnabledMessage | PluginUninstallMessage
  | MemInfoMessage | MemReleaseMessage | LicenseNoticesMessage

/* ---------- Host → Client ---------- */


/** 内存占用回包：字节单位（host = 主进程，web = webhost 子进程合计）。
 * error 存在 = 快照整体失败（前端数字区显示 --） */
export interface MemInfoResultMessage {
  t: 'memInfoResult'
  hostWS: number
  hostPriv: number
  webWS: number
  webPriv: number
  webProcCount: number
  error?: string
}
/** 工作集修剪结果：releasedProc/failedProc = 成功/失败进程数；整体异常 ok=false 带 error */
export interface MemReleaseResultMessage {
  t: 'memReleaseResult'
  ok: boolean
  releasedProc: number
  failedProc: number
  error?: string
}
/** 第三方许可清单回包：ok 时 text 为随包 NOTICES.md 原文；随包未携带或读取失败时 ok=false 带 error */
export interface LicenseNoticesResultMessage {
  t: 'licenseNoticesResult'
  ok: boolean
  text?: string
  error?: string
}

export type PluginsHostMessage =
  | PluginListResultMessage | PluginSetEnabledResultMessage | PluginUninstallResultMessage
  | MemInfoResultMessage | MemReleaseResultMessage | LicenseNoticesResultMessage

export const PLUGINS_HOST_TYPES: readonly string[] = [
  'pluginListResult', 'pluginSetEnabledResult', 'pluginUninstallResult',
  'memInfoResult', 'memReleaseResult', 'licenseNoticesResult',
]

/** 插件/内存域宿主消息解析（字段校验失败返回 null） */
export function parsePluginsHostMessage(o: Record<string, unknown>): PluginsHostMessage | null {
  switch (o.t) {
    case 'memInfoResult':
      return typeof o.hostWS === 'number' && typeof o.hostPriv === 'number'
        && typeof o.webWS === 'number' && typeof o.webPriv === 'number'
        && typeof o.webProcCount === 'number'
        && (o.error === undefined || typeof o.error === 'string')
        ? {
            t: 'memInfoResult',
            hostWS: o.hostWS,
            hostPriv: o.hostPriv,
            webWS: o.webWS,
            webPriv: o.webPriv,
            webProcCount: o.webProcCount,
            error: o.error,
          }
        : null
    case 'memReleaseResult':
      return typeof o.ok === 'boolean' && typeof o.releasedProc === 'number'
        && typeof o.failedProc === 'number'
        && (o.error === undefined || typeof o.error === 'string')
        ? {
            t: 'memReleaseResult',
            ok: o.ok,
            releasedProc: o.releasedProc,
            failedProc: o.failedProc,
            error: o.error,
          }
        : null
    case 'licenseNoticesResult':
      return typeof o.ok === 'boolean' && (o.text === undefined || typeof o.text === 'string')
        && (o.error === undefined || typeof o.error === 'string')
        ? { t: 'licenseNoticesResult', ok: o.ok, text: o.text, error: o.error }
        : null
    case 'pluginListResult': {
      if (!Array.isArray(o.plugins) || (o.pluginsDir !== null && typeof o.pluginsDir !== 'string')) {
        return null
      }
      const plugins: PluginSummaryWire[] = []
      for (const p of o.plugins) {
        if (
          !isObject(p) || typeof p.id !== 'string' || typeof p.name !== 'string'
          || typeof p.version !== 'string' || typeof p.description !== 'string'
          || (p.error !== null && typeof p.error !== 'string') || typeof p.enabled !== 'boolean'
          || typeof p.system !== 'boolean'
        ) {
          return null
        }
        plugins.push({
          id: p.id, name: p.name, version: p.version, description: p.description,
          error: p.error, enabled: p.enabled, system: p.system, manifest: p.manifest,
        })
      }
      return { t: 'pluginListResult', plugins, pluginsDir: o.pluginsDir }
    }
    case 'pluginSetEnabledResult':
    case 'pluginUninstallResult':
      return typeof o.ok === 'boolean' && (o.error === undefined || typeof o.error === 'string')
        ? { t: o.t, ok: o.ok, error: o.error } as PluginSetEnabledResultMessage | PluginUninstallResultMessage
        : null
  }
  return null
}
