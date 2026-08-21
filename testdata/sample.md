# 🦀 CrabPad 用户手册（示例文档，验证 Markdown 高亮）

## 简介

CrabPad 是一个 **Rust 原生** 轻量文本编辑器：

- 非浏览器套壳，GPU 原生窗口
- 低内存、秒启动、老电脑可用
- 支持 `纯文本` / `Markdown` / `JSON` / `Log` 四种格式

## 快捷键

| 快捷键 | 功能 |
| ------ | ---- |
| `Ctrl+O` | 打开文件 |
| `Ctrl+S` | 保存 |
| `Ctrl+Z` | 撤销 |
| `Ctrl+F` | 格式化代码（JSON 标签页） |
| `Ctrl+Shift+F` | 查找（Log 视图） |

## 代码示例

```rust
fn main() {
    println!("Hello, CrabPad!");
}
```

> 引用块：大文件 log 使用内存映射 + 虚拟化渲染，**GB 级秒开**。

- 列表项一
- 列表项二
  1. 子项
  2. 子项

[GitHub](https://github.com) — [crates.io](https://crates.io)
