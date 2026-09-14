# 域拆分重构设计规格（2026-09-14）

代码体检整改批次的收尾项：main.rs 域拆分 + HostAction dispatch 按域拆 + protocol.ts 按域分文件。
**纯结构调整，行为零变化**。用户已于 2026-09-14 确认「全拆」蓝图。

## 背景与动机

- `src/main.rs` 5788 行 / ~178 函数：窗口壳 + 启动画面 + 文件 IO flow + 会议域（约 57 函数、
  后 2500 行）混居；会议域（P7-M1 起）持续膨胀是主因。
- `ui/src/bridge/protocol.ts` 1344 行单文件：chrome/editor/plugins/meeting 四域消息
  接口 + 解析器混居。
- 硬性约定 8：未经确认不重构模块边界与桥协议消息表——本规格即确认后的执行蓝图。

## 验收门（每一步执行后必过）

1. `cargo check --bin crabpad --offline` 零警告；
2. `cargo test --bin crabpad --offline` **297 全绿且计数不变**（拆分不增删测试，
   只搬迁；少一个即停查）；
3. 前端 `npm test` 51 全绿 + `npm run build` 通过；
4. 桥协议镜像契约保持：bridge.rs 消息表不动（本重构不改任何消息），protocol.ts
   分文件后对外导出形状不变。

## Step A：protocol.ts 按域分文件

新目录 `ui/src/bridge/protocol/`：

| 文件 | 内容 |
|---|---|
| `shared.ts` | isObject 等基础守卫 + 跨域公共类型 |
| `chrome.ts` | ready/windowMin/Max/Close/Drag + init 回包 |
| `editor.ts` | 文件 IO/settings/recent/session/format/backup/image/cache/大文件/workspace/跨文件查找替换/runCommand/diff 全部消息 |
| `plugins.ts` | pluginList/SetEnabled/Uninstall + memInfo/memRelease |
| `meeting.ts` | 会议域全部入站/回包/事件消息 |

每域文件导出：消息接口 + 域内 HOST 类型数组 + `parseXxxHostMessage(o)`（现 parseHostMessage
switch 的域内分支平移）。`protocol.ts` 保留为组合层：re-export 全部类型 +
ClientMessage/HostMessage 联合 + HOST_TYPES（域数组拼接）+ isHostMessage +
parseHostMessage（域解析器 `??` 链式——每个 t 恰属一域，字段校验失败仍回 null，
语义逐比特保持）。

**导入点零改动**：`import from './protocol'` 仍解析到 protocol.ts（TS/Node 文件优先于
同名目录），protocol.ts 内部再 import './protocol/meeting' 等目录文件。client.ts、
App.vue、stores、组件全部不动。

## Step B：main.rs 会议域抽出 → src/meeting_host.rs

移动清单（main.rs → meeting_host.rs）：

- **statics ×18**：MEETING / MEETING_PERSIST / MEETING_DB / MEETING_CONFIG_DB /
  MEETING_SETTINGS / MEETING_DIR / MEETING_SEQ / MEETING_AUDIO /
  MEETING_PIPELINE_GENERATION / MEETING_PIPELINES / MEETING_ASR_PENDING /
  MEETING_LOCAL_ASR / MEETING_LOCAL_ASR_KIND / MEETING_ASR_FALLBACK /
  MEETING_CONFIG_ROOT_OVERRIDE / MEETING_CONFIG_TEST_LOCK / MEETING_SUMMARY_BUSY /
  MEETING_AUDIO_MERGE_BUSY
- **类型 ×9**：MeetingPipelineToken / PipelineSender / CapturePipelineExit /
  MeetingPipeline / AsrJob / AsrRoute / LocalAsrKind / MeetingLocalAsrCfg /
  LocalAsrEngine
- **函数 ~60**：管线基础设施（pipeline_commit_guard/commit、archive_commit、
  close_sender_*）+ 便携会议设置三件（effective_meeting_root、prepare/finish_
  portable_meeting_settings）+ 会议配置库（ensure_meeting_config_db、seed/legacy/
  doc/setting_str/merge/persist 系列）+ DB 助手（sync_meeting_index、open/ensure/
  reset_meeting_db、is_db_corruption_error）+ 全部 flow_meeting_* + ASR 路由/引擎
  （resolve_local_asr、activate_local_engine、spawn_whisper_child、find_sherpa_* 等）
  + 转写管线（spawn_capture_pipeline、write_chunk、spawn_asr_worker、
  try_fallback_to_local、transcribe_*、sherpa_transcribe、finalize_chunk 等）
- **meeting_audio_asset**：移入 meeting_host（pub(crate)），handlers.rs 改调
  `crate::meeting_host::meeting_audio_asset`
- **测试**：main.rs 现 36 个测试中会议域 ~28 个随函数搬入 meeting_host.rs
  `mod tests`（含 MEETING_CONFIG_TEST_LOCK 串行约定）；窗口/启动/编辑器 ~8 个留
  main.rs。**总数仍 297**

留 main.rs：窗口壳/启动画面/main() dispatch/文件 IO flow/设置 flow/cache/mem/
post_to_ui（转 pub(crate)，全域共用）/HOST_POST_QUEUE。

可见性：meeting_host 内被 main.rs 调用的（flow_meeting_*、便携三件、
meeting_audio_asset）标 pub(crate)；其余保持私有。

## Step C：HostAction dispatch 按域拆

main() 的 HostAction 大 match：会议臂全部移除，改为**兜底臂**
`action => meeting_host::dispatch_action(action)`；meeting_host::dispatch_action
匹配全部 Meeting* 变体（现样搬运：后台线程 + post_to_ui / 同步回包），
`_ => {}` 兜底。

**已知取舍**：新 HostAction 变体若漏接会落入兜底静默忽略（失去全匹配编译检查）——
桥白名单语义本就是「未知忽略」，dispatch_action 的 `_` 臂加 diag 留痕缓解；
settingsPut 臂内的存储迁移触发块留 main.rs（调 meeting_host::flow_meeting_storage_migrate）。

## 执行与提交

Step A/B/C 各独立 commit（每步过验收门，便于 bisect）：
1. `refactor(ui): protocol.ts 按域分文件`
2. `refactor(host): main.rs 会议域抽出 meeting_host.rs`
3. `refactor(host): HostAction dispatch 会议域移交 meeting_host`

收尾：release 构建 + git diff 审查 + AGENTS.md 目录速览/关键索引同步。
