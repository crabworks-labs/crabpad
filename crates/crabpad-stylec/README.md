# crabpad-stylec

共享 CSS 解析器和原生规则表编码器。独立 CLI 与 CrabPad 的 `tools::styles` 复用 `css.rs` / `table.rs`，不引用产品源码。

```text
cargo test --offline --release -p crabpad-stylec
cargo run --offline --release -p crabpad-stylec -- <input.css> <output.tbl>
```

独立 CLI 当前拒绝条件规则、keyframes 与 `!important`，而不是将无法消费的声明静默当成功。支持范围以 `compile` 的错误和组件能力矩阵为准，不承诺完整 CSS 标准。

`publish = false`；没有由代理选择许可证或公开发布。脱仓测试入口为仓库 `tools/tests/runtime-source-package.test.cjs`，同一测试将两个共享源码包移到全新 workspace 后实际编译和测试。
