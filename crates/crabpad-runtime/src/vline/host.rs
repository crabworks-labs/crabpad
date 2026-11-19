//! QuickJS loading, event dispatch and microtask pumping without product services.

use std::path::Path;
use std::{cell::Cell, rc::Rc, time::{Duration, Instant}};

use rquickjs::{Context, Function, Object, Runtime};

#[derive(Clone)]
pub struct FrameClock {
    origin: Instant,
    elapsed: Rc<Cell<Option<Duration>>>,
}

impl Default for FrameClock {
    fn default() -> Self { Self { origin: Instant::now(), elapsed: Rc::new(Cell::new(None)) } }
}

impl FrameClock {
    pub fn frozen() -> Self { Self { elapsed: Rc::new(Cell::new(Some(Duration::ZERO))), ..Self::default() } }
    fn elapsed(&self) -> Duration { self.elapsed.get().unwrap_or_else(|| self.origin.elapsed()) }
    pub fn now(&self) -> Instant { self.origin + self.elapsed() }
    pub fn is_frozen(&self) -> bool { self.elapsed.get().is_some() }
    pub fn freeze(&self) { self.elapsed.set(Some(self.elapsed())); }
    pub fn advance(&self, elapsed: Duration) {
        if let Some(now) = self.elapsed.get() { self.elapsed.set(Some(now.saturating_add(elapsed))); }
    }
}

pub struct VlineHost {
    pub rt: Runtime,
    pub ctx: Context,
    clock: FrameClock,
}

impl VlineHost {
    pub fn new(bundle_path: &Path) -> Self {
        Self::new_with(bundle_path, None, None)
    }

    pub fn new_no_mount(bundle_path: &Path) -> Self {
        let source = std::fs::read_to_string(bundle_path)
            .expect("vline bundle 缺失（先跑 esbuild 打包）");
        Self::from_source_with(&source, |_| {})
    }

    pub fn new_with(bundle_path: &Path, component: Option<&str>, props_json: Option<&str>) -> Self {
        let host = Self::new_no_mount(bundle_path);
        host.mount("mount", component.unwrap_or(""), props_json.unwrap_or(""));
        host
    }

    pub fn from_source(bundle: &str, component: Option<&str>, props_json: Option<&str>) -> Self {
        let host = Self::from_source_with(bundle, |_| {});
        host.mount("mount", component.unwrap_or(""), props_json.unwrap_or(""));
        host
    }

    /// Host services are installed before evaluating author code. The default host installs none.
    pub fn from_source_with(
        bundle: &str,
        initialize: impl for<'js> FnOnce(&rquickjs::Ctx<'js>),
    ) -> Self {
        Self::try_from_source_with(bundle, initialize).unwrap_or_else(|error| panic!("{error}"))
    }

    pub fn from_source_with_clock(
        bundle: &str,
        initialize: impl for<'js> FnOnce(&rquickjs::Ctx<'js>),
        clock: FrameClock,
    ) -> Self {
        Self::try_from_source_clock(bundle, initialize, clock).unwrap_or_else(|error| panic!("{error}"))
    }

    pub fn frame_clock(&self) -> FrameClock { self.clock.clone() }

    pub fn try_from_source_with(
        bundle: &str,
        initialize: impl for<'js> FnOnce(&rquickjs::Ctx<'js>),
    ) -> Result<Self, String> {
        Self::try_from_source_clock(bundle, initialize, FrameClock::default())
    }

    fn try_from_source_clock(
        bundle: &str,
        initialize: impl for<'js> FnOnce(&rquickjs::Ctx<'js>),
        clock: FrameClock,
    ) -> Result<Self, String> {
        let rt = Runtime::new().map_err(|error| format!("QuickJS runtime: {error}"))?;
        rt.set_max_stack_size(32 * 1024 * 1024);
        rt.set_memory_limit(256 * 1024 * 1024);
        let ctx = Context::full(&rt).map_err(|error| format!("QuickJS context: {error}"))?;
        ctx.with(|ctx| -> Result<(), String> {
            ctx.eval::<(), _>("var module = { exports: {} }; var exports = module.exports;")
                .map_err(|error| format!("cjs shim: {}", exception_text(&ctx, error)))?;
            install_preview_clock(&ctx, clock.clone());
            initialize(&ctx);
            ctx.eval::<(), _>(bundle.as_bytes().to_vec())
                .map_err(|error| format!("eval vline bundle: {}", exception_text(&ctx, error)))
        })?;
        Ok(Self { rt, ctx, clock })
    }

    pub fn try_from_source(bundle: &str) -> Result<Self, String> {
        let host = Self::try_from_source_with(bundle, |_| {})?;
        host.call_str_checked("mount", "")?;
        Ok(host)
    }

    pub fn mount(&self, entry: &str, component: &str, props_json: &str) {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let function: Function = vline.get(entry)
                .unwrap_or_else(|_| panic!("VLINE.{entry} 缺失"));
            let result = function.call::<(String, String), String>((component.into(), props_json.into()));
            if let Err(error) = result {
                panic!("VLINE.{entry} 调用失败: {}", exception_text(&ctx, error));
            }
        });
        self.drain_jobs();
    }

    pub fn new_overlay_entry(bundle_path: &Path, entry: &str, component: &str, props_json: &str) -> Self {
        let host = Self::new_no_mount(bundle_path);
        host.mount(entry, component, props_json);
        host
    }

    pub fn call_str_ret(&self, name: &str, arg: &str) -> String {
        let result = self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let function: Function = vline.get(name)
                .unwrap_or_else(|_| panic!("VLINE.{name} 缺失"));
            match function.call::<(String,), String>((arg.to_string(),)) {
                Ok(value) => value,
                Err(error) => {
                    eprintln!("vline: {name} 调用失败: {error:?}");
                    String::new()
                }
            }
        });
        self.drain_jobs();
        result
    }

    /// Always pump jobs outside Context::with to avoid a reentrant runtime borrow.
    pub fn drain_jobs(&self) -> usize {
        let mut count = 0;
        while self.rt.execute_pending_job().expect("微任务执行异常") {
            count += 1;
        }
        count
    }

    pub fn has_fn(&self, name: &str) -> bool {
        self.ctx.with(|ctx| {
            let Ok(vline) = ctx.globals().get::<_, Object>("VLINE") else { return false };
            vline.get::<_, rquickjs::Value>(name).is_ok_and(|value| value.is_function())
        })
    }

    pub fn take(&self) -> String {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let function: Function = vline.get("take").expect("take");
            function.call::<(), String>(()).expect("take 调用")
        })
    }

    pub fn tap(&self, id: u32, event: &str, x: f32, y: f32) {
        self.tap_arg(id, event, x, y, None);
    }

    pub fn tap_drag(&self, id: u32, event: &str, x: f32, y: f32, ratio: f32) {
        self.tap_arg(id, event, x, y, Some(ratio));
    }

    fn tap_arg(&self, id: u32, event: &str, x: f32, y: f32, ratio: Option<f32>) {
        let mut arg = format!(r#"{{"type":"{event}","x":{x},"y":{y}"#);
        if let Some(ratio) = ratio {
            arg.push_str(&format!(r#", "ratio":{ratio}"#));
        }
        arg.push('}');
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let function: Function = vline.get("tap").expect("tap");
            let _: i32 = function.call((id, arg)).expect("tap 调用");
        });
        self.drain_jobs();
    }

    pub fn try_call_str_ret(&self, name: &str) -> Option<String> {
        let result = self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").ok()?;
            let function: Function = vline.get(name).ok()?;
            let value: rquickjs::Value = function.call::<(), rquickjs::Value>(()).ok()?;
            if let Some(value) = value.as_string() {
                value.to_string().ok()
            } else if let Some(value) = value.as_int() {
                Some(value.to_string())
            } else {
                value.as_bool().map(|value| if value { "1".into() } else { "0".into() })
            }
        });
        self.drain_jobs();
        result
    }

    pub fn call_void(&self, name: &str) {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let function: Function = vline.get(name)
                .unwrap_or_else(|_| panic!("VLINE.{name} 缺失"));
            let _: rquickjs::Value = function.call(()).expect("VLINE 调用");
        });
        self.drain_jobs();
    }

    pub fn call_str_checked(&self, name: &str, arg: &str) -> Result<String, String> {
        let value = self.ctx.with(|ctx| {
            let result = (|| -> Result<String, rquickjs::Error> {
                let vline: Object = ctx.globals().get("VLINE")?;
                let function: Function = vline.get(name)?;
                function.call((arg.to_string(),))
            })();
            result.map_err(|error| format!("VLINE.{name}: {}", exception_text(&ctx, error)))
        })?;
        loop {
            match self.rt.execute_pending_job() {
                Ok(true) => {},
                Ok(false) => break,
                Err(error) => return Err(error.0.with(|ctx| format!("VLINE.{name} job: {}", exception_text(&ctx, rquickjs::Error::Exception)))),
            }
        }
        Ok(value)
    }

    pub fn call_str(&self, name: &str, arg: &str) {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let function: Function = vline.get(name)
                .unwrap_or_else(|_| panic!("VLINE.{name} 缺失"));
            let _: rquickjs::Value = function.call((arg.to_string(),)).expect("VLINE 调用");
        });
        self.drain_jobs();
    }

    pub fn diag(&self) -> String {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let function: Function = vline.get("diag").expect("diag");
            function.call::<(), String>(()).expect("diag 调用")
        })
    }

    pub fn unmount(&self) {
        self.ctx.with(|ctx| {
            let vline: Object = ctx.globals().get("VLINE").expect("VLINE 全局缺失");
            let function: Function = vline.get("unmount").expect("unmount");
            let _: String = function.call(()).expect("unmount 调用");
        });
        self.drain_jobs();
    }

    pub fn take_outbound(&self) -> Vec<String> {
        let result = self.ctx.with(|ctx| {
            let Ok(queue) = ctx.globals().get::<_, rquickjs::Array>("__vlineOut") else {
                return Vec::new();
            };
            let mut result = Vec::new();
            for index in 0..queue.len() {
                let Ok(value) = queue.get::<rquickjs::Value>(index) else { continue };
                if let Ok(Some(value)) = ctx.json_stringify(value) {
                    if let Ok(value) = value.to_string() {
                        if !value.is_empty() { result.push(value); }
                    }
                }
            }
            result
        });
        self.ctx.with(|ctx| { let _ = ctx.eval::<(), _>("__vlineOut.length = 0"); });
        result
    }

    pub fn push_host(&self, json: &str) -> usize {
        let count = self.ctx.with(|ctx| {
            let Ok(handlers) = ctx.globals().get::<_, rquickjs::Array>("__vlineInHandlers") else {
                return 0;
            };
            let data: rquickjs::Value = match ctx.json_parse(json) {
                Ok(data) => data,
                Err(_) => return 0,
            };
            let mut count = 0;
            for index in 0..handlers.len() {
                let Ok(function) = handlers.get::<rquickjs::Function>(index) else { continue };
                let Ok(event) = rquickjs::Object::new(ctx.clone()) else { continue };
                if event.set("data", data.clone()).is_err() { continue }
                if function.call::<(rquickjs::Object,), rquickjs::Undefined>((event,)).is_ok() {
                    count += 1;
                }
            }
            count
        });
        self.drain_jobs();
        count
    }

    pub fn outbound_len(&self) -> usize {
        self.ctx.with(|ctx| ctx.globals().get::<_, rquickjs::Array>("__vlineOut")
            .map(|queue| queue.len()).unwrap_or(0))
    }
}

fn install_preview_clock(ctx: &rquickjs::Ctx<'_>, frame: FrameClock) {
    let clock = Function::new(ctx.clone(), move || frame.elapsed().as_secs_f64() * 1000.0)
        .expect("preview clock");
    ctx.globals().set("__vlineNowMs", clock).expect("set preview clock");
}

fn exception_text(ctx: &rquickjs::Ctx<'_>, error: rquickjs::Error) -> String {
    if !matches!(error, rquickjs::Error::Exception) {
        return format!("{error:?}");
    }
    let value = ctx.catch();
    if let Some(object) = value.as_object() {
        let name: String = object.get("name").unwrap_or_default();
        let message: String = object.get("message").unwrap_or_default();
        if !name.is_empty() || !message.is_empty() {
            return format!("{name}: {message}");
        }
    }
    value.as_string().and_then(|value| value.to_string().ok())
        .unwrap_or_else(|| format!("{:?}", value.type_of()))
}
