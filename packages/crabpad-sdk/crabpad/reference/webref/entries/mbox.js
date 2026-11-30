// 场景入口：?frame=N 选帧（帧语义与 Rust scene_mbox 对齐；只实现对照帧 0/1）
import { runScene } from './harness.js'

runScene('mbox', Number(new URLSearchParams(location.search).get('frame') || '1'))
