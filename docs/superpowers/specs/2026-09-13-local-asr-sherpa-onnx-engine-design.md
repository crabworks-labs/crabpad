# 本地语音识别引擎升级——sherpa-onnx 双引擎接入设计（M-A/M-B/M-C）

日期：2026-09-13
状态：M-A 实施中（本文档随实施更新）
前置调研：2026-09-13 全网调研（FireRedASR / Qwen3-ASR / SenseVoice / Paraformer / 说话人分离 / DeepFilterNet 降噪）

## 1. 背景与动机

- 现有本地引擎 = whisper.cpp `ggml-base-q5_1.bin`，中文（普通话）解码**经常输出繁体**（base 档模型训练分布所致，whisper.cpp 社区已知问题），`-l auto` + 无 initial prompt 放任了该行为。
- 用户新诉求（2026-09-13）：**暂不考虑体积**，优先 ① 转写质量与方言 ② 说话人识别（音色区分）③ 可自训练 ④ 降噪提准。
- 调研结论（要点）：
  - 精度/方言：FireRedASR v2（CER ≈ 2.89%，支持粤语/四川话/上海话/吴语/闽南话）、Qwen3-ASR（22 种中文方言，SOTA）、SenseVoice-small（快、简体、附带情感/事件）均显著优于 whisper base。
  - 说话人识别：sherpa-onnx 同一运行时提供 `sherpa-onnx-offline-speaker-diarization`（pyannote segmentation + CAM++ 声纹 + 聚类），且 CAM++ 声纹嵌入可做**参会人声纹注册**（对接既有 `participant_profiles` 档案）。
  - 降噪：sherpa-onnx 内置 GTCRN / DPDFNet（DeepFilterNet）语音增强；DeepFilterNet 本身是 Rust 实现（`deep_filter` crate）可进采集线程（引 crate 需按约定确认）。
  - 可自训练：Qwen3-ASR 官方开源微调教程；Whisper 系 PyTorch LoRA 微调后转 GGML；Paraformer 热词零训练纠正术语。
- **中期方案（用户已确认）**：引入 sherpa-onnx 作为第二本地引擎，一个子进程运行时覆盖 转写+说话人分离+降噪 三诉求；现有 whisper.cpp 引擎保留为可切换项。

## 2. 事实核查（2026-09-13，决定接入形态的关键结论）

- **sherpa-onnx 没有 C++ HTTP server**（网络资料有误，源码树核实）：C++ 侧仅有 WebSocket server（依赖 boost，**Windows 发行包不含**）；Python http_server.py 需 Python 运行时，均不可用。
- Windows 发行包 `sherpa-onnx-v1.13.8-win-x64-static-MT-Release-no-tts.tar.bz2`（约 238MB，全静态、无 DLL 依赖）的 `bin/` 含：
  - `sherpa-onnx-offline.exe`：离线转写 CLI。**stdout 每行一个 JSON 结果**（`AsJsonString()`，含 `text`，SenseVoice 另有 `timestamps`/`lang`/`emotion`/`event`），配置 dump 与 RTF 统计走 stderr；支持多 WAV 批量；输入须 16-bit PCM WAV（我们切片 16k/16bit/mono 直接兼容）。
  - `sherpa-onnx-offline-speaker-diarization.exe`（M-B 用）。
- SenseVoice 模型（sherpa-onnx 版）：`model.int8.onnx`（约 228MB）+ `tokens.txt`，HF `csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17`（镜像 hf-mirror.com）。int8 在 CPU RTF ≈ 0.09~0.16，**直接输出简体中文**。
- **接入形态决策**：whisper.cpp 保持常驻 HTTP server；sherpa-onnx 走**按切片调 CLI**（每片 spawn 一次 + wait 超时 + stdout JSON 解析）。代价 = 每片模型加载 1~2s（相对 15~30s 切片节奏可忽略），换来零新增 Rust crate、零 C++ 构建，符合「新增依赖先确认」硬约定。
- 备选升级路径（记录备用）：sherpa-onnx WebSocket server（需自编译）或 Rust binding（sherpa-rs 等，引 crate 需确认）——按片 CLI 在真机冒烟暴露延迟问题后再评估。

## 3. 总体架构

```
MEETING 设置 meeting.sqlite3 editor.meeting（"meeting" key）
  local: { enabled, engine: "whisper"|"sherpa"（缺省 whisper，兼容旧配置）,
           exe, model, port }

引擎目录布局（prepare-asr.ps1 下载缓存 / 安装包 {app}\asr\）：
  asr\whisper\whisper-server.exe + ggml-*.bin          （现有，不动）
  asr\sherpa\sherpa-onnx-offline.exe
           \model.int8.onnx + tokens.txt                （M-A 新增，扁平布局）
  （M-B 预留：asr\sherpa\diarization\{segmentation-*.onnx, campplus-*.onnx}）

ASR 路由（每切片重读，与现有「在线失败回退」语义兼容）：
  AsrRoute = Cloud(AsrConfig) | LocalWhisper{port} | LocalSherpa{exe,model,tokens}
  优先级不变：本地引擎激活（kind 置位/回退位） > 在线 ASR；
  在线未配置且本地引擎可用 → 本地。

状态回包 meetingStatusResult.localEngine 增 kind（"whisper"|"sherpa"，旧前端容忍缺省）；
bundled = 按当前引擎 kind 探测对应目录；running = whisper 子进程存活
（sherpa 无常驻进程，running 恒 false，UI 显示「已就绪」）。
```

## 4. M-A（本次实施）：引擎抽象 + sherpa-onnx SenseVoice 转写

### 4.1 宿主

- 新模块 `src/meeting_asr_local.rs`（纯函数 + 单测）：
  - `sherpa_args(model, tokens: Option<&str>, wav, use_itn) -> Vec<String>`：`--sense-voice-model/--tokens/--use-itn` + WAV 位置参数。
  - `parse_sherpa_stdout(out) -> Option<SherpaAsrResult{text, lang}>`：取**最后一行**可解析 JSON 且含 `text` 字段者（容忍 stderr 混入/前缀行/CRLF）。
- `src/main.rs`：
  - `LocalAsrKind`（Whisper/Sherpa）+ `meeting_local_asr_cfg()` 返回结构体（enabled/engine/exe/model/port）。
  - `resolve_local_asr` 引擎感知：whisper 走现有逻辑不动；sherpa 查 `asr\sherpa\sherpa-onnx-offline.exe`，模型 = 手填 > 扁平 `model.int8.onnx` > 目录一层内 `*.int8.onnx`（排序取首），tokens = 模型同目录 `tokens.txt` > sherpa 根。
  - `AsrRoute` 枚举替换 `meeting_asr_cfg()`（Cloud/LocalWhisper 仍经 `http::asr_transcribe`，LocalSherpa 走 CLI spawn + 120s wait 超时 + stdout 解析；重试 3 次 × 500ms 退避沿用）。
  - 本地激活位：`MEETING_LOCAL_ASR_KIND`（whisper=spawn 成功置位；sherpa=引擎解析成功即置位，无常驻进程）；modeOff 清位 + 杀子进程；在线失败回退 `try_fallback_to_local` 按 kind 分派。
  - modeOn：sherpa 引擎解析成功即 diag 留痕（无 probe 线程）；whisper 沿用 spawn+probe。
  - 设置白名单 `merge_meeting_settings`：`local.engine` ∈ {whisper, sherpa}，非法保持现值。
  - `bundled_asr_present`/`meetingStatusResult.localEngine` 按 kind 探测并上报 kind。

### 4.2 prepare-asr.ps1 与安装包

- 脚本扩展（幂等、沿用 Invoke-Download 镜像回退）：
  - 引擎：`sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-no-tts.tar.bz2`（约 24.8MB；sherpa-onnx.dll/onnxruntime.dll 随 bin/ 落盘，MT 运行时免 VC++ redist；曾评估 238MB 全静态包，功能等价、仅为下载效率选 shared）→ 解压 CLI 与运行时 DLL 到 `assets\asr\sherpa\`（校验：exe 存在 + 体积下限；tar 无官方 sha256，脚本首跑后回填实测值）。
  - 模型：HF `model.int8.onnx`（sha256 落盘缓存双保险，同现有机制）+ `tokens.txt` → `assets\asr\sherpa\`。
  - sherpa-onnx Apache-2.0 许可文本随目录落盘。
- `tools/crabpad.iss` 增 `asr\sherpa\*` Files 段（体积不再敏感，开箱即用）。

### 4.3 前端

- `protocol.ts`：`LocalAsrEngineStatus` 增 `kind?: 'whisper'|'sherpa'`（缺省容旧宿主，归一 'whisper'）。
- `MeetingSettingsDialog.vue` 语音识别页签：本地引擎 select（whisper.cpp = 经典兼容 / sherpa-onnx = 中文增强推荐）；选中 sherpa 时端口/手填 exe 提示语切换为「模型路径」，状态行文案按 kind 区分。
- `i18n.ts` 中英新键（引擎名/hint/状态）。

### 4.4 测试与冒烟

- 宿主单测：sherpa_args 顺序、stdout 解析（正常/混杂行/CRLF/空 text）、resolve sherpa 扁平与一层回退、kind 解析、白名单非法值拒绝。
- 前端：protocol 归一测试（kind 缺省/非法容忍）。
- 真机冒烟（便携沙箱 + 真实麦克风，CDP 脚本）：设置切 sherpa → 进会议模式（无常驻进程、diag 留痕）→ 录音 → 切片后 spawn CLI → 转写事件**简体中文** → 结束 done → 切回 whisper 仍走常驻 server。

## 5. M-B（后续）：说话人分离与声纹注册

- 会话结束后（或结束中）对全量切片跑 `sherpa-onnx-offline-speaker-diarization`（pyannote segmentation + CAM++ embedding，模型下载进 `asr\sherpa\diarization\`），输出说话人区间 → 与转写段时间窗对齐回填 speaker。
- **声纹注册**：设置弹窗参会人档案增「录入声纹」（CAM++ 嵌入向量存 sqlite blob），转写段说话人 = 与注册声纹余弦相似度最高者（超阈值），未匹配保留「说话人 A/B」。
- 事件与 UI：diarization 后台线程 + 完成事件；TranscriptStream 说话人色签沿用。

## 6. M-C（后续）：降噪进采集线程

- 首选 DeepFilterNet（Rust `deep_filter` crate，引依赖需确认）在 WASAPI 采集线程切片落盘前做语音增强，设置开关 + A/B（模型对高频语音偶有损伤）。
- 备选：sherpa-onnx GTCRN（若走 CLI 无现成 denoiser exe，需评估 Rust binding）。

## 7. 风险与权衡（实施后补充的实证坑）

- **sherpa-onnx CLI 的 Windows 路径约束（真机冒烟实证）**：CLI 按 UTF-8 解释
  argv 路径，CRT 转出 ANSI（GBK）字节，中文目录下 WAV 报 "does not exist"。
  已修：WAV 非 ASCII → 复制到 ASCII 暂存目录；模型/词表非 ASCII → GetShortPathNameW
  取 8.3 短路径；stderr 读线程必须 lossy（GBK 字节会让 read_to_string 静默失败）。
- **ParseOptions 旗标形式**：必须 `--x=y` 连写单 argv；ITN 旗标实名
  `--sense-voice-use-itn`。
- 按片 spawn 的模型加载延迟（+1~2s/片）与杀毒扫描（360 可能逐次扫描 exe）——CLI
  调用实测整体可接受；不达标再评估常驻化（发行包实际含 websocket-server.exe，
  或 Rust binding）。
- SenseVoice int8 量化精度略降（fp32 895MB 备选，模型路径可手填切换）；真实
  会议语料听感待用户开麦后回归。
- FireRed-ASR2 CTC（方言更强）sherpa-onnx 已支持，留 `--fire-red-*` 参数组后扩展
  （模型路径白名单化后零结构改动）。
- `local.engine` 旧配置缺省 whisper，老用户零感知。
