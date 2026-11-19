// 场景入口：?frame=N 选帧（对照帧 0 = 关态选择器；与 ui.js 的 NaiveSelect 镜像）
import { runScene } from './harness.js'

runScene('select', Number(new URLSearchParams(location.search).get('frame') || '0'))
