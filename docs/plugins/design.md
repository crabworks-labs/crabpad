# 插件体系 — 设计

## 形态与边界

- 插件 = 文件夹 + `plugin.json` 清单（必需）+ 可选 `main.js`（UMD 全局脚本，`CrabPadPlugin.activate(ctx)`）。
- 安装：系统插件树（打包 `exe\plugins\`，真源 `ui/public/plugins/<id>/`）+ 用户 `<data_root>\plugins\`。
- 非目标：插件市场/网络分发、权限系统（完全信任模型）、热卸载（启用/禁用重启生效）、原生 dll 插件。

## plugin.json 清单规范

| 字段 | 语义 |
|---|---|
| `id` | `^[a-z0-9][a-z0-9-]*$`，与目录名一致 |
| `engines.crabpad` | 语义化版本范围（`^x.y` / `>=x.y`） |
| `contributes.languages[]` | extensions（带点小写集合）、monarch 路径、aliases、formatCommand |
| `contributes.fileIcons[]` | extension → glyph（内置名或 `file:<name>.svg`）+ color |
| `contributes.commands[]` | id/title/menu(format/edit/view/context)/key；formatCommand 必须指向已声明命令 |
| `contributes.previewers[]` | language 或 `.ext` 匹配；`.log*` 为未压缩日志及轮转切片的专属匹配器 |
| `contributes.themes[]` | id/label/path（主题色板 JSON） |

校验规则（`crates/crabpad-plugins/src/registry.rs`）：id/name/version/engines 存在且类型正确；所有路径引用相对、
无 `..`、归一化后仍在插件目录内；清单内路径一律拒绝逃逸；重复/超长字段钳制或拒绝。

## 代码接口（PluginContext）

`ctx.plugin`（id/rootUrl）、`ctx.languages.registerMonarch`、`ctx.commands.register/execute`、
`ctx.documents`（active/getSelection/replaceSelection/setText/openFile）、`ctx.preview.register`、
`ctx.ui.statusBarItem`、`ctx.theme.applyTokenColors`、`ctx.host.send`（桥透传）、`ctx.log`。

约束：activate 抛异常 → 动态贡献失效、静态贡献保留（静态合并在代码执行之前完成）、面板标红；
命令 handler 异常/超时 5s → toast 不崩溃；插件不得直接触碰 Monaco 全局与 Vue app 实例。

## 贡献合并与冲突语义

- 各消费点 = 「内置 + 注册表」两段查询（langIdFromPath / Monarch 注册 / FileIcon / 菜单 /
  快捷键 / 预览器 / 主题 / 状态栏）。
- 语言 id 冲突：内置优先；插件间按 id 字典序先注册者胜，后者告警。
- 装载顺序：id 字典序；首个文档打开前完成（语言注册必须先于建模）。

## 独立服务与宿主接线

- `crates/crabpad-plugins/src/registry.rs`：`PluginRegistry::load_at` / `list_payload` /
  `lang_for_ext` / `monarch_json_for_ext` / `read_asset`（`app.local/plugins/<id>/<rel>` canonicalize 前缀校验，8MB 上限）。
- `policy.rs` 持有插件 ID、系统插件集合与卸载策略；store 只持久化 enabled 映射，不反向参与注册表策略。
- `crates/crabpad-app/src/appshell/resources.rs` 注入系统/用户根与 enabled 查询。独立插件 crate 不依赖产品数据根、UI 或渲染器；真实随包插件测试在 `tests/plugins.rs`。
- 桥命令：`pluginList` / `pluginSetEnabled`（写 `plugins.enabled` 子树，宿主持有写权）/
  `pluginUninstall`（校验 id + 拒绝系统内置插件 + remove_dir_all）。
- 资产注入：`VlineHost::install_asset_reader` → `__crabpadPluginAsset`；
  `<script>` 必须间接 eval；桩必须调用时再取全局（模块求值期缓存引用拿不到）。

## 日志专属视图（2026-12-07）

- `crabpad-lang-log` 通过 `ctx.preview.register('.log*', render, { kind: 'log' })` 登记独立视图；省略第三参数的既有插件仍走 HTML 预览。日志视图由 `ui/src/components/LogViewer.vue` 展示，不把日志正文送进 `v-html`。
- 日志组按选择顺序虚拟拼接，不产生合并文件；每行携带来源路径、原文件行号及虚拟全局行号。来源可重排，也可按文件名或文件修改时间排序；这不是按日志事件时间合并。
- `crates/crabpad-workspace/src/logs.rs` 的 `LogBook` 负责文件 IO、每 256 行一个字节偏移的稀疏索引、分窗及联合检索。Windows 文件身份由 host `appio::open_log_file` 注入。追加只重扫新增字节，未换行末行回退重扫；替换或截断重建索引。
- 跟踪按各来源的 `version`/`totalLines` 快照取变化，不只盯逻辑最后一个文件。`resetPaths` 表示旧来源内容必须作废，包括轮转为空的情况；无新增数据不能清空其他来源的已显示内容。
- 跨窗口翻页以当前可见行的 `anchor.path`/`anchor.line` 和屏内同口径的 `anchor.offset` 请求，Rust 按最新索引返回 `anchorLine`。前序来源增长不会使旧全局行号错指其他来源；新帧几何反馈后定位，并在手动操作、新请求或卸载时取消旧定位回调。到头/到底及翻页清除旧命中焦点，文件边界重复翻页不跳回窗口开头。
- 轮转发现始终以当前打开的日志为种子，不受来源列表重排影响；已选择的其他目录来源按并集保留。手选及自动发现均拒绝压缩日志正文。
- `LogViewer.vue` 的样式走 SDK `crabpad-stylec --compile-ui` 生成的编译期规则表 `author.tbl`（`crates/crabpad-app/build.rs` 编译期现编进 `OUT_DIR`，仓库不签入副本），CSS 修改后重编 Rust 即生效；原生 bundle 不自行装载 SFC 样式。文本行的 Vue ref 用于取宿主反馈的几何，不依赖假 DOM 选择器或 JS 自算布局。
- 复用 `readLines`、`searchInFiles`、`fileOpen` 的可选 `log` 参数，以及 `searchCancel` 的 `scope: 'logs'`。回包仍是 `linesRead`/`searchInFilesResult`，以 `viewId` 和 `requestId` 隔离；普通编辑器及普通跨文件查找忽略日志标记。没有新增或改名桥命令。
- 读取和检索在宿主后台执行，UI 只管理选择、窗口、焦点和跟踪状态。来源上限 128，服务单窗最多 2000 行，UI 常驻窗口 500 行，单窗文本预算 1 MiB，搜索最多 10000 个命中行。超长行截断及来源失败必须可见，不能把不完整结果当作完整清单。
- 日志浏览独占编辑区但保留原编辑器实例/快照。浏览期间阻止隐藏编辑器输入、修改、保存及另存为；自动保存排除当前日志组，会话快照仍保留。退出后回到原编辑路径，普通大文件的分窗/区域编辑机制不变。
- 日志正文共用编辑器的自动换行设置：关闭时由 `max-content` 轨道和宿主双轴滚动反馈得出长行范围，开启时由同一套字体度量完成软折行，溢出的长词按字形断行。视口首个可见逻辑行负责当前行标记，文件来源名按需显示。
- 产品宿主以呈现帧的正文几何进行跨行选区，复制只取该窗口的正文；加载内容换代即撤销旧选区。查找框的剪贴板操作只改变搜索条件，正文不能粘贴。
- 本批覆盖本地、已下载或已挂载的日志。压缩日志需先解压；不实现 SSH/HTTP 采集、凭据管理或完整 `tail`/`less` 命令选项。
