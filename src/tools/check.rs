//! 第十五批 D：`tools/check-*.cjs` 的宿主档（装载预检从 Node V8 搬进真实 QuickJS）。
//!
//! **为什么值得搬**：这六个探针验的是「真实 Vue 组件树能否在宿主里装载、驱动、
//! 回流事件」，而宿主跑的是 **QuickJS 不是 V8**。Node 档一直是「近似替身」——
//! `check-ui.cjs` 的头注释自己就写着「QuickJS 腿只差引擎差异，Rust 侧 --shot-ui
//! 才是权威冒烟」。搬进 `VlineHost` 后替身消失，且与产品共用同一份装载代码
//! （`install_kernel_bridge` / host-shims / ops 契约），不存在「预检绿、真机红」的
//! 两套环境差。
//!
//! 形态：`crabpad-tools check-<面>` 五个子命令（`check-ui` 不在此列——它的四条
//! 场景判据已被 `--shot-ui` 场景表逐条覆盖并更强，见第十五批 D 记录）。
//! 输出行与终态串照抄 `.cjs`（`  PASS  名称` / `  FAIL  名称 — 归因` /
//! `xxx PASS`），退出码同口径（0=全绿，1=有 FAIL）——`tools/verify.cjs` 按退出码收口。
//!
//! **FAIL 必须自带归因**（第十三批同族教训）：每个判据的 detail 带上采样真值，
//! 一次红能自己回答「哪条判据、什么值」，不让人整轮丢弃。
//!
//! 零新增依赖：只用 crate 已有的 `rquickjs`（经 `crate::vline::host`）与 `serde_json`。

use std::any::Any;
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;

use crate::vline::host::VlineHost;
use crate::vline::tree::{FIELD_SEP, OP_SEP};
use crate::vline::{parse_ops, Tree};

use super::Repo;

// —— 装载面（三个真实 bundle，均为 `node tools/build-ui.cjs` 产物）——
const APP_BUNDLE: &str = "app-bundle.cjs";
const APP_FULL_BUNDLE: &str = "app-full-bundle.cjs";
const CHROME_BUNDLE: &str = "chrome-bundle.cjs";

/// 一次装载预检的账目：逐条 PASS/FAIL 打印 + 终态退出码。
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

    /// 只打印、不进账目（依赖面 survey 用：那张表回答「shim 为什么要覆盖这些面」，
    /// 不是今天过没过——它的任何缺失都不得改变终态与退出码）。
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

/// 装载一次 bundle 后需要的全部通道：宿主 + 由 ops 建起的控件树。
///
/// 这里不直接用 `VlineApp`：它把首帧 ops 吞进 replay，而预检的「mount 产出 ops
/// （len>0）」「节点 tap」两条判据要看原始串。树与 ops 在此各留一份，解析仍走
/// 产品同一套 `parse_ops`/`Tree::replay`。
struct Mount {
    host: VlineHost,
    tree: Tree,
    /// 最近一次消费的原始 ops 串（首帧 = mount，其后 = sync）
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

    /// 泵一拍（等价 `.cjs` 的 `await tick()`）：Vue 的响应式重渲染排在微任务里，
    /// 不泵则 store 改了、树不动。多泵几次让 Promise 链（如 closeTab 的确认结算）走完。
    fn settle(&mut self, times: usize) {
        for _ in 0..times {
            if self.host.drain_jobs() == 0 {
                break;
            }
        }
    }

    /// 取增量 ops 并回放到树，返回原始串长度（「store 变更驱动重渲染」的读数）。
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

    /// 调 `VLINE.<name>(arg)` 并取回 String 返回值（含微任务泵）。
    fn call(&mut self, name: &str, arg: &str) -> String {
        js(&self.host, &format!("VLINE.{name}({})", json_str(arg)))
    }

    fn diag_value(&mut self, expr: &str) -> String {
        js(&self.host, expr)
    }

    /// 最近一批 ops 里新建的节点 id（`.cjs` 逐节点 tap 用的那张表）。
    fn created_ids(&self) -> Vec<u32> {
        created_ids(&self.last_raw)
    }
}

pub(crate) fn bundle_path(repo: &Repo, name: &str) -> Result<PathBuf, String> {
    let p = repo.bundles.join(name);
    if p.is_file() {
        Ok(p)
    } else {
        Err(format!("{name} 缺失（先跑 node tools/build-ui.cjs）：{}", p.display()))
    }
}

/// 在真实 QuickJS 里求一个表达式并取 String。
///
/// 两条 host.rs 血训在此落地：① JS 返回值必须按 String 收（`FromJs` 对非预期类型
/// 直接 panic），故统一 `String(expr)` 包一层；② `ctx.with` 闭包存活期 runtime 处于
/// 活动状态，闭包内泵微任务会 RefCell 重入 panic——所以泵放在闭包**之后**。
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

/// 把 Rust 串变成 JS 字面量（JSON 转义正好是 JS 接受的子集，省一遍手写转义）。
fn json_str(s: &str) -> String {
    serde_json::Value::String(s.to_string()).to_string()
}

/// 装载类调用（bundle eval / mount）的 panic 兜底。
///
/// `VlineHost` 的装载路径以 `panic!` 报错（产品里崩=该重启，是对的），但预检工具
/// 必须把它折成一条 `FAIL` + 退出码 1——否则「bundle 坏了」表现为 Rust 栈回溯，
/// 而闸门只看到非零退出，等于没有归因。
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

/// `diag()` JSON 串里取一个键（取不到 → 原串，让 FAIL 行带上可复盘的真值）。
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

/// 按标签 **id** 取 dirty 位（`probeStore('tabs')` 是数组，`Value::get(&str)` 只认对象键）。
///
/// 定位用 id 而不是下标 0：整壳装载后活动标签未必是第一枚（会话恢复/新建顺序都会动），
/// 按下标取会把「别的标签的脏位」读成本判据真值——红的时候看不出是取错了对象。
/// id 在真实 store 里是 number（`DocTab.id`），故按 `Value` 等值比对而非转字符串。
fn tab_dirty(tabs: &str, id: &serde_json::Value) -> Option<bool> {
    let arr = serde_json::from_str::<Vec<serde_json::Value>>(tabs).ok()?;
    arr.iter()
        .find(|t| t.get("id") == Some(id))
        .and_then(|t| t.get("dirty").and_then(|v| v.as_bool()))
}

/// 探针返回值必须是**可用的读数**，不是「没报错」。
///
/// 血训（第十五批 D 等价性对账）：`!s.starts_with("ERR")` 会放过 `js()` 的求值失败
/// 串——它以 `EVAL_ERR` 开头（`probeStore` 这个键整个不存在时就是这种线形），
/// 于是「store 可访问」在探针缺席时仍然绿。改成按判据真正要的形状收口。
fn probe_count(s: &str) -> Option<usize> {
    s.parse::<usize>().ok()
}

/// 「探针拿到一个字符串值」口径：挡掉两种缺件线形——`EVAL_ERR…`（表达式求值失败）
/// 与 `'null'`（`probeStore` 的 default 分支 = 键根本不存在）。
///
/// 不能按「非空」判：`activeText` 的合法值就是空串（`newTab()` 建的标签本就无文本），
/// 把「空」当失败会让人改用假种子文本来哄过闸门。
fn probe_string(s: &str) -> bool {
    s != "null" && !s.starts_with("EVAL_ERR")
}

/// `probeStore('theme')` 的真值口径：合法主题名（`String(...)` 兜住了 undefined，
/// 所以只看「非空」会把求值失败与 `undefined` 都放过去）。
fn theme_valid(s: &str) -> bool {
    matches!(s, "light" | "dark" | "green")
}

/// ops `c` 动作里的节点 id（`.cjs` 逐节点 tap 的那张表）。
///
/// 分隔符取自 `crate::vline::tree` 的常量而不是重打一遍字面量——ops 契约改了，
/// 预检必须跟着改，不能悄悄退化成「恒 0 个节点」。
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

// ────────────────────────── check-bridge ──────────────────────────

/// 桥通道预检（原 `tools/check-bridge.cjs`）：真实 `app-bundle.cjs` + 真实
/// `ui/src/bridge/client.ts`，验 `chrome.webview` shim 的收/发语义。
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

    // postMessage 只收对象（血训：字符串载荷会被 WebView2 再编码成 JSON 字符串，
    // 宿主 parse_inbound 白名单外静默忽略）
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

    // 入站派发（宿主回包 → 真实 addEventListener 回调）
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

    // removeEventListener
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

// ────────────────────────── check-app ──────────────────────────

/// 真实 App.vue 整壳验收（原 `tools/check-app.cjs`）：整壳装载 → 结构在场 →
/// 两段式 ready 放行 → 真实 store 被宿主回包驱动并重渲染。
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

    // 结构判据按 **class** 查（不是 ops 子串——子串会被 style/文本里的同名串蒙中）。
    // 实测整壳首帧 tag 是 div/header/nav/footer，`.app-shell` / `.menubar` /
    // `.titlebar` / `.statusbar` 才是稳定身份。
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

    // 两段式 ready 是否放行（App.vue shellReady → 出站首条 ready）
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

// ────────────────────────── check-chrome ──────────────────────────

/// 真实 chrome 三件套装载验收（原 `tools/check-chrome.cjs`）：三带 tag 契约 +
/// 真实 store 驱动 TabBar 重渲染 + 节点事件回流不报错。末尾附依赖面 survey。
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

    // chrome 三带契约：这三个 tag 是**宿主**用来推编辑器视口 rect 的锚点
    // （见 `ui/native/entries/chrome.js` 头注释），不是 CSS class——故按 tag 查。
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

    // newTab() 内部 `void appendTab(...)`，appendTab 是 async（await loadEditorApi）——
    // 标签在微任务后才出现（血训：同步断言恒假，曾致 R1-B 假失败）。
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

    // 事件回流：逐节点 tap 统计 handler 数（`.cjs` 同一张 id 表，但派发口径换成
    // 热修 §13 定稿语义——单事件 + 带坐标；`.cjs` 里那个无参 `V.tap(id)` 全量派发
    // 早已是「点哪儿都开第一个菜单」的根因，不再复刻）。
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

/// 依赖面 survey（原 `tools/probe-chrome.cjs`）：三件套直接用到哪些浏览器 API、
/// 间接引入哪些 store——`ui/src/stubs` 时代 editor-shim 头注释「设计判据（实测，
/// 非推测）」的出处。只打印、不进 failures。
fn chrome_survey(repo: &Repo, r: &mut Rep) {
    const COMPONENTS: [&str; 3] = ["MenuBar.vue", "TabBar.vue", "StatusBar.vue"];
    const PATS: [&str; 15] = [
        "document.",
        "window.",
        "localStorage",
        "navigator.",
        "addEventListener",
        "getBoundingClientRect",
        "setTimeout",
        "setInterval",
        "requestAnimationFrame",
        "clipboard",
        "scrollTo",
        "scrollLeft",
        "ResizeObserver",
        "matchMedia",
        "fetch(",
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

// ────────────────────────── check-kernel ──────────────────────────

/// 内核桥两路验收（原 `tools/check-kernel.cjs`，此处把「真内核」一路也收了）：
/// ① 无 `__kb` 时 editor-shim 必须仍能装载并建标签（退化内存表）；② 有 `__kb` 时
/// 文本必须落在 **Rust rope**（`KernelBridge`），且 shim 报 `hasKb=true`。
///
/// 原 `.cjs` 只跑①（它自己也写着「真内核链路由 Rust 侧 vline::host::tests 覆盖」），
/// 且它自带一份 JS 内存 `__kb` 假桥——那既不是退化路径也不是真内核，是第三种状态。
/// 这里用同一份产品代码走两条真路径，假桥那一档不再存在。
pub fn kernel(repo: &Repo) -> i32 {
    let mut r = Rep::new("内核桥预检（退化路径 + 真内核链路）");
    let open_payload = serde_json::json!({
        "t": "fileOpened",
        "path": "C:\\demo\\k.txt",
        "text": "甲\n乙\n丙",
        "encoding": "UTF-8",
        "format": "纯文本",
        "bom": false,
        "dirty": false,
    })
    .to_string();

    // —— ① 退化路径：装载即不注入 __kb ——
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
    // 退化路径下文本落在 JS 内存表（kernel 计数为 0，读回来仍是全文）
    r.ok(
        "退化路径 JS 内存表接管（kernel=null）",
        json_field(&shim, "kernel").map(|v| v.is_null()).unwrap_or(false),
        &shim,
    );
    let text = degraded.probe("activeText");
    r.ok("退化路径 model 读写往返", text == "甲\n乙\n丙", format!("text={text:?}"));

    // —— ② 真内核：__kb 由宿主注入，文本必须落在 Rust rope ——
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
    let live = real
        .host
        .kernel()
        .borrow()
        .live_count();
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

// ────────────────────────── check-stores ──────────────────────────

/// 真实 documents store 装载与驱动（原 `tools/check-stores.cjs`）。
///
/// 与 `.cjs` 的三点差异（都是把判据变强，没有删 criterion）：
/// ① 被测对象从「esbuild 现拼的 documents.ts 孤立探针包」换成真实整壳包——
///    同一份 `documents.ts` 源码，只是周围是产品接线（App.vue + host-shims + __kb）；
/// ② `.cjs` 自带的 **JS 内存 `__kb` 假桥**（它注释里写着「等价于 Rust rope 桥的
///    JS 侧替身」）换成真 `KernelBridge`——「setValue 落到 kernel」这条从此验的是
///    Rust rope 而不是那张 Map；
/// ③ `.cjs` 用 `beforeExit` 兜「异步驱动没跑完」——这里是顺序代码 + 显式泵，
///    跑不完会直接表现为某条 FAIL，不需要那道闸。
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

    // newTab 是 async（appendTab await loadEditorApi）→ 泵完再断言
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

    // setValue → 真 Rust 内核（.cjs 这里查的是 JS Map）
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

/// documents.ts 依赖面 survey（原 `tools/probe-stores.cjs`，editor-shim.js 头注释
/// 「设计判据（实测，非推测）」的另一半出处）。只打印、不进 failures。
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
        "document.",
        "window.",
        "localStorage",
        "new Worker",
        "URL.createObjectURL",
        "fetch(",
    ] {
        let n = src.matches(api).count();
        r.note(format!("  {}  {api}  x{n}", if n > 0 { "YES" } else { "no " }));
    }
    println!("\n-- documents.ts 编辑器 API 依赖 --");
    for api in [
        "pushEditOperations",
        "getLineChanges",
        "onDidChangeContent",
        "deltaDecorations",
        "setValue",
        "createModel",
        "editorApi",
    ] {
        let n = src.matches(api).count();
        r.note(format!("  {}  {api}  x{n}", if n > 0 { "YES" } else { "no " }));
    }
}

// ────────────────────────── 子命令入口 ──────────────────────────

/// 统一入口：`crabpad-tools check-<面>`。`which` 取子命令名，便于 usage/分派表复用。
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
        // 不可解析的 diag 必须算脏（缺判据 ≠ 判据通过）
        assert!(!diag_clean("(不可解析)"));
    }

    #[test]
    fn diag_key_falls_back_to_raw_string_when_unparsable() {
        assert_eq!(diag_key("not-json", "error"), "(diag 不可解析: not-json)");
    }

    #[test]
    fn json_str_escapes_windows_backslash_for_js_literal() {
        // openFromHost 的路径判据依赖这个：`C:\demo\k.txt` 进 JS 字面量必须双反斜杠
        assert_eq!(json_str("C:\\demo\\k.txt"), "\"C:\\\\demo\\\\k.txt\"");
    }

    #[test]
    fn guard_turns_a_load_panic_into_a_string_not_a_traceback() {
        let e = guard(|| panic!("eval vline bundle: [Exception] Error: boom")).unwrap_err();
        assert!(e.starts_with("eval vline bundle:"), "{e}");
    }

    #[test]
    fn probe_readings_reject_the_missing_seam_line_shapes() {
        // 血训：`!s.starts_with("ERR")` 让 `EVAL_ERR`（探针键不存在 → 求值失败）过关，
        // 「store 可访问」在最坏情况下仍然绿。计数与字符串两条口径各自收口。
        assert_eq!(probe_count("3"), Some(3));
        assert_eq!(probe_count("null"), None);
        assert_eq!(probe_count("EVAL_ERR [Object] TypeError: x"), None);
        assert_eq!(probe_count("undefined"), None);
        assert!(probe_string("")); // newTab 建的空标签是合法读数，不能按「非空」判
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
        // 活动标签是第二枚：按下标 0 取会读到 dirty=false，把「置脏」这条判据静默弄反
        assert_eq!(tab_dirty(tabs, &serde_json::json!(2)), Some(true));
        assert_eq!(tab_dirty(tabs, &serde_json::json!(1)), Some(false));
        // 查不到 id / 不可解析都必须返回 None（缺判据 ≠ 判据通过）
        assert_eq!(tab_dirty(tabs, &serde_json::json!(9)), None);
        assert_eq!(tab_dirty("not-json", &serde_json::json!(1)), None);
    }

    #[test]
    fn bundle_paths_are_resolved_against_target_bundles() {
        let r = repo();
        // 构建产物缺失时给出可行动的归因（而不是 panic 或被闸门吞成静默绿）
        let p = bundle_path(&r, "definitely-not-a-bundle.cjs");
        let e = p.unwrap_err();
        assert!(e.contains("definitely-not-a-bundle.cjs"), "{e}");
        assert!(e.contains("build-ui"), "{e}");
        assert!(bundle_path(&r, APP_FULL_BUNDLE).is_ok() || !r.bundles.join(APP_FULL_BUNDLE).exists());
    }
}
