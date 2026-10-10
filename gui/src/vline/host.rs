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
    /// bundle_path：esbuild 产物（CJS）。加载后立即 mount（entry 缺省组件）。
    pub fn new(bundle_path: &Path) -> Self {
        Self::new_with(bundle_path, None, None)
    }

    /// 只 eval bundle 不装载（overlay 入口的装载原语）
    fn new_no_mount(bundle_path: &Path) -> Self {
        let bundle =
            std::fs::read_to_string(bundle_path).expect("vline bundle 缺失（先跑 esbuild 打包）");
        let rt = Runtime::new().expect("QuickJS runtime");
        rt.set_max_stack_size(32 * 1024 * 1024);
        rt.set_memory_limit(256 * 1024 * 1024);
        let ctx = Context::full(&rt).expect("QuickJS context");
        ctx.with(|ctx| {
            ctx.eval::<(), _>("var module = { exports: {} }; var exports = module.exports;")
                .expect("cjs shim");
            if let Err(e) = ctx.eval::<(), _>(bundle.as_bytes().to_vec()) {
                let msg = if let rquickjs::Error::Exception = &e {
                    let v = ctx.catch();
                    let ty = v.type_of();
                    let mut detail = String::new();
                    if let Some(o) = v.as_object() {
                        let name: String = o.get("name").unwrap_or_default();
                        let message: String = o.get("message").unwrap_or_default();
                        detail = format!("{name}: {message}");
                    }
                    if detail.is_empty() {
                        detail = v
                            .as_string()
                            .and_then(|s| s.to_string().ok())
                            .unwrap_or_else(|| "(no string cast)".into());
                    }
                    format!("[{}] {}", format!("{ty:?}"), detail)
                } else {
                    format!("{e:?}")
                };
                panic!("eval vline bundle: {msg}");
            }
        });
        Self { rt, ctx }
    }

    /// 指定组件名装载（VLINE.mount(name, propsJson)；None = 缺省组件）。
    /// 组件适配工装：Rust 每个场景用独立 VlineApp（独立 QuickJS runtime），
    /// 组件名与 entry 的 COMPONENTS 注册表镜像，未知组件在 JS 侧抛错；
    /// props_json 为透传 props 对象（空串/None = 无 props）。
    pub fn new_with(bundle_path: &Path, component: Option<&str>, props_json: Option<&str>) -> Self {
        let bundle =
            std::fs::read_to_string(bundle_path).expect("vline bundle 缺失（先跑 esbuild 打包）");
        let rt = Runtime::new().expect("QuickJS runtime");
        // 血训：默认栈 1MB/内存 32MB 对 150KB+ 的 minified bundle 不够（eval 抛
        // 空 Exception），实测 58KB 可过但 155KB 不行——放量到 32MB 栈 + 256MB 内存。
        rt.set_max_stack_size(32 * 1024 * 1024);
        rt.set_memory_limit(256 * 1024 * 1024);
        let ctx = Context::full(&rt).expect("QuickJS context");

        ctx.with(|ctx| {
            ctx.eval::<(), _>("var module = { exports: {} }; var exports = module.exports;")
                .expect("cjs shim");
            // eval 异常显式处理（rquickjs::Error::Exception 的 Display 恒为
            // "Exception"——须 catch 捉逃逸值 toString 才能定位根因）
            let eval_result = ctx.eval::<(), _>(bundle.as_bytes().to_vec());
            if let Err(e) = &eval_result {
                let msg = if let rquickjs::Error::Exception = &e {
                    let v = ctx.catch();
                    // 逃逸值多为 Error 对象（as_string 拿不到）——逐层取
                    // typeof / name / message / 最后 JS 强制 String(v)
                    let ty = v.type_of();
                    let mut detail = String::new();
                    if let Some(o) = v.as_object() {
                        let name: String = o.get("name").unwrap_or_default();
                        let message: String = o.get("message").unwrap_or_default();
                        detail = format!("{name}: {message}");
                    }
                    if detail.is_empty() {
                        detail = v
                            .as_string()
                            .and_then(|s| s.to_string().ok())
                            .unwrap_or_else(|| "(no string cast)".into());
                    }
                    format!("[{}] {}", format!("{ty:?}"), detail)
                } else {
                    format!("{e:?}")
                };
                panic!("eval vline bundle: {msg}");
            }
            // mount 首帧（同步 patch，ops 入队列等待 take；返回值 join 串丢弃，
            // 首帧 ops 统一经 take() 消费）
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline.get("mount").expect("mount");
            // 组件名 + props JSON 两参透传（props 为空串时 JS 侧解析为 {}）
            let props = props_json.unwrap_or("").to_string();
            let ret = match component {
                Some(name) => f.call::<(String, String), String>((name.to_string(), props)),
                None => f.call::<(String, String), String>(("".to_string(), props)),
            };
            let _: String = ret.expect("mount 调用");
        });
        // mount 可能排了微任务（首帧一般同步），泵空
        let _ = drain_jobs(&rt);

        Self { rt, ctx }
    }

    /// overlay 装载（App 骨架批次）：eval bundle 后调 VLINE[js_fn](component, props)。
    /// 与 new_with 的差异仅在入口函数名——chrome 常驻走 mount，菜单下拉/对话框
    /// 走 mountOverlay（每层独立 VlineApp = 独立 QuickJS runtime，隔离语义同
    /// --shot-ui 场景表）。
    pub fn new_overlay_entry(
        bundle_path: &Path,
        js_fn: &str,
        component: &str,
        props_json: &str,
    ) -> Self {
        let host = Self::new_no_mount(bundle_path);
        host.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline.get(js_fn).unwrap_or_else(|_| panic!("VLINE.{js_fn} 缺失"));
            let ret = f.call::<(String, String), String>((component.to_string(), props_json.to_string()));
            if let Err(e) = ret {
                let msg = if let rquickjs::Error::Exception = &e {
                    let v = ctx.catch();
                    v.as_string().and_then(|s| s.to_string().ok()).unwrap_or_else(|| format!("{:?}", v.type_of()))
                } else {
                    format!("{e:?}")
                };
                panic!("VLINE.{js_fn} 调用失败: {msg}");
            }
        });
        let _ = drain_jobs(&host.rt);
        host
    }

    /// 带返回值的动作调用（drainActs 等 JS → 宿主数据通道）：调用 + 泵微任务，
    /// 返回 JS String（血训：JS 返回 String 时 Rust 须按 String 接收，否则 FromJs panic）。
    pub fn call_str_ret(&self, name: &str, arg: &str) -> String {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline.get(name).unwrap_or_else(|_| panic!("VLINE.{name} 缺失"));
            match f.call::<(String,), String>((arg.to_string(),)) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("vline: {name} 调用失败: {e:?}");
                    String::new()
                }
            }
        })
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

    /// 泛化无参动作调用（组件适配面：openConfirm 等 entry 暴露的 void 方法）——
    /// 与 tap 相同节奏：JS 调用（with 外）+ 微任务泵 + 调用方随后 take/sync。
    pub fn call_void(&self, name: &str) {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline
                .get(name)
                .unwrap_or_else(|_| panic!("VLINE.{name} 缺失（ui-entry.js 未暴露）"));
            f.call::<(), rquickjs::Undefined>(()).expect("VLINE 调用");
        });
        let _ = drain_jobs(&self.rt);
    }

    /// 泛化带参动作调用（setProps(json) 等）——与 call_void 同节奏：
    /// JS 调用（with 外）+ 微任务泵 + 调用方随后 take/sync。
    pub fn call_str(&self, name: &str, arg: &str) {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline
                .get(name)
                .unwrap_or_else(|_| panic!("VLINE.{name} 缺失（ui-entry.js 未暴露）"));
            f.call::<(String,), rquickjs::Undefined>((arg.to_string(),))
                .expect("VLINE 调用");
        });
        let _ = drain_jobs(&self.rt);
    }

    /// 渲染期状态诊断（errorHandler/warnHandler 捕获串 + 组件状态 JSON）——
    /// QuickJS 无 stderr 观感，冒烟断言经此通道对账。
    pub fn diag(&self) -> String {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline.get("diag").expect("diag");
            f.call::<(), String>(()).expect("diag 调用")
        })
    }

    /// 卸载（清理 Vue app；控件层不消费 remove ops 之外的状态）。
    /// 注意 unmount 的 JS 返回值是 ops 串（VLINE.unmount 返回 take 内容），
    /// 按 String 接收——若按 Undefined 强制转换会 FromJs 报错（实证）。
    pub fn unmount(&self) {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline.get("unmount").expect("unmount");
            let _: String = f.call::<(), String>(()).expect("unmount 调用");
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
