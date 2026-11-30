// 场景入口：?frame=N 选帧（对照帧 0 = 读取中；帧 2 = memTick 后的数字表格）
import { runScene } from './harness.js'

runScene('about', Number(new URLSearchParams(location.search).get('frame') || '2'))
