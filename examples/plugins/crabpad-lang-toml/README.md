# crabpad-lang-toml（CrabPad 示例插件）

TOML 语言包：扩展名识别（.toml/.tml）、Monarch 高亮、文件图标、格式化命令声明。

## 安装

把本目录（crabpad-lang-toml 整个文件夹）复制到：

- 安装版：`%APPDATA%\CrabPad\plugins\`
- 便携版：`<exe 目录>\Data\plugins\`

重启 CrabPad 后生效。设置 → 插件 可查看/启用/禁用/卸载。

## 结构

- `plugin.json` 清单（contributes 声明全部贡献）
- `lang/toml.monarch.json` Monarch 语法（{conf, language} 形状）
- `main.js` 动态入口（crabpad-lang-toml.format 命令回调）

## 接口参考

设计规格：`docs/superpowers/specs/2026-09-04-crabpad-plugin-system-design.md`