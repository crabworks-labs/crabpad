//! CrabPad 宿主接线：通用 QuickJS 运行时，编辑内核与插件服务在这里注入。

use std::path::Path;

use crabpad_runtime::vline::host::VlineHost as RuntimeHost;
use rquickjs::Function;

pub struct VlineHost {
    host: RuntimeHost,
    kb: std::rc::Rc<std::cell::RefCell<crate::edit::KernelBridge>>,
}

impl std::ops::Deref for VlineHost {
    type Target = RuntimeHost;

    fn deref(&self) -> &Self::Target {
        &self.host
    }
}

impl crabpad_runtime::vline::HostAccess for VlineHost {
    fn runtime(&self) -> &RuntimeHost { &self.host }
}

impl VlineHost {
    pub fn new(bundle_path: &Path) -> Self {
        Self::new_with(bundle_path, None, None)
    }

    pub fn new_no_mount(bundle_path: &Path) -> Self {
        Self::new_no_mount_with_clock(bundle_path, Default::default())
    }

    pub fn new_no_mount_with_clock(bundle_path: &Path, clock: crabpad_runtime::vline::host::FrameClock) -> Self {
        let source = std::fs::read_to_string(bundle_path)
            .expect("vline bundle 缺失（先跑 esbuild 打包）");
        Self::load_source_with_clock(&source, true, clock)
    }

    pub fn new_with(bundle_path: &Path, component: Option<&str>, props_json: Option<&str>) -> Self {
        Self::load_mount(bundle_path, component, props_json, true)
    }

    /// 预检降级路径仍创建本地句柄，但不向 JS 安装 __kb。
    pub fn new_degraded(bundle_path: &Path, component: Option<&str>, props_json: Option<&str>) -> Self {
        Self::load_mount(bundle_path, component, props_json, false)
    }

    fn load_mount(bundle_path: &Path, component: Option<&str>, props_json: Option<&str>, with_kernel: bool) -> Self {
        let source = std::fs::read_to_string(bundle_path)
            .expect("vline bundle 缺失（先跑 esbuild 打包）");
        let host = Self::load_source(&source, with_kernel);
        host.mount("mount", component.unwrap_or(""), props_json.unwrap_or(""));
        host
    }

    pub fn from_source(bundle: &str, component: Option<&str>, props_json: Option<&str>) -> Self {
        let host = Self::load_source(bundle, true);
        host.mount("mount", component.unwrap_or(""), props_json.unwrap_or(""));
        host
    }

    fn load_source(bundle: &str, with_kernel: bool) -> Self {
        Self::load_source_with_clock(bundle, with_kernel, Default::default())
    }

    pub fn from_source_with_clock(bundle: &str, clock: crabpad_runtime::vline::host::FrameClock) -> Self {
        Self::load_source_with_clock(bundle, true, clock)
    }

    fn load_source_with_clock(bundle: &str, with_kernel: bool, clock: crabpad_runtime::vline::host::FrameClock) -> Self {
        let mut kernel = None;
        let host = RuntimeHost::from_source_with_clock(bundle, |ctx| {
            kernel = Some(if with_kernel {
                install_kernel_bridge(ctx)
            } else {
                std::rc::Rc::new(std::cell::RefCell::new(crate::edit::KernelBridge::new()))
            });
        }, clock);
        Self { host, kb: kernel.expect("product kernel initialized before bundle") }
    }

    pub fn new_overlay_entry(bundle_path: &Path, entry: &str, component: &str, props_json: &str) -> Self {
        let host = Self::new_no_mount(bundle_path);
        host.mount(entry, component, props_json);
        host
    }

    pub fn kernel(&self) -> std::rc::Rc<std::cell::RefCell<crate::edit::KernelBridge>> {
        self.kb.clone()
    }

    pub(crate) fn install_asset_reader(&self, plugins: std::rc::Rc<crate::plugins::PluginRegistry>) {
        self.ctx.with(|ctx| {
            let function = Function::new(ctx.clone(), move |url: String| -> String {
                let body = plugins.read_asset(&url).unwrap_or_default();
                if std::env::var("CRABPAD_DIAG_PLUGINS").is_ok() {
                    println!("diag-plugins: asset {url} → {} bytes", body.len());
                }
                body
            }).expect("__crabpadPluginAsset");
            ctx.globals().set("__crabpadPluginAsset", function).expect("set __crabpadPluginAsset");
        });
    }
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
    fn app_bundle() -> PathBuf {
        crate::appshell::bundle_candidates("app.cjs")
            .into_iter()
            .find(|path| path.is_file())
            .unwrap_or_else(|| crate::paths::target_dir().join("bundles/app.cjs"))
    }

    fn app_host() -> VlineHost {
        let p = app_bundle();
        assert!(p.is_file(), "app.cjs 缺失（先跑 crabpad-sdk build 生成单一 app.cjs 入口）");
        VlineHost::new_overlay_entry(&p, "mount", "", "{}")
    }

    #[test]
    fn preview_clock_advances_and_real_ui_timers_run_cancel_and_dispose() {
        let bundle = app_bundle();
        assert!(bundle.is_file(), "app.cjs 缺失（先跑 crabpad-sdk build 生成单一 app.cjs 入口）");
        let host = VlineHost::new_with(&bundle, None, None);
        assert!(host.has_fn("pumpTimers"), "real ui entry must expose the product timer pump");
        let start = host.ctx.with(|ctx| ctx.eval::<f64, _>("__vlineNowMs()").expect("host monotonic clock"));
        host.ctx.with(|ctx| ctx.eval::<(), _>(
            "globalThis.__timerTrace=[]; let gone=setTimeout(()=>__timerTrace.push('gone'),1); clearTimeout(gone); \
             setTimeout(async()=>{ await Promise.resolve(); __timerTrace.push('timeout') },1); \
             let i=setInterval(()=>{__timerTrace.push('interval');clearInterval(i)},1); \
             requestAnimationFrame(t=>__timerTrace.push('frame:'+t));"
        ).unwrap());
        std::thread::sleep(std::time::Duration::from_millis(40));
        let end = host.ctx.with(|ctx| ctx.eval::<f64, _>("__vlineNowMs()").unwrap());
        assert!(end >= start + 20.0, "host clock must really advance: {start} -> {end}");
        assert_eq!(host.call_str_ret("timerWaitMs", ""), "0", "a due one-shot timer must request the next pump");
        host.call_void("pumpTimers");
        let trace = host.ctx.with(|ctx| ctx.eval::<String, _>("JSON.stringify(__timerTrace)").unwrap());
        assert!(trace.contains("timeout") && trace.contains("frame:"), "{trace}");
        assert!(!trace.contains("gone"), "cancelled timeout must stay cancelled: {trace}");
        assert!(
            !trace.contains("interval"),
            "repeating business timers stay on the host cadence instead of the frame pump: {trace}"
        );
        let wait = host.call_str_ret("timerWaitMs", "");
        let wait_ms: f64 = wait.parse().expect("timerWaitMs must be numeric");
        assert!(
            wait_ms == -1.0 || wait_ms > 1.0,
            "pump must clear every due one-shot timer; next wait={wait} (repeating timers are not frame-pumped)"
        );
        host.unmount();
        let diag: serde_json::Value = serde_json::from_str(&host.call_str_ret("diag", "")).expect("diag after unmount");
        assert!(diag.is_object(), "unmount must settle and expose diagnostics: {diag}");
    }

    /// 出站：JS 经 chrome.webview.postMessage 入队的消息按序取出，队列清空
    #[test]
    fn bridge_take_outbound_preserves_order_and_clears() {
        let h = app_host();
        // 真实单入口挂载后先发出初始化消息（ready/settingsGet/recentFiles/pluginList 等），
        // 这里只验证后续显式入队的对象消息保持顺序，先把初始化队列取走。
        let initial = h.take_outbound();
        assert!(!initial.is_empty(), "真实单入口挂载应发出初始化消息");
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
        // 真实整壳挂载时自带一条 message 监听器，这里验证探针再注册一个并收到派发。
        let base: usize = h
            .ctx
            .with(|ctx| ctx.eval::<usize, _>("__vlineInHandlers.length".as_bytes().to_vec()).unwrap_or(0));
        assert!(base >= 1, "真实整壳应已登记入站监听器，实际 {base}");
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
        let listeners: usize = h
            .ctx
            .with(|ctx| ctx.eval::<usize, _>("__vlineInHandlers.length".as_bytes().to_vec()).unwrap_or(0));
        assert_eq!(listeners, base + 1, "探针注册后应多 1 个监听器");
        let fired = h.push_host(r#"{"t":"init","ok":true}"#);
        assert_eq!(fired, base + 1, "应触发全部已登记监听器");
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
        // 仅本测试的缺件子进程探针可显式改路径；指定路径缺失时绝不回退。
        let bundle = std::env::var_os("CRABPAD_TEST_STORE_MODEL_BUNDLE")
            .map(PathBuf::from)
            .unwrap_or_else(app_bundle);
        assert!(bundle.is_file(), "{} 缺失（先跑 crabpad-sdk build 生成单一 app.cjs 入口）", bundle.display());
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

    /// 同一真实测试的子进程红样：缺 bundle 必须 FAIL，不能再次变成 return 绿。
    #[test]
    fn kernel_bridge_backs_real_store_model_missing_bundle_is_failure() {
        let missing = crate::paths::target_dir()
            .join("verify/batch30-context")
            .join(format!("missing-app-full-{}.cjs", std::process::id()));
        assert!(!missing.exists(), "负探针路径意外在场: {}", missing.display());
        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args(["--exact", "vline::host::tests::kernel_bridge_backs_real_store_model", "--nocapture"])
            .env("CRABPAD_TEST_STORE_MODEL_BUNDLE", &missing)
            .output()
            .expect("run missing-bundle probe");
        let log = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        eprintln!("missing-bundle child exit={:?}\n{log}", output.status.code());
        assert_eq!(output.status.code(), Some(101), "缺件必须由真实测试失败退出，不可跳过: {log}");
        assert!(log.contains("test result: FAILED. 0 passed; 1 failed"), "缺件必须落成失败测试: {log}");
        assert!(log.contains("missing-app-full-") && log.contains("crabpad-sdk build"),
            "缺件失败必须带路径与可再生指引: {log}");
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
