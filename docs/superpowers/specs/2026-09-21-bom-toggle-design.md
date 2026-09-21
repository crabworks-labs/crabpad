# BOM 可见可控（IDEA 式）+ 保存 BOM 缺陷修复 — 设计规格

日期：2026-09-21
状态：待用户评审
需求来源：用户「增加一个功能 去 bom 学习 notepad++ 或者 idea」→ 选定 IDEA 形态：
状态栏编码项可点击，弹出「移除 BOM / 添加 BOM」小菜单；变更落内存标志，随正常保存链路落盘。

## 1. 背景与现状

BOM 处理已具备的能力：

- `src/lang.rs::Encoding::detect` 返回 `(编码, 是否带 BOM)`，解码侧 UTF-8/UTF-16 均正确剥 BOM；
- 打开/读盘链路全程穿透 BOM 字节（大文件切片 `write_slice` 按磁盘现状保留）；
- `Encoding::bom_bytes()` 提供「该编码的 BOM 字节」，GBK 返回 `None`（无 BOM 概念）。

两个缺口：

1. **用户不可见不可控**：BOM 标志在 `host.rs::read_file_with_cap` 处被丢弃（`_bom` 下划线弃用），
   状态栏编码项只显示编码名，用户既看不出文件带不带 BOM，也无法移除/添加（Notepad++/IDEA 均有此能力）。
2. **既有缺陷（本次一并修复）**：保存链路「显式编码 ⇒ 必然带 BOM」——
   - `read_file_with_cap` 丢掉了 BOM 标志，前端 tab 上没有该状态；
   - 前端 `saveActive` 总是显式传 `tab.encoding`（如 `"UTF-8"`）；
   - 宿主 `write_file`（host.rs）对显式编码一律 `with_bom = true`，而 `Utf8.bom_bytes() = Some(…)`。
   - **推演结论：打开任何无 BOM 的 UTF-8 文件，不改一字，Ctrl+S 即被写入 `EF BB BF`**。
     GBK 无此问题（`bom_bytes()=None`）。实施第一步先写回归单测实证此缺陷，再随本功能修掉。

## 2. 设计总览：bom 标志位全链路贯通

```
磁盘文件 ─Encoding::detect→ (enc, bom)
   → fileOpened/fileLarge 回包带 bom
   → 前端 DocTab.bom（状态栏显示「UTF-8 BOM」）
   → 用户在状态栏菜单点「移除/添加 BOM」→ 改 tab.bom + 置 dirty（不立即写盘）
   → Ctrl+S / 自动保存 / 另存为 → fileSave/fileSaveAs 带 bom
   → 宿主 write_file 按显式 bom 位写盘
```

对齐 IDEA 语义：BOM 是文件属性，切换即时标记未保存，随保存一次性落盘；undo 栈不掺和（BOM 不是文本内容）。
**不做** Notepad++ 的编码转换（GBK↔UTF-8 等）——无此诉求，留后续。

## 3. 宿主改动

### 3.1 src/host.rs

- `FileContent` 增 `pub bom: bool`；`read_file_with_cap` 把 `Encoding::detect` 的第二返回值穿出来。
- `write_file(path, text, encoding, bom)` 增第 4 参 `Option<bool>`，语义表：

| encoding | bom 参数 | 行为 |
|---|---|---|
| Some(name) | Some(true) | 编码按 name；该编码有 BOM 字节则写 BOM（GBK 写 BOM = 无操作，`bom_bytes()=None` 自然跳过） |
| Some(name) | Some(false) | 编码按 name；**不写 BOM**（缺陷修复主路径） |
| Some(name) | None | 旧语义兜底：`with_bom = true`（与现状一致；新前端恒传 bom，此分支仅兼容未知调用方） |
| None | Some(b) | UTF-8 + 显式 b（显式位优先于「None=无 BOM」缺省） |
| None | None | UTF-8 无 BOM（新文件缺省，不变） |

- 现存调用方适配：`flow_save` / `flow_save_as_to` 透传 Option<bool>；tests 既有用例签名补参。

### 3.2 src/main.rs

- `flow_open`：`outbound_file_opened` 增 bom 参数；大文件臂 `outbound_file_large` 增 bom
  （取自 `host::sniff_large` 内部已有的检测，`LargeInfo` 增字段）——大文件仅用于状态栏显示。
- `flow_save` / `flow_save_as_to`：签名增 `bom: Option<bool>` 透传。

### 3.3 src/bridge.rs（与 ui/src/bridge/protocol/editor.ts 严格镜像）

- 入站 `HostAction::FileSave` / `FileSaveAs` 增 `bom: Option<bool>`（bool 或缺省）。
- 出站 `fileOpened` 增 `bom: bool`；`fileLarge` 增 `bom: bool`（仅显示用）。

### 3.4 src/session.rs

`normalize_tab` 字段白名单增 `"bom"`（缺省 false）——否则会话往返丢标志，恢复后保存行为漂移。

## 4. 前端改动

### 4.1 ui/src/bridge/protocol/editor.ts（镜像）+ client.ts

- `FileSaveMessage` / `FileSaveAsMessage` 增 `bom?: boolean`。
- `FileOpenedMessage` / `FileLargeMessage` 增 `bom: boolean`，解析端可选容缺省 false（容忍旧宿主，
  同 `localEngine` 先例——虽然单 exe 无混搭，按项目惯例保守处理）。
- `SessionTabPayload` 增 `bom?: boolean`（旧会话载荷缺省 false）。
- `sendFileSave` / `sendFileSaveAs` 增可选参透传。

### 4.2 ui/src/stores/documents.ts

- `DocTab` 增 `bom: boolean`；`appendTab` 增可选参 `bom = false`，全部调用点补齐：
  新建 false、fileOpened 用回包值、会话恢复用载荷值（?? false）、大文件/切片/查找导出标签 false。
- 新 action `setBom(target: boolean)`：改 activeTab.bom + 置 dirty（大文件与切片标签由 UI 层禁用，
  action 内再兜一道防御）。
- `saveActive` / `saveAsActive` / 自动保存链路：`sendFileSave(..., tab.bom)`。

### 4.3 ui/src/components/StatusBar.vue

- 编码项改为可点击（hover 高亮 + 焦点环，药丸风格按既有 UI 语言）：
  文本 = `${encoding}${bom ? ' BOM' : ''}`。
- 点击弹小菜单（fixed 定位，锚在编码项上方，圆角+阴影+主题边框，与查找浮层同语言；左对齐）：
  - 头部行：当前编码名（不可点，仅展示）；
  - 「移除 BOM」：`tab.bom === true` 时可用；
  - 「添加 BOM」：`tab.bom === false` 且编码非 GBK 时可用；
  - 大文件标签 / 切片标签：两项均禁用（切片保存走 writeSlice 保留磁盘 BOM，改标志会误导）；
  - 点击项 → `docs.setBom` → 关菜单；Escape / 点外部 / 切标签收起。
- i18n（中英）：`bom.remove`「移除 BOM」/ "Remove BOM"、`bom.add`「添加 BOM」/ "Add BOM"、
  `bom.current`「当前编码」/ "Encoding"。

## 5. 禁用矩阵

| 标签形态 | 显示 BOM 后缀 | 移除/添加 |
|---|---|---|
| 常规文件（UTF-8/UTF-16 系） | ✓（detect 结果） | ✓ 互斥可用 |
| GBK 文件 | 无后缀（无 BOM 概念） | 双禁用 |
| 大文件标签（large） | ✓（嗅探显示） | 双禁用（切片链路保留磁盘 BOM；整文件重写留后续） |
| 切片编辑标签（sliceOf） | 缺省不显示 | 双禁用 |
| 未保存新标签 | 无后缀（缺省无 BOM） | ✓（添加后随另存为落盘） |

## 6. 缺陷修复语义（与功能的契约）

- 修复后：**打开什么编码形态，保存就保持什么形态**——无 BOM 的 UTF-8 保存仍无 BOM；
  带 BOM 的保存仍带 BOM；GBK 保码不变。BOM 只因用户显式操作而变。
- 兼容兜底：`bom` 字段缺省时宿主走旧语义（见 3.1 表）——行为对未知输入不变，修复由前端显式位完成。

## 7. 测试与验收

宿主单测（cargo test）：

1. **缺陷回归（先红后绿）**：`write_file(path, text, Some("UTF-8"), Some(false))` → 首字节非 EF；
   修前同形状（现有 write_file）写出的确带 BOM（实证推演）。
2. 显式位矩阵：Some("UTF-8")×{Some(true),Some(false),None}、None×{Some(true),None} 五格字节头断言；
   GBK×Some(true) 不长 BOM。
3. 往返：带 BOM 写→`read_file_with_cap`→`bom==true` 且文本无 BOM 字符；无 BOM 同理 false。
4. session normalize：载荷带/不带 bom 键往返。

前端单测（npm test）：

5. fileOpened/fileLarge 解析：带/缺 bom 键容错；SessionTabPayload 同。
6. setBom：改标志+置 dirty；大文件/切片防御分支。

冒烟（CDP 便携沙箱，新 `ui/smoke-bom.mjs`）：

7. 造带 BOM 的 UTF-8 文件 → fileOpen → 状态栏显示「UTF-8 BOM」→ 点击弹菜单（移除可用/添加禁用）
   → 点移除 → 标签 dirty → 保存 → 文件字节头无 EF BB BF → 状态栏回落「UTF-8」。
8. 反向：无 BOM 文件加 BOM → 保存 → 字节头有 EF BB BF。
9. GBK 文件菜单双禁用；大文件标签双禁用。
10. 会话恢复往返后 bom 标志仍在（保存不漂移）。

验证命令：`cargo test --bin crabpad --offline` 全绿 + `cd ui && npm test` 全绿 + 冒烟脚本全绿；
release 构建 + 手动冒烟。

## 8. 边界与不做的事

- 不做编码转换（Notepad++ 全量对齐的 GBK↔UTF-8 等）——YAGNI，无诉求。
- 大文件整文件去 BOM 不做（涉及全文件重写与切片账目，留后续单列）。
- BOM 变更不进 Monaco undo 栈（非文本内容，IDEA 同语义）。
- `--shot` 截图回归模式无交互，不受影响。

## 9. 提交注意

- `src/host.rs` 现存用户在途改动（大文件查找进度按字节比例+时间闸，未提交）——本功能不触碰
  `search_file`/`SearchEvent` 相关 hunks；提交时 `git add -p` 只挑 BOM 相关 hunks，
  不混入在途工作。
- `docs` 在 .gitignore 内，本规格提交需 `git add -f`（沿 P7-M6 先例）。
- 提交信息按原子事件命名（如 `feat: 状态栏 BOM 可见可控 + fix: 打开无 BOM 的 UTF-8 保存被塞 BOM`）。
