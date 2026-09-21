/** BOM 菜单可用性纯规则（StatusBar 与 documents store 共用） */
export interface BomRuleTab {
  encoding: string
  bom: boolean
  large?: boolean
  sliceOf?: unknown
}

/** 移除 BOM：带 BOM 标志且非大文件/切片标签（两者磁盘 BOM 现状保留，改标志误导） */
export function canRemoveBom(tab: BomRuleTab): boolean {
  return tab.bom === true && tab.large !== true && !tab.sliceOf
}

/** 添加 BOM：无 BOM、编码有 BOM 概念（GBK 无）、非大文件/切片标签 */
export function canAddBom(tab: BomRuleTab): boolean {
  return tab.bom === false && tab.encoding !== 'GBK' && tab.large !== true && !tab.sliceOf
}
