# crabpad-stylec

共享 CSS 解析与原生规则表编码器。独立 CLI 和 `backend/crates/crabpad-tools/src/styles.rs` 复用本 crate 的 css/table/media 实现，不引用产品源码。

```text
cargo test --offline --locked --release -p crabpad-stylec
cargo run --offline --locked --release -p crabpad-stylec -- <input.css> <output.tbl>
```

`compile_named` 给出来源位置诊断，拒绝不支持的选择器/at-rule 和无有效规则的非空输入。支持现有有界 media、keyframes 与优先级表编码，不宣称完整 CSS 标准；实际边界以编译器错误和组件能力矩阵为准。

publish=false；代理不替权利人选择许可证或公开发布。`packages/crabpad-sdk/tests/runtime/runtime-source-package.test.cjs` 将 assets/runtime/stylec 三个源码包搬到全新工作区后实际编译和执行全部 targets，不以原仓 wrapper 代替独立实现。
