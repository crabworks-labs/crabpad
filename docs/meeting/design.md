# 会议与语音 — 设计

## 会议模式（backend/crates/crabpad-meeting/src/）

- 状态机（宿主持有，`meeting::advance` 纯函数）：`idle → recording ⇄ paused → stopping → done`，
  草稿（draft）独立阶段；非法转移拒绝并回包 `ok:false`。
- 存储树：`<存储根>\<项目名|默认会议>\<yyyymmdd>\<yyyymmdd-HHMMSS>\` → `meeting.json`
  （状态 + 转写段落数组，原子写）+ `notes.md`（手工记录镜像）+ `chunk-*.wav` + 纪要产物。
- 录音为可选：纯手工记录也能开会（ASR 未配置不阻塞进入）。

## 存储根迁移（A.24/A.25）

- `migrate_meeting_sources`：跨根迁移、校验、tombstone、多根去重；`meetingStorageMigrate` 桥命令。
- **自动迁移**：两个设置写入口（settings_put / persist_meeting_settings）用 `meeting_root_key()`
  判定改根 → `queue_auto_migrate` → `pump_bridge` 回包投递完毕后 `flush_auto_migrate`。
  顺序契约：设置回包先于迁移回包（锁 `bridge_meeting_settings_set_auto_migrates_default_root_into_new_path`）。
- 并发门控 `MEETING_MIGRATE_BUSY` + `MigrateBusyGuard`（RAII 复位）；进行中会议 queue/flush 两处各拒一次；
  忙时回 `ok=false/retryable=true`，pending 放回待下次桥活动重试（不静默丢弃）。
- **并集语义**：仅「error 为 null 且 deleted=true」的源从 `meetingStorageHistory` 摘除；
  未出现在本次结果里的旧源必须保留（勿改回整体覆盖——乱序回包会静默丢源）。

## 本地 ASR（backend/crates/crabpad-meeting/src/asr/）

- 引擎：SenseVoice-Small + Silero VAD，sherpa-onnx **v1.13.8** C API 进程内 FFI（不开子进程/不监听端口）。
- 采集：WASAPI 16kHz/16bit/单声道实时录音；随会议启动自动开录音；15s 切片直落会话目录。
- 转写：逐片 worker 队列 → chunkDone/transcript 事件上屏；句级时间轴
  （VAD 段起点 = timeline_origin + 段局部起点）；失败切片重试入口。
- **语种透传**：`asrLang` 默认 `zh` 一路传到引擎实例；引擎复用键含 language
  （修复「中文被识别成英文」——根因是设置未透传，不是翻译覆盖）。
- 音频回放：原生 WASAPI 回放（playback.rs）。
- 模型包：`<安装目录>\asr\`（runtime/models/vad 布局 + checksums + licenses）；
  用户自训包放 `<数据根>\asr\models\<packageId>`；缺包/不兼容/损坏如实失败，不静默回退。

## LLM 总结（backend/crates/crabpad-meeting/src/llm.rs）

- OpenAI 兼容 chat/completions，地址/密钥/模型可配置；密钥仅落本地 settings、不进日志。
- **双源合并**：LLM 同时拿手工记录 + 转写原文，正文优先手工记录（人工判断更准），
  转写补遗漏与引述；MD 模板：议题与讨论 / 会议结论 / 待办事项 / 双附录。
- 说话人：声纹合并（campplus-zh-en；两台不同人的真实多说话人效果待真机）。

## 会议检索

- 当前词法检索由 `backend/crates/crabpad-meeting/src/search.rs::search_sessions` 的纯 Rust 目录扫描与逐文件匹配实现；metadata/notes/minutes/transcript 的命中来源、时间窗与最新优先顺序保持原生线既有语义，并非 SQLite/FTS5。
- semantic 显式 CapabilityUnavailable；hybrid 按 lexical 执行并标记 degraded，不伪造向量结果。SQLite/FTS5/sqlite-vec 属后续评估，当前未引入。
- 会议历史两级树（项目/日期倒序）；参会人档案（对象数组，兼容旧字符串数组）。
