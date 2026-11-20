# 会议与语音 — 实施状态

## 已完成

| 里程碑 | 内容 |
|---|---|
| M1–M4 | 宿主管线骨架 → ASR 接入（WASAPI+切片+重转）→ LLM 双源总结 + 确认整理 + 设置分组 → 崩溃恢复打磨 |
| 体检整改（f71b56c） | 会议系统全面体检收口 |
| 历史增强 | 会议历史/草稿/参会人/存储迁移 + SQLite FTS + 会话目录分配 |
| 本地 ASR（2026-10-24） | sherpa-onnx×SenseVoice 进程内（RTF≈0.04，真语音实证）+ WASAPI 实时录音 + 句级上屏 + 原生回放 |
| 语音整改（2026-10-25） | asrLang 透传（auto→英文 / zh→中文 实证根因）+ 句级时间轴 + 输入电平自曝（<0.02 提示先修采集） |
| 桥面 | 会议域命令全对齐（含 meetingStorageMigrate 最后一条，75/75） |

## 仍未实机验证（如实登记，勿当已完成）

- 真实 LLM 服务（本机无外网；已用 loopback HTTP 验证请求体/Authorization/200/401 归因）。
- 两台不同人的真实多说话人会议（声纹合并逻辑有单测，真机分人效果待现场）。
- 活窗口内真实拖动进度条（几何/映射与 paint_range 有单测，鼠标链路待目检）。
- docx 导出（设计内 M4 范围，未实施）。
- sqlite-vec 语义检索（预留接口显式降级，未引入）。

## 回归口径

- `check-asr` 两条探针（装载链路 + `--wav assets/asr/fixtures/zh-verify-16k.wav --lang zh --expect 乡村振兴`）。
- `--shot-app-full` 会议域五帧；`smoke-window.ps1` 活窗例。
