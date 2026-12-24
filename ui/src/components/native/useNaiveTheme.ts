/** chrome 主题 → naive 主题对象（唯一映射处）。
 *
 * naive 只有 light / dark 两套主题：`green` 是 chrome 底座（CSS 变量层）概念，
 * naive 组件在 green 下仍走 light，由外层 chrome 变量提供底色——与
 * `components/native/index.ts` 的既定口径一致，不要在这里派生第三套主题。
 *
 * 播种点有两处（缺一不可，两者都是「宿主/store → 本模块」的单向推送）：
 * App.vue 从 settings store 播种（真实整壳 = 活动 pinia），
 * app-entry 从宿主 props 播种（overlay 是独立 QuickJS 实例，没有 store 种子）。 */
import { computed, ref } from 'vue'
import { appDarkTheme } from 'crabpad-ui'

export type ChromeThemeName = 'light' | 'green' | 'dark'

const chromeTheme = ref<ChromeThemeName>('light')

/** 播种未知值一律按 light（= naive 缺省主题），不让一个错字符串把组件打成无主题 */
export function setChromeTheme(name: unknown): void {
  chromeTheme.value = name === 'dark' || name === 'green' ? name : 'light'
}

/** 绑到 `<AppConfigProvider abstract :theme="naiveTheme">`。
 *  dark 交 darkTheme，其余交 undefined（naive 的 props 语义：undefined = 缺省 light）。 */
export const naiveTheme = computed(() => (chromeTheme.value === 'dark' ? appDarkTheme : undefined))
