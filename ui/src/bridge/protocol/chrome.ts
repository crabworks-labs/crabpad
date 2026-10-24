/* 窗口 chrome 域（P0）：ready/窗口控制五命令 + init 回包 */

/* ---------- Client → Host ---------- */

export interface ReadyMessage { t: 'ready' }
export interface WindowMinMessage { t: 'windowMin' }
export interface WindowMaxMessage { t: 'windowMax' }
export interface WindowCloseMessage { t: 'windowClose' }
export interface WindowDragMessage { t: 'windowDrag' }

export type ChromeClientMessage =
  | ReadyMessage | WindowMinMessage | WindowMaxMessage | WindowCloseMessage | WindowDragMessage

/* ---------- Host → Client ---------- */

export interface InitMessage { t: 'init'; ok: boolean }
/** 首屏过渡遮罩：宿主在首帧上屏后阶梯投递 alpha（1 → 0）驱动淡出 */
export interface BootVeilMessage { t: 'bootVeil'; alpha: number }

export type ChromeHostMessage = InitMessage | BootVeilMessage

export const CHROME_HOST_TYPES: readonly string[] = ['init', 'bootVeil']

/** chrome 域宿主消息解析（字段校验失败返回 null） */
export function parseChromeHostMessage(o: Record<string, unknown>): ChromeHostMessage | null {
  switch (o.t) {
    case 'init':
      return typeof o.ok === 'boolean' ? { t: 'init', ok: o.ok } : null
    case 'bootVeil':
      return typeof o.alpha === 'number' && Number.isFinite(o.alpha) && o.alpha >= 0 && o.alpha <= 1
        ? { t: 'bootVeil', alpha: o.alpha }
        : null
  }
  return null
}
