// 场景入口：?frame=N 选帧（对照帧 0 = 候选 3 条的横幅）
import { runScene } from './harness.js'

runScene('banner', Number(new URLSearchParams(location.search).get('frame') || '0'))
