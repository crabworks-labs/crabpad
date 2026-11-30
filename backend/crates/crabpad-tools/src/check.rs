//! 装载预检复用产品的 QuickJS 宿主接线，不以 Node V8 替代真实运行期。
//! survey 只打印、不进 failures；FAIL 行保留采样真值与归因。

use std::any::Any;
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;

use crate::vline::host::VlineHost;
use crate::vline::tree::{FIELD_SEP, OP_SEP};
use crate::vline::{parse_ops, Tree};

use super::Repo;

const APP_BUNDLE: &str = "app-bundle.cjs";
const APP_FULL_BUNDLE: &str = "app-full-bundle.cjs";
const CHROME_BUNDLE: &str = "chrome-bundle.cjs";

struct Rep {
    fails: Vec<String>,
}

impl Rep {
    fn new(title: &str) -> Rep {
        println!("== {title} ==");
        Rep { fails: Vec::new() }
    }

    fn ok(&mut self, name: &str, cond: bool, detail: impl std::fmt::Display) {
        if cond {
            println!("  PASS  {name}");
        } else {
            println!("  FAIL  {name} — {detail}");
            self.fails.push(name.to_string());
        }
    }

    fn note(&self, line: impl std::fmt::Display) {
        println!("  {line}");
    }

    fn finish(&self, verdict: &str) -> i32 {
        if self.fails.is_empty() {
            println!("\n{verdict} PASS");
            0
        } else {
            println!("\n{verdict} FAIL ({})", self.fails.len());
            1
        }
    }
}

/// 原始 ops 与树分别保留：mount 产出与增量回放是不同判据。
struct Mount {
    host: VlineHost,
    tree: Tree,
    last_raw: String,
}

impl Mount {
    fn with_kernel(repo: &Repo, bundle: &str, props: &str) -> Result<Mount, String> {
        Self::build(repo, bundle, props, true)
    }

    fn degraded(repo: &Repo, bundle: &str, props: &str) -> Result<Mount, String> {
        Self::build(repo, bundle, props, false)
    }

    fn build(repo: &Repo, bundle: &str, props: &str, with_kernel: bool) -> Result<Mount, String> {
        let path = bundle_path(repo, bundle)?;
        guard(move || {
            let host = if with_kernel {
                VlineHost::new_with(&path, None, Some(props))
            } else {
                VlineHost::new_degraded(&path, None, Some(props))
            };
            let raw = host.take();
            let mut tree = Tree::product();
            tree.replay(&parse_ops(&raw));
            Mount {
                host,
                tree,
                last_raw: raw,
            }
        })
    }

    fn ops_len(&self) -> usize {
        self.last_raw.len()
    }

    fn settle(&mut self, times: usize) {
        for _ in 0..times {
            if self.host.drain_jobs() == 0 {
                break;
            }
        }
    }

    fn sync(&mut self) -> usize {
        let raw = self.host.take();
        let len = raw.len();
        if len > 0 {
            self.tree.replay(&parse_ops(&raw));
            self.last_raw = raw;
        }
        len
    }

    fn probe(&mut self, what: &str) -> String {
        self.call("probeStore", what)
    }

    fn call(&mut self, name: &str, arg: &str) -> String {
        js(&self.host, &format!("VLINE.{name}({})", json_str(arg)))
    }

    fn diag_value(&mut self, expr: &str) -> String {
        js(&self.host, expr)
    }

    fn created_ids(&self) -> Vec<u32> {
        created_ids(&self.last_raw)
    }
}

pub(crate) fn bundle_path(repo: &Repo, name: &str) -> Result<PathBuf, String> {
    let p = repo.bundles.join(name);
    if p.is_file() {
        Ok(p)
    } else {
        Err(format!("{name} 缺失（先跑 node packages/crabpad-sdk/crabpad/build/build-ui.cjs）：{}", p.display()))
    }
}

/// 返回 String；微任务泵放在 ctx 闭包之外，避免 RefCell 重入。
fn js(host: &VlineHost, expr: &str) -> String {
    let out = host.ctx.with(|ctx| {
        let code = format!("String({expr})");
        match ctx.eval::<String, _>(code.as_bytes().to_vec()) {
            Ok(v) => v,
            Err(e) => {
                let v = ctx.catch();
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
                format!("EVAL_ERR [{}] {detail} ({e:?})", format!("{:?}", v.type_of()))
            }
        }
    });
    let _ = host.drain_jobs();
    out
}

fn json_str(s: &str) -> String {
    serde_json::Value::String(s.to_string()).to_string()
}

pub(crate) fn guard<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    let prev = panic::take_hook();
    panic::set_hook(Box::new(|_| {}));
    let r = panic::catch_unwind(AssertUnwindSafe(f));
    panic::set_hook(prev);
    match r {
        Ok(v) => Ok(v),
        Err(e) => Err(panic_text(&e)),
    }
}

fn panic_text(e: &Box<dyn Any + Send>) -> String {
    if let Some(s) = e.downcast_ref::<String>() {
        s.clone()
    } else if let Some(s) = e.downcast_ref::<&str>() {
        (*s).to_string()
    } else {
        "(panic 载荷非字符串)".to_string()
    }
}

fn diag_key(diag: &str, key: &str) -> String {
    serde_json::from_str::<serde_json::Value>(diag)
        .ok()
        .and_then(|v| v.get(key).map(|x| x.to_string()))
        .unwrap_or_else(|| format!("(diag 不可解析: {diag})"))
}

fn diag_clean(diag: &str) -> bool {
    diag_key(diag, "error") == "\"\"" && diag_key(diag, "warn") == "\"\""
}

fn json_field(s: &str, key: &str) -> Option<serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(s)
        .ok()
        .and_then(|v| v.get(key).cloned())
}

fn tab_dirty(tabs: &str, id: &serde_json::Value) -> Option<bool> {
    let arr = serde_json::from_str::<Vec<serde_json::Value>>(tabs).ok()?;
    arr.iter()
        .find(|t| t.get("id") == Some(id))
        .and_then(|t| t.get("dirty").and_then(|v| v.as_bool()))
}

fn probe_count(s: &str) -> Option<usize> {
    s.parse::<usize>().ok()
}

fn probe_string(s: &str) -> bool {
    s != "null" && !s.starts_with("EVAL_ERR")
}

fn theme_valid(s: &str) -> bool {
    matches!(s, "light" | "dark" | "green")
}

fn created_ids(raw: &str) -> Vec<u32> {
    raw.split(OP_SEP)
        .filter_map(|op| {
            let mut f = op.split(FIELD_SEP);
            let code = f.next()?;
            if code != "c" {
                return None;
            }
            f.next()?.parse::<u32>().ok()
        })
        .collect()
}

pub fn bridge(repo: &Repo) -> i32 {
    let mut r = Rep::new("桥通道预检");
    let path = match bundle_path(repo, APP_BUNDLE) {
        Ok(p) => p,
        Err(e) => {
            println!("  FAIL  app-bundle 装载抛错: {e}");
            return 1;
        }
    };
    let host = match guard(move || VlineHost::new_no_mount(&path)) {
        Ok(h) => h,
        Err(e) => {
            println!("  FAIL  app-bundle 装载抛错: {e}");
            return 1;
        }
    };

    r.ok(
        "window.chrome.webview 存在",
        js(&host, "!!(window.chrome && window.chrome.webview)") == "true",
        js(&host, "typeof window.chrome"),
    );
    r.ok(
        "postMessage 是函数",
        js(&host, "typeof chrome.webview.postMessage") == "function",
        js(&host, "typeof chrome.webview.postMessage"),
    );
    r.ok(
        "addEventListener 是函数",
        js(&host, "typeof chrome.webview.addEventListener") == "function",
        js(&host, "typeof chrome.webview.addEventListener"),
    );
    r.ok(
        "出站队列已建",
        js(&host, "Array.isArray(__vlineOut)") == "true",
        js(&host, "typeof __vlineOut"),
    );
    r.ok(
        "入站监听器表已建",
        js(&host, "Array.isArray(__vlineInHandlers)") == "true",
        js(&host, "typeof __vlineInHandlers"),
    );

    let queued = js(
        &host,
        "(function(){ __vlineOut.length = 0;\
         chrome.webview.postMessage({t:'ready'});\
         chrome.webview.postMessage({t:'fileOpen',path:'C:\\\\a.txt'});\
         chrome.webview.postMessage('not-an-object');\
         chrome.webview.postMessage(null);\
         return __vlineOut.length })()",
    );
    r.ok("postMessage 入队 2 条（对象）", queued == "2", &queued);
    let ordered = js(
        &host,
        "__vlineOut[0].t === 'ready' && __vlineOut[1].t === 'fileOpen'",
    );
    r.ok("入队保序", ordered == "true", &ordered);
    let dropped = js(
        &host,
        "!__vlineOut.some(function (m) { return typeof m !== 'object' })",
    );
    r.ok("字符串载荷被丢弃", dropped == "true", &dropped);
    let drained = host.take_outbound().len();
    r.ok("takeOutbound 取走并清空队列", drained == 2 && host.outbound_len() == 0, format!("取走 {drained} 条，余 {}", host.outbound_len()));

    js(
        &host,
        "(function(){ globalThis.__ckSeen = [];\
         chrome.webview.addEventListener('message', function (ev) { __ckSeen.push(ev.data) });\
         __vlineOut.length = 0;\
         return 1 })()",
    );
    host.push_host(r#"{"t":"init","ok":true}"#);
    host.push_host(r#"{"t":"fileOpened","path":"C:\\a.txt","text":"hi"}"#);
    let seen_len = js(&host, "__ckSeen.length");
    r.ok("入站派发 2 条", seen_len == "2", &seen_len);
    let parsed = js(&host, "typeof __ckSeen[0] + ':' + __ckSeen[0].t");
    r.ok("ev.data 是已解析对象", parsed == "object:init", &parsed);
    let payload = js(&host, "__ckSeen[1].path + '|' + __ckSeen[1].text");
    r.ok("载荷字段完整", payload == "C:\\a.txt|hi", &payload);

    js(
        &host,
        "(function(){ globalThis.__ckSolo = [];\
         globalThis.__ckFn = function (ev) { __ckSolo.push(ev.data) };\
         chrome.webview.addEventListener('message', __ckFn);\
         return 1 })()",
    );
    host.push_host(r#"{"t":"ping"}"#);
    js(&host, "chrome.webview.removeEventListener('message', __ckFn)");
    host.push_host(r#"{"t":"pong"}"#);
    let solo = js(&host, "__ckSolo.length");
    r.ok("退订生效（只收 1 条）", solo == "1", &solo);

    r.ok("VLINE 全局存在", js(&host, "typeof VLINE") == "object", js(&host, "typeof VLINE"));
    r.ok(
        "VLINE.pushHost 存在",
        js(&host, "typeof VLINE.pushHost") == "function",
        js(&host, "typeof VLINE.pushHost"),
    );
    r.ok(
        "VLINE.takeOutbound 存在",
        js(&host, "typeof VLINE.takeOutbound") == "function",
        js(&host, "typeof VLINE.takeOutbound"),
    );

    r.finish("桥通道预检")
}

pub fn app(repo: &Repo) -> i32 {
    let mut r = Rep::new("真实 App.vue 整壳验收");
    let mut m = match Mount::with_kernel(repo, APP_FULL_BUNDLE, "{}") {
        Ok(m) => {
            r.ok("bundle 装载无异常", true, "");
            m
        }
        Err(e) => {
            r.ok("bundle 装载无异常", false, &e);
            return r.finish("App.vue 整壳验收");
        }
    };
    r.ok("mount 产出 ops", m.ops_len() > 0, format!("len={}", m.ops_len()));

    for (name, class) in [
        ("产出 app-shell 根", "app-shell"),
        ("产出 menubar（真实 MenuBar）", "menubar"),
        ("产出 statusbar", "statusbar"),
        ("产出 titlebar 结构", "titlebar"),
    ] {
        let hit = m.tree.find_by_class(class);
        r.ok(name, hit.is_some(), format!("class .{class} 未入树（节点数={}）", m.tree.alive()));
    }

    m.settle(4);
    let diag = m.host.diag();
    println!("  diag: {diag}");
    r.ok("渲染无 error", diag_key(&diag, "error") == "\"\"", diag_key(&diag, "error"));
    r.ok("渲染无 warn", diag_key(&diag, "warn") == "\"\"", diag_key(&diag, "warn"));

    let out = m.host.take_outbound();
    let types: Vec<String> = out
        .iter()
        .filter_map(|s| json_field(s, "t").and_then(|v| v.as_str().map(String::from)))
        .collect();
    println!("  出站消息: {}", types.join(","));
    r.ok(
        "App.vue 发出 ready（两段式 ready 生效）",
        types.iter().any(|t| t == "ready"),
        format!("types={}", types.join(",")),
    );

    let count = m.probe("count");
    r.ok("真实 documents store 可访问", probe_count(&count).is_some(), &count);
    let theme = m.probe("theme");
    r.ok("真实 settings store 可访问", theme_valid(&theme), format!("theme={theme}"));

    let payload = serde_json::json!({
        "t": "fileOpened",
        "path": "C:\\demo\\hello.txt",
        "text": "第一行\n第二行",
        "encoding": "UTF-8",
        "format": "纯文本",
        "bom": false,
        "dirty": false,
    })
    .to_string();
    let res = m.call("openFromHost", &payload);
    r.ok("openFromHost 受理", res == "ok", &res);
    m.settle(6);
    let after_raw = m.probe("count");
    r.ok(
        "真实 store 标签增加",
        probe_count(&after_raw).map_or(false, |n| n >= 1),
        format!("count={after_raw}"),
    );
    let ops = m.sync();
    r.ok("store 变更驱动整壳重渲染", ops > 0, format!("ops len={ops}"));

    r.finish("App.vue 整壳验收")
}

pub fn chrome(repo: &Repo) -> i32 {
    let mut r = Rep::new("真实 chrome 三件套装载验收");
    let mut m = match Mount::with_kernel(repo, CHROME_BUNDLE, r#"{"scale":1}"#) {
        Ok(m) => {
            r.ok("bundle 装载无异常", true, "");
            m
        }
        Err(e) => {
            r.ok("bundle 装载无异常", false, &e);
            return r.finish("chrome 验收");
        }
    };
    r.ok("mount 产出 ops", m.ops_len() > 0, format!("len={}", m.ops_len()));

    for (tag, name) in [
        ("menubar", "产出 menubar tag"),
        ("tabbar", "产出 tabbar tag"),
        ("statusbar", "产出 statusbar tag"),
        ("editorarea", "产出 editorarea tag"),
    ] {
        r.ok(name, m.tree.find_by_tag(tag).is_some(), format!("tag <{tag}> 未入树"));
    }

    let diag = m.host.diag();
    println!("  diag: {diag}");
    r.ok("渲染无 error", diag_clean(&diag), diag_key(&diag, "error"));
    r.ok("渲染无 warn", diag_clean(&diag), diag_key(&diag, "warn"));

    let count = m.probe("count");
    r.ok("真实 documents store 可访问", probe_count(&count).is_some(), &count);
    let theme = m.probe("theme");
    r.ok("真实 settings store 可访问", theme_valid(&theme), format!("theme={theme}"));

    let before = probe_count(&count);
    m.probe("newTab");
    m.settle(6);
    let after = probe_count(&m.probe("count"));
    r.ok(
        "真实 store newTab 生效",
        matches!(before.zip(after), Some((b, a)) if a == b + 1),
        format!("before={before:?} after={after:?}"),
    );
    let ops = m.sync();
    r.ok("store 变更驱动 chrome 重渲染", ops > 0, format!("ops len={ops}"));

    let ids = m.created_ids();
    let mut tapped = 0usize;
    let mut errored = String::new();
    for id in ids.into_iter().take(40) {
        let ev = format!("VLINE.tap({id}, JSON.stringify({{type:'click',x:0,y:0}}))");
        let got = js(&m.host, &ev);
        match got.parse::<usize>() {
            Ok(n) => tapped += n,
            Err(_) => {
                errored = got;
                break;
            }
        }
    }
    m.settle(4);
    r.ok("节点 tap 有 handler 可触发", tapped > 0, format!("tapped={tapped} {errored}"));
    let d2 = m.host.diag();
    r.ok("tap 后无 error", diag_clean(&d2), diag_key(&d2, "error"));

    chrome_survey(repo, &mut r);
    r.finish("chrome 验收")
}

fn chrome_survey(repo: &Repo, r: &mut Rep) {
    const COMPONENTS: [&str; 3] = ["MenuBar.vue", "TabBar.vue", "StatusBar.vue"];
    const PATS: [&str; 15] = [
        "document.", "window.", "localStorage", "navigator.", "addEventListener",
        "getBoundingClientRect", "setTimeout", "setInterval", "requestAnimationFrame",
        "clipboard", "scrollTo", "scrollLeft", "ResizeObserver", "matchMedia", "fetch(",
    ];
    let mut joined = String::new();
    let mut sources: Vec<String> = Vec::new();
    let mut unread: Vec<String> = Vec::new();
    for c in COMPONENTS {
        let p = repo.ui_src.join("components").join(c);
        match super::read_lenient(&p) {
            Ok(s) => {
                joined.push_str(&s);
                joined.push('\n');
                sources.push(s);
            }
            Err(e) => unread.push(format!("{} {e}", p.display())),
        }
    }
    println!("\n== 三件套依赖的浏览器 API（shim 覆盖清单）==");
    if unread.is_empty() {
        for pat in PATS {
            let n = joined.matches(pat).count();
            if n > 0 {
                r.note(format!("{:<24} x{n}", pat));
            }
        }
    } else {
        r.note(format!(
            "未统计（读三件套源码失败：{}）——不含结论，勿当「无依赖」引用",
            unread.join(" / ")
        ));
    }
    println!("\n== 三件套间接引入的 store / 模块 ==");
    let mut deps: Vec<String> = Vec::new();
    for src in &sources {
        let mut rest = src.as_str();
        while let Some(i) = rest.find("from '") {
            rest = &rest[i + 6..];
            let Some(j) = rest.find('\'') else { break };
            let dep = &rest[..j];
            rest = &rest[j..];
            if let Some(d) = dep.strip_prefix('.') {
                let d = d.strip_suffix("/index").unwrap_or(d);
                let d = format!(".{d}");
                if !deps.contains(&d) {
                    deps.push(d);
                }
            }
        }
    }
    deps.sort();
    for d in deps {
        r.note(d);
    }
}

pub fn kernel(repo: &Repo) -> i32 {
    let mut r = Rep::new("内核桥预检（退化路径 + 真内核链路）");
    let open_payload = serde_json::json!({
        "t": "fileOpened", "path": "C:\\demo\\k.txt", "text": "甲\n乙\n丙",
        "encoding": "UTF-8", "format": "纯文本", "bom": false, "dirty": false,
    })
    .to_string();

    let mut degraded = match Mount::degraded(repo, APP_FULL_BUNDLE, "{}") {
        Ok(m) => {
            r.ok("无 __kb 时 mount 不崩", m.ops_len() > 0, format!("ops len={}", m.ops_len()));
            m
        }
        Err(e) => {
            r.ok("无 __kb 时 mount 不崩", false, &e);
            return r.finish("内核桥预检");
        }
    };
    degraded.settle(4);
    let diag = degraded.host.diag();
    r.ok("无 __kb 时无 error", diag_clean(&diag), diag_key(&diag, "error"));
    let res = degraded.call("openFromHost", &open_payload);
    r.ok("openFromHost 受理（退化路径）", res == "ok", &res);
    degraded.settle(6);
    let count = degraded.probe("count");
    r.ok(
        "标签建立（退化路径）",
        probe_count(&count).map_or(false, |n| n >= 1),
        format!("count={count}"),
    );
    let shim = degraded.diag_value("__editorShimDiag()");
    println!("  shim diag: {shim}");
    r.ok(
        "无 __kb 时 hasKb=false（退化标志正确）",
        json_field(&shim, "hasKb").and_then(|v| v.as_bool()) == Some(false),
        &shim,
    );
    r.ok(
        "退化路径 JS 内存表接管（kernel=null）",
        json_field(&shim, "kernel").map(|v| v.is_null()).unwrap_or(false),
        &shim,
    );
    let text = degraded.probe("activeText");
    r.ok("退化路径 model 读写往返", text == "甲\n乙\n丙", format!("text={text:?}"));

    let mut real = match Mount::with_kernel(repo, APP_FULL_BUNDLE, "{}") {
        Ok(m) => {
            r.ok("有 __kb 时 mount 不崩", m.ops_len() > 0, format!("ops len={}", m.ops_len()));
            m
        }
        Err(e) => {
            r.ok("有 __kb 时 mount 不崩", false, &e);
            return r.finish("内核桥预检");
        }
    };
    let shim2 = real.diag_value("__editorShimDiag()");
    r.ok(
        "有 __kb 时 hasKb=true",
        json_field(&shim2, "hasKb").and_then(|v| v.as_bool()) == Some(true),
        &shim2,
    );
    let res = real.call("openFromHost", &open_payload);
    r.ok("openFromHost 受理（真内核）", res == "ok", &res);
    real.settle(6);
    let _ = real.sync();
    let live = real.host.kernel().borrow().live_count();
    r.ok("文本落在 Rust 内核", live >= 1, format!("kernel live={live}"));
    let kernel_stats = real.probe("kernelStats");
    r.ok(
        "shim 侧内核账目对账（kernelStats.live>=1）",
        json_field(&kernel_stats, "live")
            .and_then(|v| v.as_i64())
            .map(|v| v >= 1)
            .unwrap_or(false),
        format!("stats={kernel_stats} live={live}"),
    );
    let text = real.probe("activeText");
    r.ok(
        "model.getValue 读回 Rust rope 全文",
        text == "甲\n乙\n丙",
        format!("text={text:?}"),
    );

    r.finish("内核桥预检")
}

pub fn stores(repo: &Repo) -> i32 {
    let mut r = Rep::new("真实 documents store 装载与驱动");
    let mut m = match Mount::with_kernel(repo, APP_FULL_BUNDLE, "{}") {
        Ok(m) => {
            r.ok("bundle 装载无异常", true, "");
            m
        }
        Err(e) => {
            r.ok("bundle 装载无异常", false, &e);
            return r.finish("store 装载预检");
        }
    };
    let shim = m.diag_value("__editorShimDiag()");
    r.ok(
        "editor shim 已安装",
        json_field(&shim, "installed").and_then(|v| v.as_bool()) == Some(true),
        &shim,
    );
    r.ok(
        "localStorage 已提供",
        js(&m.host, "typeof localStorage !== 'undefined' && localStorage !== null") == "true",
        js(&m.host, "typeof localStorage"),
    );
    let count = m.probe("count");
    r.ok("useDocuments() 返回 store", probe_count(&count).is_some(), &count);

    let before = probe_count(&count);
    m.probe("newTab");
    m.settle(6);
    let after = probe_count(&m.probe("count"));
    r.ok(
        "newTab() 增加标签",
        matches!(before.zip(after), Some((b, a)) if a == b + 1),
        format!("before={before:?} after={after:?}"),
    );
    let active = m.probe("active");
    r.ok(
        "activeTab 可用",
        json_field(&active, "id").map(|v| !v.is_null()).unwrap_or(false),
        format!("active={active}"),
    );
    let active_id = json_field(&active, "id").filter(|v| !v.is_null());
    r.ok(
        "activeIndex 可用",
        json_field(&active, "index").and_then(|v| v.as_i64()).is_some(),
        format!("active={active}"),
    );
    let has_model = m.probe("hasModel");
    r.ok("model 经 shim 建立", has_model == "true", &has_model);
    let val = m.probe("activeText");
    r.ok("model.getValue() 往返", probe_string(&val), format!("value={val:?}"));

    let write = serde_json::json!({ "op": "setValue", "text": "第一行\n第二行\n第三行" }).to_string();
    let res = m.call("probeWrite", &write);
    r.ok("setValue 受理", res == "ok", &res);
    m.settle(2);
    let live = m.host.kernel().borrow().live_count();
    r.ok("setValue 落到 kernel（Rust rope 活跃句柄）", live >= 1, format!("live={live}"));
    let text = m.probe("activeText");
    r.ok(
        "kernel 持住注入文本",
        text == "第一行\n第二行\n第三行",
        format!("text={text:?}"),
    );
    let lines = m.probe("modelLines");
    r.ok("getLineCount 正确 (3)", lines == "3", format!("got={lines}"));
    let l2 = m.probe("modelLine:2");
    r.ok("getLineContent(2) 正确", l2 == "第二行", format!("got={l2}"));

    let tabs = m.probe("tabs");
    let dirty = active_id.as_ref().and_then(|id| tab_dirty(&tabs, id));
    r.ok(
        "setValue 使标签置脏",
        dirty == Some(true),
        format!("active_id={active_id:?} tabs={tabs}"),
    );

    let before_close = probe_count(&m.probe("count"));
    let live_before = m.host.kernel().borrow().live_count();
    let none = m.probe("msgState");
    r.ok("关闭前无遗留弹窗", none == "null", format!("msgState={none}"));
    m.probe("closeActive");
    let req = m.probe("msgState");
    let is_close_confirm = json_field(&req, "isConfirm").and_then(|v| v.as_bool()) == Some(true)
        && json_field(&req, "danger").and_then(|v| v.as_bool()) == Some(true);
    r.ok("closeTab() 进入关闭确认", is_close_confirm, format!("req={req}"));
    let settle = m.probe("settleMsgYes");
    r.ok("settleMsgBox 可调用", settle == "ok", &settle);
    m.settle(8);
    let cleared = m.probe("msgState");
    r.ok("关闭确认已结算", cleared == "null", format!("msgState={cleared}"));
    let after_close = probe_count(&m.probe("count"));
    r.ok(
        "closeTab() 减少标签",
        matches!(before_close.zip(after_close), Some((b, a)) if a + 1 == b),
        format!("before={before_close:?} after={after_close:?}"),
    );
    let live_after = m.host.kernel().borrow().live_count();
    r.ok(
        "closeTab() dispose 清 kernel",
        live_after == live_before.saturating_sub(1),
        format!("live {live_before} → {live_after}"),
    );
    let diag = m.host.diag();
    println!("\n  shim diag: {}", m.diag_value("__editorShimDiag()"));
    r.ok("全链无渲染错误", diag_clean(&diag), diag_key(&diag, "error"));

    stores_survey(repo, &mut r);
    r.finish("store 装载预检")
}

fn stores_survey(repo: &Repo, r: &mut Rep) {
    let p = repo.ui_src.join("stores").join("documents.ts");
    let src = match super::read_lenient(&p) {
        Ok(s) => s,
        Err(e) => {
            println!("\n-- documents.ts 浏览器 API 依赖 --");
            r.note(format!(
                "未统计（读 documents.ts 失败：{e}）——不含结论，勿当「无依赖」引用"
            ));
            return;
        }
    };
    println!("\n-- documents.ts 浏览器 API 依赖 --");
    for api in [
        "document.", "window.", "localStorage", "new Worker", "URL.createObjectURL", "fetch(",
    ] {
        let n = src.matches(api).count();
        r.note(format!("  {}  {api}  x{n}", if n > 0 { "YES" } else { "no " }));
    }
    println!("\n-- documents.ts 编辑器 API 依赖 --");
    for api in [
        "pushEditOperations", "getLineChanges", "onDidChangeContent", "deltaDecorations",
        "setValue", "createModel", "editorApi",
    ] {
        let n = src.matches(api).count();
        r.note(format!("  {}  {api}  x{n}", if n > 0 { "YES" } else { "no " }));
    }
}

pub fn run(repo: &Repo, which: &str) -> i32 {
    match which {
        "check-bridge" => bridge(repo),
        "check-app" => app(repo),
        "check-chrome" => chrome(repo),
        "check-kernel" => kernel(repo),
        "check-stores" => stores(repo),
        other => super::fail(format!("✗ 未知装载预检面 {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> Repo {
        Repo::discover(Some(env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn created_ids_reads_only_create_ops() {
        let raw = format!(
            "c{F}7{F}div{S}p{F}7{F}class{F}menubar{S}c{F}8{F}span{S}s{F}8{F}文件{S}t{F}7",
            F = FIELD_SEP,
            S = OP_SEP,
        );
        assert_eq!(created_ids(&raw), vec![7, 8]);
    }

    #[test]
    fn created_ids_ignores_unparsable_id() {
        let raw = format!("c{F}x{F}div{S}c{F}3{F}div", F = FIELD_SEP, S = OP_SEP);
        assert_eq!(created_ids(&raw), vec![3]);
    }

    #[test]
    fn diag_clean_requires_both_channels_empty() {
        assert!(diag_clean(r#"{"error":"","warn":"","count":2}"#));
        assert!(!diag_clean(r#"{"error":"boom","warn":""}"#));
        assert!(!diag_clean(r#"{"error":"","warn":"v-if keyed"}"#));
        assert!(!diag_clean("(不可解析)"));
    }

    #[test]
    fn diag_key_falls_back_to_raw_string_when_unparsable() {
        assert_eq!(diag_key("not-json", "error"), "(diag 不可解析: not-json)");
    }

    #[test]
    fn json_str_escapes_windows_backslash_for_js_literal() {
        assert_eq!(json_str("C:\\demo\\k.txt"), "\"C:\\\\demo\\\\k.txt\"");
    }

    #[test]
    fn guard_turns_a_load_panic_into_a_string_not_a_traceback() {
        let e = guard(|| panic!("eval vline bundle: [Exception] Error: boom")).unwrap_err();
        assert!(e.starts_with("eval vline bundle:"), "{e}");
    }

    #[test]
    fn probe_readings_reject_the_missing_seam_line_shapes() {
        assert_eq!(probe_count("3"), Some(3));
        assert_eq!(probe_count("null"), None);
        assert_eq!(probe_count("EVAL_ERR [Object] TypeError: x"), None);
        assert_eq!(probe_count("undefined"), None);
        assert!(probe_string(""));
        assert!(probe_string("第一行\n第二行"));
        assert!(!probe_string("null"));
        assert!(!probe_string("EVAL_ERR [Object] TypeError: docs is undefined"));
        assert!(!theme_valid("undefined"));
        assert!(!theme_valid("EVAL_ERR [Object] TypeError: settings is undefined"));
        assert!(theme_valid("green"));
    }

    #[test]
    fn tab_dirty_matches_by_id_not_by_position() {
        let tabs = r#"[{"id":1,"title":"a","dirty":false},{"id":2,"title":"b","dirty":true}]"#;
        assert_eq!(tab_dirty(tabs, &serde_json::json!(2)), Some(true));
        assert_eq!(tab_dirty(tabs, &serde_json::json!(1)), Some(false));
        assert_eq!(tab_dirty(tabs, &serde_json::json!(9)), None);
        assert_eq!(tab_dirty("not-json", &serde_json::json!(1)), None);
    }

    #[test]
    fn bundle_paths_are_resolved_against_target_bundles() {
        let r = repo();
        let p = bundle_path(&r, "definitely-not-a-bundle.cjs");
        let e = p.unwrap_err();
        assert!(e.contains("definitely-not-a-bundle.cjs"), "{e}");
        assert!(e.contains("build-ui"), "{e}");
        assert!(bundle_path(&r, APP_FULL_BUNDLE).is_ok() || !r.bundles.join(APP_FULL_BUNDLE).exists());
    }
}
