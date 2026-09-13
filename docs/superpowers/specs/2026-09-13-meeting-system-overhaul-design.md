# 会议系统全面体检与整改设计（P7-M6）

日期：2026-09-13　状态：已用户提出五项整改需求，本设计为实施方案

## 0. 体检结论（用户五点 → 根因）

| # | 用户反馈 | 体检根因 |
|---|---|---|
| 1 | UI 廉价感强 | 工作台为纯功能性布局：纪要结果用 `<pre>` 纯文本渲染（不识别 Markdown）、转写段无头像/卡片层级、录音中无任何声音活跃反馈、空态纯文字 |
| 2 | 语音转文字"不能用/不流式" | ① 切片节奏 30~60s + whisper-server 整段解码 ⇒ 首字延迟 35~70s；② `chunkDone` 事件宿主已发但前端不渲染"识别中"占位段——转写等待期 UI 完全静默；③ 无麦克风音量反馈，用户无法确认在采集；④ 引擎状态只在设置面板深处，工作台不可见。whisper-server 是整段 HTTP 引擎，物理上无逐字流式；本设计以"准流式"（短切片低延迟 + 占位段实时反馈）达到流式观感 |
| 3 | 设置全挤在视图设置 | 会议纪要分组（ASR/LLM/本地引擎/存储迁移）全部塞在 SettingsDialog，与编辑器设置混杂 |
| 4 | 「转写服务」表达不清晰 | `st.asrUrl` 标签字面为"转写服务地址"，无上下文解释；术语不统一（转写/识别/服务混用） |
| 5 | 设置与其他信息转入 SQLite | `history.sqlite3` 已有 meetings/participants(按会)/transcripts/search_documents/memory_items；**会议设置**（editor.meeting 子树+存储目录）与**参会人档案**（participantHistory）仍在 settings.json——本次全部入库 |

## 1. P5：会议设置 + 参会人档案入 SQLite（权威存储迁移）

### 存储模型（db.rs）

新表（`migrate()` 增量批，幂等 `CREATE TABLE IF NOT EXISTS`）：

```sql
CREATE TABLE IF NOT EXISTS meeting_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);   -- value = JSON
CREATE TABLE IF NOT EXISTS participant_profiles (
  name TEXT PRIMARY KEY, organization TEXT NOT NULL DEFAULT '',
  title TEXT NOT NULL DEFAULT '', contact TEXT NOT NULL DEFAULT '',
  updated_unix INTEGER NOT NULL);
```

- `meeting_settings` 单键 `meeting` 存整个会议设置子树 JSON（形状 = settings editor.meeting + `storageDir`）。
- DbStore 新方法：`settings_get(key) -> Option<String>`、`settings_put(key, &str)`、`profiles_list() -> Vec<ParticipantProfile>`、`profile_upsert(..)`、`profile_delete(name)`。

### 宿主权威缓存与读取改道（main.rs）

- `static MEETING_SETTINGS: Mutex<Option<serde_json::Value>>`：启动/`ensure_meeting_db` 时从 DB 载入；**DB 无该键（老库首次）= 一次性迁移**：从 settings.json `editor.meeting` + `editor.meetingStorageDir` 播种并写回 DB，落 diag。
- 读取改道（全部改为 `meeting_setting_*()` 读缓存，缓存为空时回退 settings.json 旧路径——DB 不可用不致会议功能全灭）：
  - `meeting_asr_cfg` / `meeting_asr_cfg_online_configured`（ASR url/key/format/model）
  - `meeting_llm_cfg`（llmUrl/llmKey/llmModel）
  - `meeting_local_asr_cfg`（local.enabled/exe/model/port）
  - 存储目录读点（建会/迁移：`meetingStorageDir` → 子树 `storageDir`）
- `settings.json` 不再删除旧值（向前兼容、可回退），但运行期不再读（迁移播种后 DB 权威）。

### 桥协议（bridge.rs ↔ protocol.ts 严格镜像）

入站：`meetingSettingsGet` / `meetingSettingsSet{patch}`（子树浅合并+字段白名单清洗：字符串长度上限/布尔/端口范围）/ `meetingProfilesGet` / `meetingProfileSave{name,organization,title,contact}` / `meetingProfileDelete{name}`。

出站：`meetingSettingsResult{settings}`（Get 回包 + Set 后广播）/ `meetingProfilesResult{profiles}`。

均后台线程执行 + post_to_ui 回包（UI 线程只渲染约定）。

## 2. P3：会议设置独立弹窗（分类导航）

- 新组件 `ui/src/meeting/MeetingSettingsDialog.vue`，左侧分类导航：**语音识别**（云端 ASR + 本地引擎 + 引擎状态行）/ **纪要生成**（LLM 三件套 + 说话人分离开关）/ **会议存储**（存储目录 + 多源迁移）。读写走 §1 新桥命令，保存即生效（宿主缓存直改，无需重启）。
- 入口：MeetingHome 顶栏齿轮按钮 + MeetingMode 工作台状态栏「会议设置」。
- SettingsDialog 删除会议纪要分组与存储迁移块（连同本地草稿/引擎状态代码），编辑器设置回归纯粹。

## 3. P4：术语统一——「转写服务」→「语音识别（ASR）」

- i18n 全面排查：配置类标签一律「云端语音识别 / 本地语音识别引擎」；`st.asrUrlHint` 写明"留空 = 自动使用本地引擎；填 OpenAI 兼容 /v1/audio/transcriptions 地址"。功能名「转写流/实时转写」保留（指转写产物本身）。

## 4. P2：准流式转写

1. **切片节奏 30~60s → 15~30s**（`CHUNK_MIN_SECS=15`/`CHUNK_MAX_SECS=30`，静音对齐语义不变）：首字延迟从 ~35-70s 压到 ~20-35s；本地 base 模型 CPU 解码 15s 片约 2-5s，可跟上实时。
2. **占位段**：宿主 `chunkDone{seq,t0,t1}` 事件 → 前端立即插入 `pending:true` 占位卡（shimmer「语音识别中…」），`transcript` 事件按 seq upsert 替换；失败段落正常走 ok=false 徽标。
3. **麦克风音量条**：采集管线线程按 250ms 窗聚合 RMS → `audioLevel{level:0-1}` 事件（全零不重发）；前端胶囊与转写头部渲染响应式音量柱，采集是否工作一眼可见。
4. **引擎状态直达**：工作台状态栏增引擎胶囊（本地引擎运行中 / 云端识别 / 引擎未找到），数据来自既有 `meetingStatusResult.localEngine` + §1 设置。

## 5. P1：UI 精装修

- **纪要 Markdown 渲染**：`ui/src/meeting/markdown.ts` 轻量安全渲染器（先全文 HTML 转义再转换：标题/加粗斜体/行内码/列表/表格/引用/分隔线/段落），替掉 `<pre>`；纯函数单测覆盖（含注入用例）。
- **转写卡片**：说话人头像圆片（名字首字 + 哈希色）、时间戳右对齐等宽、失败徽标胶囊化、pending shimmer 占位、悬停操作浮层保留。
- **工作台**：相位胶囊内嵌音量柱（录音中）、空态图标化、状态栏引擎胶囊。
- **首页**：顶栏齿轮入口 + 卡片化列表微调。

## 6. 验证

cargo check/test --offline（db.rs/meeting.rs 新增单测）；`cd ui && npm run build` + 前端单测（markdown 渲染器/占位段 upsert/候选）；便携沙箱真机冒烟：本地引擎零配置拉起 → 实时环境音转写占位段→落段节奏 ≤30s → 音量柱响应 → 会议设置弹窗读写（重启保持）→ 参会人档案入库（settings.json 迁移幂等）→ 纪要 Markdown 渲染。
