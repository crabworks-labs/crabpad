//! CrabPad 宿主库面（2026-10-12 lib 化）：原 main.rs 的 20 个模块整体挂为 lib，
//! 供两类 bin 复用——`crabpad`（WebView2 主线壳，期间照常维护）与 V 线 app
//!（gui-poc path 依赖本库：桥命令派发直接消费 host/settings/session/backup/
//! plugins/assets 等宿主模块，零重写）。模块内部 `crate::` 路径语义不变。

#![allow(unsafe_op_in_unsafe_fn)]

pub mod assets;
pub mod backup;
pub mod bridge;
pub mod cache;
pub mod db;
pub mod ffi;
pub mod find;
pub mod host;
pub mod http;
pub mod lang;
pub mod meeting;
pub mod meeting_asr_local;
pub mod meeting_audio;
pub mod meeting_host;
pub mod meminfo;
pub mod plugins;
pub mod session;
pub mod settings;
pub mod single_instance;
pub mod webhost;

// —— 壳层共享项（原 main.rs 静态；lib 化下沉，两个 bin 各自消费/安装钩子）——

/// 运行期设置（UI 线程独占；启动加载，关闭/更新时落盘）
pub static SETTINGS: std::sync::Mutex<Option<settings::Settings>> = std::sync::Mutex::new(None);

/// WebHost 是否就绪：false 期间主壳 WM_PAINT 自绘「启动中」占位；
/// single_instance 接收臂判定转发路径（直开 vs 暂存）
pub static WEBHOST_READY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

type PostHook = std::sync::OnceLock<Box<dyn Fn(String) + Send + Sync>>;
static POST_TO_UI_HOOK: PostHook = PostHook::new();

/// 安装「后台线程 → UI 线程」投递通道（主壳 = WM_APP 队列；V 线 app = 直派）。
/// 必须在桥回调/后台线程启动前安装。
pub fn set_post_to_ui_hook(f: impl Fn(String) + Send + Sync + 'static) {
    let _ = POST_TO_UI_HOOK.set(Box::new(f));
}

/// 后台线程投递回包（lib 模块统一出口；未装钩子 = 静默丢弃）
pub fn post_to_ui(json: String) {
    if let Some(f) = POST_TO_UI_HOOK.get() {
        f(json);
    }
}

type DropHook = std::sync::OnceLock<Box<dyn Fn(Vec<String>) + Send + Sync>>;
static OPEN_DROPPED_HOOK: DropHook = DropHook::new();

/// 安装文件拖放/单实例转发共用的打开入口（主壳 = spawn_bg + FILE_OPEN_LOCK + flow_open）
pub fn set_open_dropped_hook(f: impl Fn(Vec<String>) + Send + Sync + 'static) {
    let _ = OPEN_DROPPED_HOOK.set(Box::new(f));
}

/// 拖放/单实例转发打开（未装钩子 = 静默丢弃）
pub fn open_dropped_files(paths: Vec<String>) {
    if let Some(f) = OPEN_DROPPED_HOOK.get() {
        f(paths);
    }
}
