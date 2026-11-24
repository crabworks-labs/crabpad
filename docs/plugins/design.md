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
| `contributes.previewers[]` | language 或 `.ext` 匹配 |
| `contributes.themes[]` | id/label/path（主题色板 JSON） |

校验规则（`backend/crates/crabpad-plugins/src/registry.rs`）：id/name/version/engines 存在且类型正确；所有路径引用相对、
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

- `backend/crates/crabpad-plugins/src/registry.rs`：`PluginRegistry::load_at` / `list_payload` /
  `lang_for_ext` / `monarch_json_for_ext` / `read_asset`（`app.local/plugins/<id>/<rel>` canonicalize 前缀校验，8MB 上限）。
- `policy.rs` 持有插件 ID、系统插件集合与卸载策略；store 只持久化 enabled 映射，不反向参与注册表策略。
- `backend/crates/crabpad-host/src/appshell/resources.rs` 注入系统/用户根与 enabled 查询。独立插件 crate 不依赖产品数据根、UI 或渲染器；真实随包插件测试在 `backend/tests/plugins.rs`。
- 桥命令：`pluginList` / `pluginSetEnabled`（写 `plugins.enabled` 子树，宿主持有写权）/
  `pluginUninstall`（校验 id + 拒绝系统内置插件 + remove_dir_all）。
- 资产注入：`VlineHost::install_asset_reader` → `__crabpadPluginAsset`；
  `<script>` 必须间接 eval；桩必须调用时再取全局（模块求值期缓存引用拿不到）。
