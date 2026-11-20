# 构建与发布 — 设计

## 构建链（tools/build-all.ps1）

⓪ 清空 target（cargo clean + 目录归零，删不干净即抛错）→ bundle（build-ui.cjs 五档）→
规则表（styles）→ release 编译 → 闸门（verify.cjs）→ 组包（package-app.ps1）。
红了别组包——30+ MB 红产物会以上一代目录包形态活到下一轮骗目检。

- 改动顺序固定：UI 源 → 重打 bundle → 重编规则表 → cargo → 闸门；bundle 与 .tbl 都是构建产物。
- 只有 `--release` 能用（debug 在 rquickjs-sys cc-rs 步骤挂）。
- target 清理工具：`node tools/clean-target.cjs`（保留 release 与 bundles，清其余测试/证据/临时目录；
  `--all` 全清）。**target 只保留最新编译产物与 bundles，测试证据不留在 target**。

## 五档 bundle

根 `crabpad.js`（缺省整壳）→ `target/bundles/app-full-bundle.cjs`；开发/中间态入口
`ui/native/entries/{vline,ui,app,chrome}.js`；产物一律落 `target/bundles/` 不入库。
未重打时宿主按「bundle 缺失」可读 fatal。重打后必须重写 assets.manifest.json。

## 打包（tools/package-app.ps1）

- 交付形态：exe + 同目录外置资产（bundle/lang/fonts/asr + `assets.manifest.json`）。
- 硬闸：随包 CJK 字体（prepare-fonts 哈希校验后无条件拷贝，缺资产即中止）、16 语言插件树、
  ASR 资产白名单。**「缺了就跳过」= 随机项，「缺了就 throw」才是闸**（第十二批断供血训）。
- exe 启动时（建窗前）校验 bundle 与清单 sha256，不符一次性弹窗拒绝加载。
- 安装包：Inno Setup 6（`tools/build-installer-vline.ps1` + crabpad-vline.iss，与老版 AppId 独立）。
- 数据根：便携 `Data\portable.marker`；安装版独立数据根。可选双层代码签名（CRABPAD_SIGNTOOL_CMD）。

## 闸门（node tools/verify.cjs，18 项）

5 装载预检（真 QuickJS + VlineHost）+ 4 覆盖率/台账对账 + 口径锁（check-coverage-tools.py）+
闸门自测（node --test tools/tests）+ 三套 --shot* + 2 条 ASR 探针 + webref 跨引擎保真 +
layout CSS 布局数学。逐条打印退出码/verdict，任一红即 exit 1。

- 每步留底：`target/verify/logs/<序号>-<闸门名>.txt` + `target/verify/verdict.txt`。
- **收口归档**：`crabpad-tools.exe archive-evidence <批次标签>` 把整棵 target/verify + 打包对账
  搬到 **`.tmp/test-evidence/<批次标签>/`**（Git 忽略；docs/ 不再存证据）并自列 checksums.txt。
  四条 fail-closed：缺结论表 / 日志数≠闸门行数 / 打包三件套不齐 / 批次目录已存在且非空——全在写入前拒绝。
- 闸门诚实性四条：降级态自曝 / 静态锁配行为探针 / 同族缺陷一起收 / 三种失败原因互斥。

## 诚实性判据（判据层规则）

FAIL 自带归因（子判据+真值+期望）；「只打印不进 failures」的段落不得改终态；
终态行不写死条数；缺件照记 FAIL；工具能力边界写在它自己的输出/头注释里。
