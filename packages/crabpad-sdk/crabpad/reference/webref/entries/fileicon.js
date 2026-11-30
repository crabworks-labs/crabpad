// 场景入口：?frame=N 选帧（帧 0 = main.ts 蓝 glyph；帧 1 = README 灰 glyph）
import { runScene } from './harness.js'

runScene('fileicon', Number(new URLSearchParams(location.search).get('frame') || '0'))
