// 浮层组件（menu / picker / dialog）：宿主按场景起独立 VlineApp runtime，
// 经 VLINE.mountOverlay(name, propsJson) 装载，动作出站走 drainActs。
//
// 与宿主 appshell 的 act 协议（镜像 crates/crabpad-app/src/appshell/chrome.rs）：
//   menu   → menu.item {action} / menu.dismiss
//   picker → picker.pick {index} / picker.dismiss
//   dialog → answer {tag, ok}（经主面 ask/esc 驱动）/ about.closed
//
// act 由入口在 extendVline 里绑定（bindOverlayTransport）：机制壳住在
// starter-runtime 闭包里，浮层组件只依赖注入的出站通道。
import { h } from 'vue'
import MessageBox from '../components/MessageBox.vue'
import AboutDialog from '../components/AboutDialog.vue'
import { memState } from '../aboutMem'
import { useUi } from '../stores/ui'

let overlayAct = () => {}

/** 入口在 extendVline 时注入浮层出站通道（act → ACTS → drainActs） */
export function bindOverlayTransport(transport) {
  if (transport && typeof transport.act === 'function') overlayAct = transport.act
}

const pxOf = (props, n) => Math.round(n * (props.scale || 1))

/** 菜单下拉（props: {menu, x, y, scale}）：全屏接层（点外收起）+ 弹出面板 */
export function menuOverlay(props) {
  return {
    render() {
      const px = n => pxOf(props, n)
      const items = props.menu ? props.menu.items : []
      const pick = item => {
        if (item.sep) return
        overlayAct('menu.item', JSON.stringify({ action: item.action }))
      }
      return h(
        'panel',
        {
          class: 'menu-overlay',
          style: {
            width: '100%',
            height: '100%',
            flexDirection: 'column',
            alignItems: 'flex-start',
            // x/y 由宿主按 chrome 布局 rect 计算后传入——已是物理像素，
            // 不再乘 scale（双重缩放血训：锚点漂到 2 倍位置）
            padding: (props.y || 0) + 'px 0 0 ' + (props.x || 0) + 'px',
          },
          onClick: () => overlayAct('menu.dismiss', ''),
        },
        [
          h(
            'panel',
            {
              class: 'menu-popup',
              style: {
                minWidth: px(180) + 'px',
                flexDirection: 'column',
                padding: px(4) + 'px',
              },
            },
            items.map(item =>
              item.sep
                ? h('panel', {
                    class: 'menu-sep',
                    style: { width: '100%', height: '1px', margin: px(4) + 'px ' + px(8) + 'px' },
                  })
                : h(
                    'panel',
                    {
                      class: 'menu-item',
                      style: {
                        width: '100%',
                        flexDirection: 'row',
                        alignItems: 'center',
                        justifyContent: 'space-between',
                        gap: px(24) + 'px',
                        padding: px(6) + 'px ' + px(12) + 'px',
                      },
                      onClick: () => pick(item),
                    },
                    [
                      h('label', { style: { color: '#e8e8ea', fontSize: px(12.5) + 'px' } }, item.label),
                      h('label', { style: { color: '#98989d', fontSize: px(11) + 'px' } }, item.shortcut || ''),
                    ],
                  ),
            ),
          ),
        ],
      )
    },
  }
}

/** 原生下拉（props: {picker:{options,selected,x,y,width,scale,accent,accentFg}}）。
 *  与菜单同构：全屏透明接层负责点外收起，menu-popup/menu-item 复用既有
 *  控件层规则；选中行用主题 accent 内联高亮（sheet 无 .selected 规则）。 */
export function pickerOverlay(props) {
  return {
    render() {
      const px = n => pxOf(props, n)
      const p = props.picker || {}
      const opts = p.options || []
      const sel = typeof p.selected === 'number' ? p.selected : -1
      const accent = p.accent || '#1d1d1f'
      const accentFg = p.accentFg || '#ffffff'
      return h(
        'panel',
        {
          class: 'menu-overlay',
          style: {
            width: '100%',
            height: '100%',
            flexDirection: 'column',
            alignItems: 'flex-start',
            // x/y 已是宿主算好的物理像素（同菜单锚点口径，不再乘 scale）
            padding: (p.y || 0) + 'px 0 0 ' + (p.x || 0) + 'px',
          },
          onClick: () => overlayAct('picker.dismiss', ''),
        },
        [
          h(
            'panel',
            {
              class: 'menu-popup picker-popup',
              style: {
                width: (p.width || px(160)) + 'px',
                flexDirection: 'column',
                padding: px(4) + 'px',
              },
            },
            opts.map((o, i) =>
              h(
                'panel',
                {
                  class: 'menu-item' + (i === sel ? ' selected' : '') + (o.disabled ? ' disabled' : ''),
                  style: {
                    width: '100%',
                    height: px(26) + 'px',
                    flexShrink: 0,
                    flexDirection: 'row',
                    alignItems: 'center',
                    justifyContent: 'space-between',
                    gap: px(8) + 'px',
                    padding: '0 ' + px(10) + 'px',
                    ...(i === sel ? { background: accent, color: accentFg } : {}),
                  },
                  onClick: () => {
                    if (!o.disabled) overlayAct('picker.pick', JSON.stringify({ index: i }))
                  },
                },
                [
                  h('label', { style: { fontSize: px(12.5) + 'px' } }, o.label),
                  i === sel ? h('label', { style: { fontSize: px(11) + 'px' } }, '✓') : null,
                ],
              ),
            ),
          ),
        ],
      )
    },
  }
}

/** 对话框宿主（props: {kind}）：MessageBox 常挂（msgState 驱动）/ About 走 ui store */
export function dialogOverlay(props) {
  return {
    setup() {
      const ui = useUi()
      if (props.kind === 'about') {
        ui.aboutOpen = true
        // 关于弹窗内存表占位快照（真实接线经桥消息 meminfo）
        memState.current = {
          hostWS: 0, hostPriv: 0, webWS: 0, webPriv: 0, webProcCount: 0, error: null,
        }
      }
      return { ui }
    },
    render() {
      return h('panel', { class: 'dialog-root', style: { width: '100%', height: '100%' } }, [
        h(MessageBox),
        this.ui.aboutOpen ? h(AboutDialog) : null,
      ])
    },
  }
}
