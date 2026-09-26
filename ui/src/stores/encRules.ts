/** 编码转换可用性纯规则（StatusBar 编码菜单 / ContextMenu 编码组 / documents store 共用）。
 * ENCODINGS 白名单镜像宿主 src/lang.rs 的 Encoding 枚举（fileSave encoding 字段同源），
 * 宿主「以…重读」走 fileReinterpret（host::read_file_as 按 from_name 解析，非法即回错）。 */
export const ENCODINGS = ['UTF-8', 'GBK', 'UTF-16LE', 'UTF-16BE'] as const

export interface EncRuleTab {
  encoding: string
  bom: boolean
  path: string | null
  large?: boolean
  sliceOf?: unknown
}

/** 以指定编码重读（宿主重读字节重新解释——乱码修复入口）：
 * 必须有磁盘来源（未保存标签无重读对象）+ 非大文件/切片标签（窗口通道不可整体重读）
 * + 目标 ≠ 当前编码（重读成同一编码 = 无意义刷新，置灰防误操作丢未保存编辑） */
export function canReinterpret(tab: EncRuleTab, target: string): boolean {
  return tab.path !== null && target !== tab.encoding && tab.large !== true && !tab.sliceOf
}

/** 转码保存（内存内容不变、改保存编码随下次保存/自动保存落盘，IDEA 语义）：
 * 非大文件/切片标签 + 目标 ≠ 当前编码；未保存标签可用（随另存生效） */
export function canConvert(tab: EncRuleTab, target: string): boolean {
  return target !== tab.encoding && tab.large !== true && !tab.sliceOf
}
