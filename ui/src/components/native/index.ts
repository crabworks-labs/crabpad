// 原生（V 线）组件出口：App* = naive-ui 原始组件本身，零模板、零样式。
//
// 只做重命名导出，因此 API、props、插槽与类名（n-card / n-button / …）与
// naive 完全一致；外观由构建期从 naive 样式模块提取的
// crates/crabpad-runtime/src/vline/native-naive.tbl 供给 V 线 CSS 规则表，组件根节点的 inline
// --n-* 变量经元素级级联求值。
//
// 用组件级深路径而非包根入口：包根 `export *` 会带上 discrete 等依赖
// runtime-dom createApp 的模块（原生 bundle 只允许 runtime-core）。
// es/<name> 对 TS 解析到 index.d.ts，对 esbuild 由 build-ui.cjs 的
// naive-esm 插件映射到 index.mjs。
//
// 为什么不用 `export *`：App* 是一套稳定的原生语义名（与 naive 名称解耦），
// 后续换设计源只改本文件；也让「哪些组件已接入原生」可枚举。
export { NAlert as AppAlert } from 'naive-ui/es/alert'
export { NButton as AppButton } from 'naive-ui/es/button'
export { NCard as AppCard } from 'naive-ui/es/card'
export { NCheckbox as AppCheckbox } from 'naive-ui/es/checkbox'
export { NConfigProvider as AppConfigProvider } from 'naive-ui/es/config-provider'
export { NDataTable as AppTable } from 'naive-ui/es/data-table'
export { NDropdown as AppDropdown } from 'naive-ui/es/dropdown'
export { NForm as AppForm } from 'naive-ui/es/form'
export { NInput as AppInput } from 'naive-ui/es/input'
export { NModal as AppModal } from 'naive-ui/es/modal'
export { NRadio as AppRadio } from 'naive-ui/es/radio'
export { NRadioGroup as AppRadioGroup } from 'naive-ui/es/radio'
export { NSlider as AppSlider } from 'naive-ui/es/slider'
export { NMessageProvider as AppMessageProvider, useMessage as useAppMessage } from 'naive-ui/es/message'
export { NNotificationProvider as AppNotificationProvider, useNotification as useAppNotification } from 'naive-ui/es/notification'
export { NPopover as AppPopover } from 'naive-ui/es/popover'
export { NSelect as AppSelect } from 'naive-ui/es/select'
export { NSwitch as AppSwitch } from 'naive-ui/es/switch'
export { NTag as AppTag } from 'naive-ui/es/tag'

// 主题：naive 只提供 light（缺省）/ dark 两套。CrabPad 的 green 是 chrome 底座
// （CSS 变量层）概念，naive 组件在 green 下仍走 light 主题，由外层 chrome 变量
// 提供底色，故此处不派生 green 主题对象。
// 深路径 `themes/dark` 是**两段**模块路径，build-ui.cjs 的 naive-esm 插件按
// 「同名 .mjs → 目录/index.mjs」两级解析（此前只支持单段 `es/<组件>`）。
export { darkTheme as appDarkTheme } from 'naive-ui/es/themes/dark'
