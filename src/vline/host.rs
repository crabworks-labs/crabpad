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
    /// A.17：内核桥句柄（宿主经它把 `EditorSurface` 的 rope 登记进来 → 单一文本权威）
    kb: std::rc::Rc<std::cell::RefCell<crate::edit::KernelBridge>>,
}

impl VlineHost {
    /// bundle_path：esbuild 产物（CJS）。加载后立即 mount（entry 缺省组件）。
    pub fn new(bundle_path: &Path) -> Self {
        Self::new_with(bundle_path, None, None)
    }

    /// 只 eval bundle 不装载（overlay 入口的装载原语）。
    ///
    /// 也是 `crabpad-tools check-bridge` 的入口：桥通道预检验的是 host-shims 在
    /// **eval 期**装好的 `chrome.webview` 收发语义，与「组件挂没挂」无关，
    /// 故这里不 mount（照抄原 `.cjs` 的口径：eval 即测）。
    pub fn new_no_mount(bundle_path: &Path) -> Self {
        let bundle =
            std::fs::read_to_string(bundle_path).expect("vline bundle 缺失（先跑 esbuild 打包）");
        let rt = Runtime::new().expect("QuickJS runtime");
        rt.set_max_stack_size(32 * 1024 * 1024);
        rt.set_memory_limit(256 * 1024 * 1024);
        let ctx = Context::full(&rt).expect("QuickJS context");
        let kb = ctx.with(|ctx| {
            ctx.eval::<(), _>("var module = { exports: {} }; var exports = module.exports;")
                .expect("cjs shim");
            // R1-E：装载前注入内核桥（editor-shim 的 __kb 优先取它；缺失则退化内存桩）
            let kb = install_kernel_bridge(&ctx);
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
            kb
        });
        Self { rt, ctx, kb }
    }

    /// 指定组件名装载（VLINE.mount(name, propsJson)；None = 缺省组件）。
    /// 组件适配工装：Rust 每个场景用独立 VlineApp（独立 QuickJS runtime），
    /// 组件名与 entry 的 COMPONENTS 注册表镜像，未知组件在 JS 侧抛错；
    /// props_json 为透传 props 对象（空串/None = 无 props）。
    pub fn new_with(bundle_path: &Path, component: Option<&str>, props_json: Option<&str>) -> Self {
        Self::load_mount(bundle_path, component, props_json, true)
    }

    /// **不注入 `__kb`** 的装载（第十五批 D：`crabpad-tools check-kernel` 用）。
    ///
    /// editor-shim 的 `var kb = G.__kb || null` 因此走纯 JS 内存模型分支（退化路径）。
    /// 产品链路恒有 `__kb`（装载前注入），这条分支只在「宿主内核不可用」时出现；
    /// 过去它只有一个 Node 副本在跑（`check-kernel.cjs`），搬到真实 QuickJS 才能
    /// 证明退化路径在真引擎下也不崩。
    pub fn new_degraded(bundle_path: &Path, component: Option<&str>, props_json: Option<&str>) -> Self {
        Self::load_mount(bundle_path, component, props_json, false)
    }

    fn load_mount(
        bundle_path: &Path,
        component: Option<&str>,
        props_json: Option<&str>,
        with_kernel: bool,
    ) -> Self {
        let bundle =
            std::fs::read_to_string(bundle_path).expect("vline bundle 缺失（先跑 esbuild 打包）");
        let rt = Runtime::new().expect("QuickJS runtime");
        // 血训：默认栈 1MB/内存 32MB 对 150KB+ 的 minified bundle 不够（eval 抛
        // 空 Exception），实测 58KB 可过但 155KB 不行——放量到 32MB 栈 + 256MB 内存。
        rt.set_max_stack_size(32 * 1024 * 1024);
        rt.set_memory_limit(256 * 1024 * 1024);
        let ctx = Context::full(&rt).expect("QuickJS context");

        let kb = ctx.with(|ctx| {
            ctx.eval::<(), _>("var module = { exports: {} }; var exports = module.exports;")
                .expect("cjs shim");
            // R1-E：与 new_no_mount 同口径——装载前注入内核桥，否则 editor-shim
            // 读不到 __kb（退化为 JS 内存表，文本就不在 Rust rope 了）。
            // `with_kernel=false` 是 check-kernel 退化路径档：句柄照样建，但**不挂到
            // JS 全局**，shim 取 `G.__kb || null` 即落进内存表分支。
            let kb = if with_kernel {
                install_kernel_bridge(&ctx)
            } else {
                std::rc::Rc::new(std::cell::RefCell::new(crate::edit::KernelBridge::new()))
            };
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
            kb
        });
        // mount 可能排了微任务（首帧一般同步），泵空
        let _ = drain_jobs(&rt);

        Self { rt, ctx, kb }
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
    ///
    /// **泵微任务是必需的**（R2 实证）：Vue 的响应式变更把重渲染排进微任务队列，
    /// 不泵则组件树的 DOM ops 永不产生——表现为「store 改了、返回值 ok、但画面不动」。
    /// 文档注释一直写着「+ 泵微任务」，代码却漏了（本轮补上）。
    pub fn call_str_ret(&self, name: &str, arg: &str) -> String {
        let s = self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline.get(name).unwrap_or_else(|_| panic!("VLINE.{name} 缺失"));
            match f.call::<(String,), String>((arg.to_string(),)) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("vline: {name} 调用失败: {e:?}");
                    String::new()
                }
            }
        });
        let _ = drain_jobs(&self.rt);
        s
    }

    /// 泵空 QuickJS 微任务队列（Vue 调度器 flushJobs 载体），返回执行的任务数
    pub fn drain_jobs(&self) -> usize {
        drain_jobs(&self.rt)
    }

    /// VLINE 是否暴露了某个方法（`call_str` 对缺失方法会 panic——浮层收敛
    /// 这类「entry 可选能力」必须先探测；app-full 等老 entry 不装 setRects）。
    pub fn has_fn(&self, name: &str) -> bool {
        self.ctx.with(|ctx| {
            let Ok(vline) = ctx.globals().get::<_, Object>("VLINE") else {
                return false;
            };
            let Ok(v) = vline.get::<_, rquickjs::Value>(name) else {
                return false;
            };
            v.is_function()
        })
    }

    /// A.17：内核桥句柄（宿主把 `EditorSurface` 的 rope 按路径登记进来 → 前端 model
    /// 与编辑视口共用**同一份** rope，杜绝「两份文本权威」）
    pub fn kernel(&self) -> std::rc::Rc<std::cell::RefCell<crate::edit::KernelBridge>> {
        self.kb.clone()
    }

    /// 插件资源面（P-A 原生线）：注入 `__crabpadPluginAsset(url) -> string`。
    ///
    /// 由 `editor-shim.js` 的 `<script>` 装载与 `fetch` 桩同步调用——插件目录之外
    /// 一律返回空串（宿主侧 canonicalize 前缀校验），错误不抛进 JS（桩按 onerror 处理）。
    pub(crate) fn install_asset_reader(&self, plugins: std::rc::Rc<crate::plugins::PluginRegistry>) {
        self.ctx.with(|ctx| {
            let f = Function::new(ctx.clone(), move |url: String| -> String {
                let body = plugins.read_asset(&url).unwrap_or_default();
                if std::env::var("CRABPAD_DIAG_PLUGINS").is_ok() {
                    println!("diag-plugins: asset {url} → {} bytes", body.len());
                }
                body
            })
            .expect("__crabpadPluginAsset");
            ctx.globals()
                .set("__crabpadPluginAsset", f)
                .expect("set __crabpadPluginAsset");
        });
    }

    /// 取 ops 增量（VLINE.take() → 结构化 ops 串）
    pub fn take(&self) -> String {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline.get("take").expect("take");
            f.call::<(), String>(()).expect("take 调用")
        })
    }

    /// 事件回流：命中节点 id + 事件类型/坐标 → VLINE.tap(id, evJson) → 触发该类型
    /// 的**那一个** Vue handler → 微任务排队。
    ///
    /// 热修 §13：坐标必须随事件下发——`ui.openContextMenu(ev.clientX, ev.clientY)`
    /// 之类依赖它，旧实现给的是 `target:null` 且无 clientX/Y，浮层一律开在 (0,0)。
    pub fn tap(&self, id: u32, ev: &str, x: f32, y: f32) {
        self.tap_arg(id, ev, x, y, None);
    }

    /// 拖拽事件回流：与 `tap` 同节奏，额外带宿主算好的 `ratio`（0..1，按命中
    /// 节点矩形）。滑杆类组件靠它换算时间/位置——JS 侧 `getBoundingClientRect`
    /// 恒零，自己算不出比例。
    pub fn tap_drag(&self, id: u32, ev: &str, x: f32, y: f32, ratio: f32) {
        self.tap_arg(id, ev, x, y, Some(ratio));
    }

    fn tap_arg(&self, id: u32, ev: &str, x: f32, y: f32, ratio: Option<f32>) {
        let mut arg = format!(r#"{{"type":"{ev}","x":{x},"y":{y}"#);
        if let Some(r) = ratio {
            arg.push_str(&format!(r#","ratio":{r}"#));
        }
        arg.push('}');
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline.get("tap").expect("tap");
            // JS 侧返回触发的 handler 数（诊断用，这里丢弃）
            let _: i32 = f
                .call::<(u32, String), i32>((id, arg))
                .expect("tap 调用");
        });
        // tap 触发的响应式更新在微任务里 flush
        let _ = drain_jobs(&self.rt);
    }

    /// 可选带返回值的动作调用：入口没暴露该方法或返回非字符串时返回 `None`，
    /// **不 panic**（不是每个入口都实现 tick 这类可选面；用 call_str_ret 会在
    /// `--app`/`--vline` 入口直接打死消息循环）。
    pub fn try_call_str_ret(&self, name: &str) -> Option<String> {
        let out = self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").ok()?;
            let f: Function = vline.get(name).ok()?;
            let v: rquickjs::Value = f.call::<(), rquickjs::Value>(()).ok()?;
            if let Some(s) = v.as_string() {
                return s.to_string().ok();
            }
            // tick 返回的是到期定时器条数（number）；按 String 取会 FromJs 报错，
            // 这里统一数字转十进制串，调用方照 `"0"` / 非零判断。
            if let Some(i) = v.as_int() {
                return Some(i.to_string());
            }
            if let Some(b) = v.as_bool() {
                return Some(if b { "1".into() } else { "0".into() });
            }
            None
        });
        let _ = drain_jobs(&self.rt);
        out
    }

    /// 泛化无参动作调用（组件适配面：openConfirm 等 entry 暴露的 void 方法）——
    /// 与 tap 相同节奏：JS 调用（with 外）+ 微任务泵 + 调用方随后 take/sync。
    ///
    /// 返回值按 `Value` 收，**不是** `Undefined`：本函数的语义是「发起动作、
    /// 不消费结果」。按 `Undefined` 强转等于要求 JS 侧真的返回 undefined，而
    /// `pumpTimers` 返回到期计数——真机症状 = 活窗口每帧泵定时器当场 panic
    /// （`--shot*` 走 `advanceTimers` 前跳，碰不到这条路径，故截图档全绿）。
    pub fn call_void(&self, name: &str) {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline
                .get(name)
                .unwrap_or_else(|_| panic!("VLINE.{name} 缺失（`ui/native/entries/ui.js` 未暴露）"));
            let _: rquickjs::Value = f.call(()).expect("VLINE 调用");
        });
        let _ = drain_jobs(&self.rt);
    }

    /// 泛化带参动作调用（setProps(json) 等）——与 call_void 同节奏：
    /// JS 调用（with 外）+ 微任务泵 + 调用方随后 take/sync。返回值同 call_void
    /// 按 `Value` 丢弃（要结果请走 [`Self::call_str_ret`]）。
    pub fn call_str(&self, name: &str, arg: &str) {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let f: Function = vline
                .get(name)
                .unwrap_or_else(|_| panic!("VLINE.{name} 缺失（`ui/native/entries/ui.js` 未暴露）"));
            let _: rquickjs::Value = f
                .call((arg.to_string(),))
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

    // —— 桥通道（本轮新增）：与老架构 WebView2 同语义的双向消息 ——

    /// 排空出站队列（JS 经 `chrome.webview.postMessage(obj)` 推入的桥消息）。
    /// 返回 JSON 字符串数组；JS 侧队列清空。宿主把每条按 `t` 派发到命令处理。
    /// 血训遵守：本调用与微任务泵交替（with 外泵），不嵌套。
    pub fn take_outbound(&self) -> Vec<String> {
        let arr = self.ctx.with(|ctx| {
            let g = ctx.globals();
            let q: rquickjs::Array = match g.get("__vlineOut") {
                Ok(o) => o,
                Err(_) => return Vec::new(),
            };
            let len = q.len();
            if len == 0 {
                return Vec::new();
            }
            // 逐项 JSON.stringify（对象→字符串在 JS 侧做，Rust 只搬字符串；
            // 顶层数组元素在 QuickJS 内是对象，Rust 侧无对应类型，必须走 JSON）
            let mut out = Vec::with_capacity(len);
            for i in 0..len {
                let v: rquickjs::Value = match q.get(i) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                if let Ok(Some(s)) = ctx.json_stringify(v) {
                    if let Ok(s) = s.to_string() {
                        if !s.is_empty() {
                            out.push(s);
                        }
                    }
                }
            }
            out
        });
        // 清空 JS 侧队列（另一次 eval；与上面的 with 分离以免借用交叉）
        self.ctx
            .with(|ctx| {
                let _ = ctx.eval::<(), _>("__vlineOut.length = 0");
            });
        arr
    }

    /// 派发宿主 → JS 消息（把 JSON 解析为对象后交给每个 message 监听器）。
    /// 回包经真实 `client.ts::ensureListening` 注册的 handler → parseHostMessage
    /// 白名单校验 → 各 store 消费。返回触发的监听器数量。
    pub fn push_host(&self, json: &str) -> usize {
        let n = self.ctx.with(|ctx| {
            let g = ctx.globals();
            let hs: rquickjs::Array = match g.get("__vlineInHandlers") {
                Ok(o) => o,
                Err(_) => return 0usize,
            };
            let len = hs.len();
            if len == 0 {
                return 0usize;
            }
            // 监听器收到**已解析对象**（与 WebView2 语义一致：ev.data 为对象）
            let data: rquickjs::Value = match ctx.json_parse(json) {
                Ok(v) => v,
                Err(_) => return 0usize,
            };
            let mut fired = 0usize;
            for i in 0..len {
                let f: rquickjs::Function = match hs.get(i) {
                    Ok(f) => f,
                    Err(_) => continue,
                };
                let ev = match rquickjs::Object::new(ctx.clone()) {
                    Ok(o) => {
                        let _ = o.set("data", data.clone());
                        o
                    }
                    Err(_) => continue,
                };
                if f.call::<(rquickjs::Object,), rquickjs::Undefined>((ev,))
                    .is_ok()
                {
                    fired += 1;
                }
            }
            fired
        });
        // 监听器内可能触发响应式更新（store 赋值）→ 泵微任务让 Vue 刷 DOM ops
        let _ = drain_jobs(&self.rt);
        n
    }

    /// 出站队列长度（冒烟/单测对账用，不消费）
    pub fn outbound_len(&self) -> usize {
        self.ctx.with(|ctx| {
            let g = ctx.globals();
            match g.get::<_, rquickjs::Array>("__vlineOut") {
                Ok(q) => q.len(),
                Err(_) => 0,
            }
        })
    }
}

fn drain_jobs(rt: &Runtime) -> usize {
    let mut n = 0usize;
    while rt.execute_pending_job().expect("微任务执行异常") {
        n += 1;
    }
    n
}

/// R1-E：注入内核桥到 QuickJS 全局 `__kb`（editor-shim 的 createModel/getValue/…
/// 经它直连 Rust 编辑内核）。
///
/// 同步语义（关键）：`documents.ts` 在同步路径读 `model.getValue()`（保存取全文、
/// 查找取文本），故桥必须是**立即返回**的普通函数，不能是 Promise/队列——
/// 异步会让 store 读到陈旧文本（表现为「保存写回旧内容」）。
///
/// 共享方式：`Rc<RefCell<KernelBridge>>` 克隆进每个 JS 闭包（QuickJS 单线程，
/// 无跨线程共享；闭包内的 borrow 都不跨调用边界，故不冲突）。
fn install_kernel_bridge(ctx: &rquickjs::Ctx<'_>) -> std::rc::Rc<std::cell::RefCell<crate::edit::KernelBridge>> {
    use crate::edit::KernelBridge;
    use rquickjs::{Function, Object};
    use std::cell::RefCell;
    use std::rc::Rc;

    let kb: Rc<RefCell<KernelBridge>> = Rc::new(RefCell::new(KernelBridge::new()));
    let obj = Object::new(ctx.clone()).expect("__kb 对象");
    let g = ctx.globals();

    macro_rules! install {
        ($name:literal, $f:expr) => {{
            let f = $f;
            let func = Function::new(ctx.clone(), f).expect(concat!("__kb.", $name));
            obj.set($name, func).expect(concat!("set ", $name));
        }};
    }

    {
        let kb = kb.clone();
        install!("kernelCreate", move |text: String, lang: String| -> u32 {
            kb.borrow_mut().create(&text, &lang)
        });
    }
    // A.17 单一 rope：带 URI 的建模型——命中宿主登记（同 URI）则**绑定**宿主
    // Surface 的那份 rope（不再复制文本），否则新建。与 kernelCreate 分开注册是
    // 为了保持 rquickjs 闭包**实参个数精确**（JS 传 3 参就调这个）。
    {
        let kb = kb.clone();
        install!("kernelCreateAt", move |text: String, lang: String, uri: String| -> u32 {
            kb.borrow_mut().create_for(&text, &lang, &uri)
        });
    }
    // A.17 登记面：宿主把 Surface 的 rope 按路径登记/撤登记（前端不直接调，
    // 留作 diag/自检通道）
    {
        let kb = kb.clone();
        install!("kernelRegisteredCount", move || -> u32 {
            kb.borrow().registered_count() as u32
        });
    }
    {
        let kb = kb.clone();
        install!("kernelGetValue", move |id: u32| -> String {
            kb.borrow().get_value(id)
        });
    }
    {
        let kb = kb.clone();
        install!("kernelSetValue", move |id: u32, text: String| -> bool {
            kb.borrow_mut().set_value(id, &text)
        });
    }
    {
        let kb = kb.clone();
        install!(
            "kernelReplaceRange",
            move |id: u32, start: u32, end: u32, text: String| -> bool {
                kb.borrow_mut().replace_range(id, start as usize, end as usize, &text)
            }
        );
    }
    {
        let kb = kb.clone();
        install!("kernelGetLanguage", move |id: u32| -> String {
            kb.borrow().get_language(id)
        });
    }
    {
        let kb = kb.clone();
        install!("kernelSetLanguage", move |id: u32, lang: String| {
            kb.borrow_mut().set_language(id, &lang)
        });
    }
    {
        let kb = kb.clone();
        install!("kernelLineCount", move |id: u32| -> u32 {
            kb.borrow().line_count(id) as u32
        });
    }
    {
        let kb = kb.clone();
        install!("kernelLineContent", move |id: u32, line: u32| -> String {
            kb.borrow().line_content(id, line as usize)
        });
    }
    {
        let kb = kb.clone();
        install!("kernelPositionAt", move |id: u32, offset: u32| -> String {
            let (l, c) = kb.borrow().position_at(id, offset as usize);
            format!("{l},{c}")
        });
    }
    {
        let kb = kb.clone();
        install!("kernelOffsetAt", move |id: u32, line: u32, col: u32| -> u32 {
            kb.borrow().offset_at(id, line as usize, col as usize) as u32
        });
    }
    {
        let kb = kb.clone();
        install!("kernelDispose", move |id: u32| {
            kb.borrow_mut().dispose(id)
        });
    }
    {
        let kb = kb.clone();
        install!("kernelStats", move || -> String {
            let b = kb.borrow();
            format!("{{\"live\":{},\"disposed\":{}}}", b.live_count(), b.disposed_count())
        });
    }

    g.set("__kb", obj).expect("挂 __kb 全局");
    kb
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// 装载真实 app bundle（桥通道测试用真实产物，不用合成 JS——血训：合成
    /// harness 两侧一致仍全绿，只有真实 entry 才能暴露接线缺口）。
    fn app_host() -> VlineHost {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("bundles")
            .join("app-bundle.cjs");
        assert!(p.exists(), "app-bundle.cjs 缺失（先跑 node tools/build-ui.cjs）");
        VlineHost::new_overlay_entry(&p, "mount", "", "{}")
    }

    /// 出站：JS 经 chrome.webview.postMessage 入队的消息按序取出，队列清空
    #[test]
    fn bridge_take_outbound_preserves_order_and_clears() {
        let h = app_host();
        h.ctx.with(|ctx| {
            let _ = ctx.eval::<(), _>(
                "chrome.webview.postMessage({t:'ready'});\
                 chrome.webview.postMessage({t:'fileOpen',path:'C:\\\\a.txt'});\
                 chrome.webview.postMessage('drop-me');\
                 chrome.webview.postMessage(null);",
            );
        });
        // 字符串/ null 载荷被 shim 丢弃（血训：字符串会被再编码致宿主误判）
        assert_eq!(h.outbound_len(), 2, "只应入队两个对象消息");
        let msgs = h.take_outbound();
        assert_eq!(msgs.len(), 2);
        assert!(msgs[0].contains("\"t\":\"ready\""), "首条: {}", msgs[0]);
        assert!(msgs[1].contains("fileOpen"), "第二条: {}", msgs[1]);
        // 取走后队列清空（不重复消费）
        assert_eq!(h.outbound_len(), 0);
        assert!(h.take_outbound().is_empty());
    }

    /// 入站：push_host 把 JSON 解析为对象派发给真实 addEventListener 回调
    #[test]
    fn bridge_push_host_dispatches_parsed_object() {
        let h = app_host();
        let registered = h.ctx.with(|ctx| {
            match ctx.eval::<(), _>(
                "globalThis.__probe = [];\
                 chrome.webview.addEventListener('message', function (ev) { __probe.push(ev.data) });"
                    .as_bytes()
                    .to_vec(),
            ) {
                Ok(()) => true,
                Err(e) => {
                    let c = ctx.catch();
                    eprintln!("probe 注册失败: {e:?} / {c:?}");
                    false
                }
            }
        });
        assert!(registered, "探针 addEventListener 注册应成功");
        let listeners: i32 = h
            .ctx
            .with(|ctx| ctx.eval::<i32, _>("__vlineInHandlers.length".as_bytes().to_vec()).unwrap_or(-1));
        assert_eq!(listeners, 1, "应登记 1 个监听器");
        let fired = h.push_host(r#"{"t":"init","ok":true}"#);
        assert_eq!(fired, 1, "应触发 1 个监听器");
        let seen: String = h.ctx.with(|ctx| {
            ctx.eval::<String, _>(
                "JSON.stringify(__probe[0]) + '|' + (typeof __probe[0])".as_bytes().to_vec(),
            )
            .unwrap_or_default()
        });
        assert!(seen.contains("\"t\":\"init\""), "载荷应可达: {seen}");
        // 对象形态（非字符串）——与 WebView2 语义一致
        assert!(seen.contains("object"), "ev.data 应为对象: {seen}");
    }

    /// 非法 JSON 不 panic、不派发（宿主回包串损坏时的健壮性）
    #[test]
    fn bridge_push_host_invalid_json_is_noop() {
        let h = app_host();
        h.ctx.with(|ctx| {
            let _ = ctx.eval::<(), _>(
                "globalThis.__n = 0;\
                 chrome.webview.addEventListener('message', () => { __n++ });",
            );
        });
        assert_eq!(h.push_host("{not json"), 0, "非法 JSON 不应派发");
        let n: i32 = h
            .ctx
            .with(|ctx| ctx.eval::<i32, _>("__n".as_bytes().to_vec()).unwrap_or(-1));
        assert_eq!(n, 0, "监听器不应被调用");
    }

    /// 无监听器时派发不 panic（组件尚未订阅的早期窗口）
    #[test]
    fn bridge_push_host_without_listeners_is_safe() {
        let h = app_host();
        h.ctx.with(|ctx| {
            let _ = ctx.eval::<(), _>("__vlineInHandlers.length = 0");
        });
        assert_eq!(h.push_host(r#"{"t":"init"}"#), 0);
    }

    // ---------- R1-E：内核桥（JS editor-shim ↔ Rust rope） ----------

    /// 宿主注入的 `__kb` 必须存在且是可调用的函数面
    #[test]
    fn kernel_bridge_is_injected() {
        let h = app_host();
        let missing: String = h.ctx.with(|ctx| {
            ctx.eval::<String, _>(
                "['kernelCreate','kernelGetValue','kernelSetValue','kernelReplaceRange',\
                  'kernelGetLanguage','kernelSetLanguage','kernelLineCount','kernelLineContent',\
                  'kernelPositionAt','kernelOffsetAt','kernelDispose','kernelStats']\
                 .filter(function(k){ return typeof __kb[k] !== 'function' }).join(',')"
                    .as_bytes()
                    .to_vec(),
            )
            .unwrap_or_default()
        });
        assert!(missing.is_empty(), "缺失的 __kb 函数: {missing}");
    }

    /// **端到端**：真实 App.vue 整壳 + 真实 documents store 建模型，文本必须落在
    /// **Rust KernelBridge**（而非 JS 内存表）。
    ///
    /// 判据：经 store 的真实宿主入口 openFromHost 建标签后，
    /// `__kb.kernelStats().live >= 1` 且 `__kb.kernelGetValue(1)` 读出注入文本
    /// ——即 store 的 model 背后真的是 Rust rope。
    #[test]
    fn kernel_bridge_backs_real_store_model() {
        let bundle = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("app-full-bundle.cjs");
        if !bundle.exists() {
            eprintln!("app-full-bundle.cjs 缺失，跳过");
            return;
        }
        let mut chrome = crate::vline::VlineApp::new(&bundle);

        // 经真实 store 的宿主打开链路建一个标签（openFromHost 是 store 的真实入口）
        let payload = serde_json::json!({
            "t": "fileOpened",
            "path": "C:\\demo\\k.txt",
            "text": "甲\n乙\n丙",
            "encoding": "UTF-8",
            "format": "纯文本",
            "bom": false,
            "dirty": false,
        })
        .to_string();
        let opened: String = {
            let host = chrome.host_mut_for_test();
            host.ctx.with(|ctx| {
                ctx.eval::<String, _>(
                    format!("VLINE.openFromHost({})", serde_json::to_string(&payload).unwrap())
                        .as_bytes()
                        .to_vec(),
                )
                .unwrap_or_default()
            })
        };
        assert_eq!(opened, "ok", "openFromHost 应受理");
        // openFromHost 是 async（await loadEditorApi）——等微任务落定
        for _ in 0..8 {
            let _ = chrome.host_mut_for_test().drain_jobs();
        }

        // 内核里应有一个活跃句柄，且内容 = 注入文本
        let (stats, value): (String, String) = {
            let host = chrome.host_mut_for_test();
            host.ctx.with(|ctx| {
                let stats: String = match ctx.eval::<String, _>("String(__kb.kernelStats())".as_bytes().to_vec()) {
                    Ok(s) => s,
                    Err(e) => {
                        let c = ctx.catch();
                        let mut detail = String::new();
                        if let Some(o) = c.as_object() {
                            let n: String = o.get("name").unwrap_or_default();
                            let m: String = o.get("message").unwrap_or_default();
                            detail = format!("{n}: {m}");
                        }
                        if detail.is_empty() {
                            detail = c
                                .as_string()
                                .and_then(|s| s.to_string().ok())
                                .unwrap_or_else(|| "(no cast)".into());
                        }
                        format!("EVAL_ERR {e:?} :: {detail}")
                    }
                };
                let v: String = ctx
                    .eval::<String, _>("String(__kb.kernelGetValue(1))".as_bytes().to_vec())
                    .unwrap_or_else(|_| "<err>".into());
                (stats, v)
            })
        };
        let live: i32 = serde_json::from_str::<serde_json::Value>(&stats)            .ok()
            .and_then(|v| v["live"].as_i64())
            .map(|v| v as i32)
            .unwrap_or(-1);
        assert!(live >= 1, "内核应有活跃句柄，实得 {live}");
        assert_eq!(value, "甲\n乙\n丙", "内核 rope 应持有注入文本");
    }

    /// 内核桥的行/位换算与编辑器口径一致（CJK：char 计非字节）
    #[test]
    fn kernel_bridge_line_semantics_via_js() {
        let h = app_host();
        let got: String = h.ctx.with(|ctx| {
            ctx.eval::<String, _>(
                "(function(){\
                   var id = __kb.kernelCreate('中文abc\\n下一行','plaintext');\
                   var n = __kb.kernelLineCount(id);\
                   var l2 = __kb.kernelLineContent(id,2);\
                   var off = __kb.kernelOffsetAt(id,1,3);\
                   var pos = __kb.kernelPositionAt(id,off);\
                   __kb.kernelDispose(id);\
                   return n+'|'+l2+'|'+off+'|'+pos;\
                 })()"
                    .as_bytes()
                    .to_vec(),
            )
            .unwrap_or_default()
        });
        assert_eq!(got, "2|下一行|2|1,3", "行/位换算结果: {got}");
    }
}
