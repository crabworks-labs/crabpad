//! V 线 spike：rquickjs（QuickJS 引擎）里跑 Vue 3 runtime-core + createRenderer。
//!
//! 验证目标（E5 议题 2.3 V 线的唯一技术悬崖）：
//!   1. QuickJS 能加载 production Vue runtime bundle（Proxy/ES2020 特性面）
//!   2. Proxy 响应式 + computed + watch 在 QuickJS 正常工作
//!   3. Vue 调度器（Promise 微任务）能被 rquickjs 的 execute_pending_job 驱动
//!   4. createRenderer 自定义渲染器 patch 序列正确（nodeOps 调用符合预期）
//!
//! 断言对象 = mock renderer 的操作序列（JS 侧记录，Rust 侧子串断言）。
//! 退出码 0 = 全部通过。
//!
//! rquickjs 借用约束：ctx.with 闭包存活期 runtime 处于「活动」状态，闭包内再调
//! rt.execute_pending_job() 会 RefCell 重入 panic——因此每步「JS 调用」与
//! 「微任务泵」交替放在 with 外部，只有 take 的取值进 with。

use rquickjs::{Context, Function, Object, Runtime};

fn main() {
    let bundle = std::fs::read_to_string("bundle.js").expect("bundle.js 缺失（先跑 esbuild 打包）");
    let rt = Runtime::new().expect("QuickJS runtime");
    rt.set_max_stack_size(8 * 1024 * 1024);
    let ctx = Context::full(&rt).expect("QuickJS context");

    let mut failures: Vec<String> = Vec::new();
    let mut checks = 0usize;

    // ---- 1. 加载 bundle + mount 首帧（同步 patch）----
    let first = ctx.with(|ctx| {
        ctx.eval::<(), _>("var module = { exports: {} }; var exports = module.exports;")
            .expect("cjs shim");
        ctx.eval::<(), _>(bundle).expect("eval vue bundle");
        let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
        let f: Function = vline.get("mount").expect("mount");
        f.call::<(), String>(()).expect("mount 调用")
    });
    for (needle, desc) in [
        ("createElement,button", "建 button 元素"),
        ("patchProp,button,onClick,(", "onClick 落到元素 props"),
        ("setElementText,button,0/0", "首帧文本 0/0（computed 初值）"),
        ("insert,button,ROOT", "button 插入容器"),
    ] {
        checks += 1;
        if !first.contains(needle) {
            failures.push(format!("首帧缺[{desc}]：{needle}"));
        }
    }
    println!("首帧 ops: {first}");

    // ---- 2. 点击一次（count++ → 微任务 flush → re-render）----
    ctx.with(|ctx| {
        let vline: Object = ctx.globals().get("VLINE").unwrap();
        let f: Function = vline.get("click").unwrap();
        f.call::<(), rquickjs::Undefined>(()).expect("click 调用");
    });
    let jobs = drain_jobs(&rt);
    let second = take(&ctx);
    checks += 1;
    if jobs == 0 {
        failures.push("点击后无微任务执行——Vue 调度器未被驱动（致命）".into());
    }
    for (needle, desc) in [
        ("setElementText,button,1/2", "更新后文本 1/2（computed 生效）"),
        ("watch,1", "watch 回调触发"),
        ("emitted,1", "emit('changed') 到达父组件"),
    ] {
        checks += 1;
        if !second.contains(needle) {
            failures.push(format!("点击后缺[{desc}]：{needle}"));
        }
    }
    println!("点击后 ops（微任务 {jobs} 个）: {second}");

    // ---- 3. 连点三次（调度合并 + 增量更新）----
    for _ in 0..3 {
        ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").unwrap();
            let f: Function = vline.get("click").unwrap();
            f.call::<(), rquickjs::Undefined>(()).expect("click 调用");
        });
        drain_jobs(&rt);
    }
    let fourth = take(&ctx);
    checks += 1;
    if !fourth.contains("setElementText,button,4/8") {
        failures.push(format!("连点后缺[文本 4/8]：{fourth}"));
    }
    println!("连点后 ops: {fourth}");

    // ---- 4. 卸载 ----
    ctx.with(|ctx| {
        let vline: Object = ctx.globals().get("VLINE").unwrap();
        let f: Function = vline.get("unmount").unwrap();
        f.call::<(), rquickjs::Undefined>(()).expect("unmount 调用");
    });
    drain_jobs(&rt);
    let last = take(&ctx);
    checks += 1;
    if !last.contains("remove,button") {
        failures.push(format!("卸载缺[remove button]：{last}"));
    }
    println!("卸载 ops: {last}");

    if failures.is_empty() {
        println!("\nvline-spike: 全部 {checks} 项断言 PASS —— Vue 3 在 QuickJS 里完整工作");
    } else {
        println!(
            "\nvline-spike: {}/{} 通过，FAIL：",
            checks - failures.len(),
            checks
        );
        for f in &failures {
            println!("  - {f}");
        }
        std::process::exit(1);
    }
}

/// 泵空 QuickJS 微任务队列（Vue 调度器的 flushJobs 载体），返回执行的任务数
fn drain_jobs(rt: &Runtime) -> usize {
    let mut n = 0usize;
    while rt.execute_pending_job().expect("微任务执行异常") {
        n += 1;
    }
    n
}

/// 取 ops 增量（VLINE.take()）
fn take(ctx: &Context) -> String {
    ctx.with(|ctx| {
        let vline: Object = ctx.globals().get("VLINE").unwrap();
        let f: Function = vline.get("take").unwrap();
        f.call::<(), String>(()).expect("take 调用")
    })
}
