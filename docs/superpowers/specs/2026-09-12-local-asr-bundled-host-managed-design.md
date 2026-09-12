# 本地语音识别随包分发 + 宿主托管设计（P7-M5）

日期：2026-09-12 ｜ 状态：已实施（含真机冒烟）

## 1. 需求与约束

用户要求：本地语音识别**不由用户自己安装调试**——安装文件与模型随安装包一起分发，
由后台 Rust 宿主统一管理；**必须先验证语音识别模型的开源许可**。

约束：
- 任何 crate 依赖新增需先确认（本设计零新增 crate）；
- 桥协议 `src/bridge.rs` 与 `ui/src/bridge/protocol.ts` 严格镜像；
- UI 线程只负责页面渲染，业务逻辑处理必须全部在后台 Rust 线程（用户 2026-09-12 明确）。

## 2. 许可核验（结论：可捆绑分发）

| 组件 | 许可 | 依据 |
|---|---|---|
| whisper.cpp 引擎（b5130 构建） | MIT | 仓库 LICENSE 原文（Copyright (c) 2023-2026 The ggml authors），GitHub API license.spdx_id=mit，b5130 tag 与 master 的 LICENSE sha 一致 |
| Whisper 模型权重（ggml-*.bin） | MIT | OpenAI 官方 README 明示 "code and model weights are released under the MIT License"；HF `ggerganov/whisper.cpp` 仓库 License 标签 mit |

MIT 允许随商业/闭源安装包捆绑再分发，条件是保留版权与许可声明——两份 LICENSE 文本
（LICENSE-whisper.cpp.txt / LICENSE-openai-whisper.txt）随捆绑目录落盘满足。

## 3. 分发布局与准备脚本

- 安装布局：`{app}\asr\whisper\`（whisper-server.exe / whisper-cli.exe / whisper.dll /
  ggml*.dll 全家桶 / ggml-base-q5_1.bin / 双 LICENSE）。exe 同目录定位（`settings::exe_dir()`），
  不进数据根（避免 migrate_data 卷入 60MB 复制）。
- `tools/prepare-asr.ps1`：
  - 引擎 zip（官方 CI b5130 `whisper-bin-x64.zip`，8.5MB）sha256 校验后只解压 server
    运行子集（14 文件，剔 test/talk/cublas 等）；
  - 模型 `ggml-base-q5_1.bin`（59.7MB，多语种、中文可用）以 HF LFS OID 作 sha256
    （脚本常量 + 落盘 .sha256 双保险）；换档（如 small-q5_1 190MB）只改脚本常量；
  - GitHub/HuggingFace 直连失败自动切镜像（ghproxy / hf-mirror）；
    `CRABPAD_ASR_MIRROR=gh|ghproxy|hfmirror` 可强制；幂等：存在且校验通过即跳过；
  - `build-installer.ps1` 打包前自动调用，失败即中止；crabpad.iss `[Files]` 一条
    recursesubdirs 条目装进 `{app}\asr\whisper\`；`assets\asr\` 下载缓存不入库。
- 便携/开发模式：同一规则（exe 同目录 asr\whisper\），冒烟直接拷贝。

## 4. 宿主托管（src/main.rs）

- `resolve_local_asr(enabled, manual_exe, manual_model, base_dir, port)` 纯函数：
  解析顺序 = settings 手填路径（exe+model 均存在才采纳，失效自动降级不阻塞）>
  内置 `<exe_dir>\asr\whisper\`（缺省模型 ggml-base-q5_1.bin，缺失回退目录内首个
  ggml-*.bin，用户换档零配置）> None（云端回退，静默不报错）。单测 7 个。
- `local.enabled` 前端缺省 true（开箱即用；显式 false = 用户关闭走云端）。
- spawn（meetingModeOn）：`whisper-server -m <model> --host 127.0.0.1 --port 18930`
  CREATE_NO_WINDOW，输出丢弃；新增 **TCP 就绪探测线程**（500ms×40 次连 127.0.0.1:port，
  结果只落 diag 不阻塞不重试）——server 模型加载完成才开始 listen，此前无探测首切片
  易吃重试预算；spawn/失败补 diag 留痕（此前静默）。
- 进程生命周期：随会议模式启停（mode off kill+wait）+ 应用退出兜底，无新增泄漏面。
- 协议增量：`meetingStatusResult.localEngine{bundled,running}`（bundled = exe 同目录
  引擎就绪；running = 子进程存活）。protocol.ts 解析缺省容忍（旧宿主省略键不拒绝）。
- 前端：设置面板「引擎状态」行三态（运行中=绿 / 已就绪=灰 / 未找到=橙警示）、
  手填路径改「可选」语义（留空=用内置），中英 i18n。

## 5. 真机冒烟暴露的主干 P0 回归（已修复，回归单测入套）

### 5.1 三级树被吞（session_dir）

`session_dir(root, project, date, "")` 空 id 时 `join("")` 产生尾随分隔符，随后
`parent()` 把日期层当文件名剥掉 → 会话目录落成 `项目\场次` 两级；而列表
（find_sessions）、崩溃恢复（find_recoverable）、迁移扫描（collect_meeting_sessions）
全部按 `项目\日期\场次` 三级扫 → **列表永远为空、崩溃恢复失效**。
既有单测只断言存在性/唯一性未断言完整路径，未拦住。修复：显式空 id 分支返回日期
目录本身；回归单测断言三级路径。

### 5.2 切片器碎渣片（PcmChunker）

`scan()` 用**全局 consumed** 推 elapsed 判 MIN/MAX，但静音排空分支每次只前移一个
窗口（64ms）——环境噪声 RMS 在 350 阈值上下抖动时，全局秒数迅速过 MIN 而 buf 内
只剩短余量，一响一静交替即 `drain(..pos)` 切出 64~128ms 碎片：实测 3 分钟会议产出
772 个 0.1s 碎片，全部走落盘+HTTP 转写+transcript 事件，事件洪泛直接拖挂 UI。
修复：MIN/MAX 按**本片 buf 内积累量**（pos+WINDOW）计；`flush()` 仅当余量含可听
窗口（audible）才产出（纯静音残尾静默丢弃），flush 前补扫一遍置 audible（scan
产出即返回，切走前段后剩余 loud 窗本轮未扫）。回归单测 3 个（排空后不成片 /
交替噪声零碎片 / 既有语义保持）。

### 5.3 AppHang（UI 线程重活）

点结束会议→返回列表/刷新时主进程挂起（Windows AppHangB1，两次真机复现）：
`meetingList` 在 **UI 线程**同步做多根扫描 + SQLite **FTS 全量重建**（DROP/重建
虚表+清空重灌，WAL 积 2MB，叠加杀毒扫描文件 IO 秒级）。按用户约定「UI 线程只渲染，
业务逻辑全部后台 Rust」改造：**meetingList / meetingStatus / meetingOpen /
meetingArchive / meetingSearch / meetingStorageMigrate** 六命令全部改后台线程执行，
回包经 `post_to_ui`（既有队列 + WM_APP 派发，与 summarize 同模式）回 UI 线程投递。
全部 flow 本就走 Mutex 全局，无新数据竞争面。冒烟实证：返回列表/刷新即时响应。

## 6. 冒烟实证（四轮便携沙箱，a11y 后台手法）

1. 内置引擎自动定位拉起（diag: `local ASR spawned port=18930 model=ggml-base-q5_1.bin`
   + `ready on 127.0.0.1:18930`）；
2. 真实环境音转写：420 字、按 30s 节律 8~11 片（修复前同场景 302~772 碎片）；
3. 结束会议 8 秒内 11/11 切片转写完成落 done；
4. 返回列表秒开（三个项目分组正确显示）；退出会议模式引擎子进程消亡；
5. 杀进程遗留会话重启后恢复语义正确（收尾切片 [0,10] 转出 "[Laughter]"）。

## 7. 遗留

- 模型档位：base-q5_1 中文精度有限，M3 段内人工修正兜底；换 small-q5_1 只改
  prepare-asr.ps1 常量（+130MB 安装包体积自酌）。
- docx 导出仍留位（meetingExportDocx，见 M4）。
