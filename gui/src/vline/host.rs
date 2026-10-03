//! rquickjs 桥（V 线控件宿主）：加载 Vue bundle → mount → 事件 tap → 泵微任务 → take ops。
//!
//! rquickjs 借用约束（spike 血训）：ctx.with 闭包存活期 runtime 处于「活动」状态，
//! 闭包内调 rt.execute_pending_job() 会 RefCell 重入 panic——因此所有「JS 调用」
//! 与「微任务泵」必须交替放在 with 外部，只有返回值取值进 with。

use std::path::Path;

use rquickjs::{Context, Function, Object, Runtime};

/// QuickJS 运行时：加载 bundle、挂载根组件、事件回流、取 ops 增量。
pub struct VlineHost {
    pub rt: Runtime,
    pub ctx: Context,
}

impl VlineHost {
    /// bundle_path：esbuild 产物（CJS）。加载后立即 mount。
    pub fn new(bundle_path: &Path) -> Self {
        let bundle =
            std::fs::read_to_string(bundle_path).expect("vline bundle 缺失（先跑 esbuild 打包）");
        let rt = Runtime::new().expect("QuickJS runtime");
        rt.set_max_stack_size(8 * 1024 * 1024);
        let ctx = Context::full(&rt).expect("QuickJS context");

        ctx.with(|ctx| {
            ctx.eval::<(), _>("var module = { exports: {} }; var exports = module.exports;")
                .expect("cjs shim");
            ctx.eval::<(), _>(bundle.as_bytes().to_vec()).expect("eval vline bundle");
            // mount 首帧（同步 patch，ops 入队列等待 take；返回值 join 串丢弃，
            // 首帧 ops 统一经 take() 消费）
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline.get("mount").expect("mount");
            let _: String = f.call::<(), String>(()).expect("mount 调用");
        });
        // mount 可能排了微任务（首帧一般同步），泵空
        let _ = drain_jobs(&rt);

        Self { rt, ctx }
    }

    /// 泵空 QuickJS 微任务队列（Vue 调度器 flushJobs 载体），返回执行的任务数
    pub fn drain_jobs(&self) -> usize {
        drain_jobs(&self.rt)
    }

    /// 取 ops 增量（VLINE.take() → 结构化 ops 串）
    pub fn take(&self) -> String {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline.get("take").expect("take");
            f.call::<(), String>(()).expect("take 调用")
        })
    }

    /// 事件回流：命中节点 id → VLINE.tap(id) → 触发 Vue 事件 → 微任务排队
    pub fn tap(&self, id: u32) {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline.get("tap").expect("tap");
            // JS 侧返回触发的 handler 数（诊断用，这里丢弃）
            let _: i32 = f.call::<(u32,), i32>((id,)).expect("tap 调用");
        });
        // tap 触发的响应式更新在微任务里 flush
        let _ = drain_jobs(&self.rt);
    }

    /// 卸载（清理 Vue app；控件层不消费 remove ops 之外的状态）
    pub fn unmount(&self) {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline.get("unmount").expect("unmount");
            f.call::<(), rquickjs::Undefined>(()).expect("unmount 调用");
        });
        let _ = drain_jobs(&self.rt);
    }
}

fn drain_jobs(rt: &Runtime) -> usize {
    let mut n = 0usize;
    while rt.execute_pending_job().expect("微任务执行异常") {
        n += 1;
    }
    n
}
