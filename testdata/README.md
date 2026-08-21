# 🦀 CrabPad 示例文件

## 1. Markdown 示例
用于验证 Markdown 语法高亮与编辑。

## 2. JSON 示例（故意留一个语法错误演示实时校验）

```json
{
  "name": "crabpad",
  "version": "0.1.0",
  "features": ["native-ui", "fast", "light"],
  "platforms": { "windows": true, "linux": false },
  "ratio": 0.618,
  "big": 12345678901234567890,
  "nested": { "a": [1, 2, 3], "b": null, "c": true }
}
```

> 打开后把某处冒号删掉，状态栏会立即提示 JSON 语法错误（含行列）。

## 3. Log 示例
`sample.log` 为 20000 行生成的日志，用于体验大文件虚拟化滚动与查找（Ctrl+F）。
