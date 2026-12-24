//! CrabPad 应用命令行入口。所有窗口模式一律经 SDK `AppHost` 启动，仅加载单一标准 `app.cjs`。
use super::*;

const USAGE: &str = "用法：crabpad [文件] | --file <文件> | --app-full | \
--shot-app-full <目录> [--diag-frame] | --shot-m5 <路径> [--file … --top … --dpi …] | \
--bench | --bench-m5 | --fonts";

pub fn run() {
    let mut bench = false;
    let mut fonts_diag = false;
    let mut dpi_arg: Option<f32> = None;
    let mut shot_m5: Option<String> = None;
    let mut bench_m5 = false;
    let mut file_arg: Option<String> = None;
    let mut top_arg: Option<usize> = None;
    let mut app_mode = false;
    let mut shot_app: Option<String> = None;
    let mut diag_frame = false;
    let mut unknown = Vec::new();
    let bare_launch = std::env::args().skip(1).all(|a| !a.starts_with('-'));
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--app-full" || a == "--app" {
            app_mode = true;
        } else if a == "--shot-app-full" {
            shot_app = args.next();
            app_mode = true;
        } else if a == "--diag-frame" {
            diag_frame = true;
            app_mode = true;
        } else if a == "--shot-m5" {
            shot_m5 = args.next();
        } else if a == "--bench-m5" {
            bench_m5 = true;
        } else if a == "--file" {
            file_arg = args.next();
        } else if a == "--top" {
            top_arg = args.next().and_then(|v| v.parse().ok());
        } else if a == "--bench" {
            bench = true;
        } else if a == "--fonts" {
            fonts_diag = true;
        } else if a == "--dpi" {
            dpi_arg = args.next().and_then(|v| v.parse().ok());
        } else if a.starts_with('-') {
            unknown.push(a);
        } else if file_arg.is_none() {
            file_arg = Some(a);
        }
    }
    if !unknown.is_empty() {
        eprintln!("crabpad: 无法识别的旗标 {}", unknown.join(" "));
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    crate::render::image::set_roots(crate::render::image::Roots {
        data_root: crate::appstore::data_root(),
        exe_dir: crate::appstore::exe_dir(),
    });
    let diagnostic_mode = bench || bench_m5 || shot_m5.is_some() || fonts_diag;
    if !app_mode && (bare_launch || (file_arg.is_some() && !diagnostic_mode)) {
        app_mode = true;
    }
    if bench {
        bench_v2();
        return;
    }
    if bench_m5 {
        bench_m5_run(file_arg.as_deref());
        return;
    }
    if app_mode {
        let shot = shot_app.take();
        if let Some(f) = file_arg.as_ref() {
            crate::appshell::set_startup_file(f.clone());
        }
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .name("crabpad-app".into())
            .spawn(move || crate::appshell::run_app(shot, diag_frame))
            .expect("spawn crabpad-app thread")
            .join()
            .expect("crabpad-app thread panic");
        return;
    }
    if let Some(path) = shot_m5.as_deref() {
        shot_m5_run(path, file_arg.as_deref(), top_arg, dpi_arg.unwrap_or(1.0));
        return;
    }
    if fonts_diag {
        let mut font = FontSystem::new();
        let bundled = load_bundled_fonts(&mut font);
        let db = font.db();
        let mut fams: Vec<String> = db
            .faces()
            .filter_map(|f| f.families.first().map(|(name, _)| name.clone()))
            .collect();
        fams.sort();
        let families = fams.len();
        fams.dedup();
        println!(
            "fonts: faces={} families={} (dedup {}) bundled_loaded={bundled}",
            db.faces().count(),
            families,
            fams.len()
        );
        for f in fams.iter().filter(|f| {
            ["YaHei", "SimSun", "SimHei", "KaiTi", "Noto", "Source Han", "苹", "宋", "雅", "黑"]
                .iter()
                .any(|k| f.contains(k))
        }) {
            println!("fonts: cjk-candidate {f}");
        }
        std::process::exit(0);
    }
    eprintln!("crabpad: 没有可执行的模式");
    eprintln!("{USAGE}");
    std::process::exit(2);
}
