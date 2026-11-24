//! 产品命令行入口；旗标优先级、裸路径关联与退出行为保持不变。
use super::*;

pub fn run() {
    let mut shot: Option<String> = None;
    let mut mem_mode = false;
    let mut bench = false;
    let mut fonts_diag = false;
    let mut controls_shot = false;
    let mut lines_arg: Option<usize> = None;
    let mut dpi_arg: Option<f32> = None;
    let mut shot_m5: Option<String> = None;
    let mut bench_m5 = false;
    let mut file_arg: Option<String> = None;
    let mut top_arg: Option<usize> = None;
    let mut shot_vline: Option<String> = None;
    let mut vline_mode = false;
    let mut vline_ui_component: Option<String> = None;
    let mut shot_mbox: Option<String> = None;
    let mut shot_ui: Option<String> = None;
    let mut layout_json: Option<String> = None;
    let mut layout_case = String::new();
    let mut layout_run = String::new();
    let mut layout_source = String::new();
    let mut layout_width = 0u32;
    let mut layout_height = 0u32;
    let mut app_mode = false;
    let mut shot_app: Option<String> = None;
    let mut diag_frame = false;
    let mut chrome_mode = 0u8;
    let mut write_manifest: Option<String> = None;
    let mut build_id_arg: Option<String> = None;
    let mut generated_at_arg: Option<String> = None;
    let bare_launch = std::env::args().skip(1).all(|a| !a.starts_with('-'));
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--shot" {
            shot = args.next();
        } else if a == "--app" {
            app_mode = true;
        } else if a == "--shot-app" {
            shot_app = args.next();
            app_mode = true;
        } else if a == "--chrome-real" {
            chrome_mode = 1;
            app_mode = true;
        } else if a == "--shot-chrome" {
            shot_app = args.next();
            chrome_mode = 1;
            app_mode = true;
        } else if a == "--app-full" {
            chrome_mode = 2;
            app_mode = true;
        } else if a == "--shot-app-full" {
            shot_app = args.next();
            chrome_mode = 2;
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
        } else if a == "--mem" {
            mem_mode = true;
        } else if a == "--bench" {
            bench = true;
        } else if a == "--fonts" {
            fonts_diag = true;
        } else if a == "--controls" {
            controls_shot = true;
        } else if a == "--lines" {
            lines_arg = args.next().and_then(|v| v.parse().ok());
        } else if a == "--dpi" {
            dpi_arg = args.next().and_then(|v| v.parse().ok());
        } else if a == "--shot-vline" {
            shot_vline = args.next();
        } else if a == "--shot-mbox" {
            shot_mbox = args.next();
        } else if a == "--shot-ui" {
            shot_ui = args.next();
        } else if a == "--layout-json" {
            layout_json = Some(args.next().unwrap_or_default());
        } else if a == "--layout-case" {
            layout_case = args.next().unwrap_or_default();
        } else if a == "--layout-run" {
            layout_run = args.next().unwrap_or_default();
        } else if a == "--layout-source" {
            layout_source = args.next().unwrap_or_default();
        } else if a == "--layout-width" {
            layout_width = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        } else if a == "--layout-height" {
            layout_height = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        } else if a == "--vline" {
            vline_mode = true;
        } else if a == "--vline-ui" {
            let raw = args.next().unwrap_or_else(|| "about".to_string());
            match normalize_vline_component(&raw) {
                Some(component) => vline_ui_component = Some(component.to_string()),
                None => {
                    eprintln!(
                        "未知 V 线组件 `{raw}`；可用：about、mbox、banner、fileicon、scaffold"
                    );
                    return;
                }
            }
            vline_mode = true;
        } else if a == "--write-manifest" {
            write_manifest = args.next();
        } else if a == "--build-id" {
            build_id_arg = args.next();
        } else if a == "--generated-at" {
            generated_at_arg = args.next();
        } else if !a.starts_with('-') {
            if file_arg.is_none() {
                file_arg = Some(a);
            }
        }
    }
    if let Some(dir) = write_manifest {
        let need = |name: &str, v: Option<String>| match v {
            Some(v) => v,
            None => {
                eprintln!("--write-manifest 需要同时给 {name}");
                std::process::exit(2);
            }
        };
        let build_id = need("--build-id <id>", build_id_arg);
        let generated_at = need("--generated-at <stamp>", generated_at_arg);
        match crate::asset_manifest::write_manifest(
            std::path::Path::new(&dir),
            &build_id,
            &generated_at,
        ) {
            Ok(path) => println!("manifest: saved {path}"),
            Err(e) => {
                eprintln!("manifest: 生成失败：{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    crate::render::image::set_roots(crate::render::image::Roots {
        data_root: crate::appstore::data_root(),
        exe_dir: crate::appstore::exe_dir(),
    });
    if !app_mode && bare_launch {
        app_mode = true;
        chrome_mode = 2;
    }
    if let Some(output) = layout_json {
        prepare_preview_assets();
        let dpi = dpi_arg.unwrap_or(f32::NAN);
        let result = std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .name("css-layout-matrix".into())
            .spawn(move || layout_json_run(
                &output, &layout_case, layout_width, layout_height,
                dpi, &layout_run, &layout_source,
            ))
            .map_err(|e| format!("layout thread: {e}"))
            .and_then(|thread| thread.join().map_err(|_| "layout thread panicked".to_string()))
            .and_then(|result| result);
        match result {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                eprintln!("layout-json: FAIL {error}");
                std::process::exit(1);
            }
        }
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
        let entry: fn(Option<String>, bool) = match chrome_mode {
            2 => crate::appshell::run_app_full,
            1 => crate::appshell::run_app_real_chrome,
            _ => crate::appshell::run_app,
        };
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .name("crabpad-app".into())
            .spawn(move || entry(shot, diag_frame))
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
    if let Some(path) = shot_vline {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .name("vline-shot".into())
            .spawn(move || shot_vline_run(&path))
            .expect("spawn vline-shot thread")
            .join()
            .expect("vline-shot thread panic");
        return;
    }
    if shot_mbox.is_some() || shot_ui.is_some() {
        prepare_preview_assets();
        let only: bool = shot_mbox.is_some();
        let path = shot_mbox.take().or(shot_ui).unwrap();
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .name("ui-scene-shot".into())
            .spawn(move || shot_ui_run(&path, if only { Some("mbox") } else { None }))
            .expect("spawn ui-scene-shot thread")
            .join()
            .expect("ui-scene-shot thread panic");
        return;
    }
    if vline_mode {
        let component = vline_ui_component.as_deref();
        if component.is_some() {
            prepare_preview_assets();
            let owned = component.map(|s| s.to_string());
            std::thread::Builder::new()
                .stack_size(16 * 1024 * 1024)
                .name("vline-ui-window".into())
                .spawn(move || {
                    let mut app = VlineWindowApp::new(owned.as_deref());
                    let event_loop = EventLoop::builder()
                        .with_any_thread(true)
                        .build()
                        .expect("event loop");
                    event_loop.run_app(&mut app).expect("run");
                })
                .expect("spawn vline-ui thread")
                .join()
                .expect("vline-ui thread panic");
        } else {
            let mut app = VlineWindowApp::new(None);
            let event_loop = EventLoop::new().expect("event loop");
            event_loop.run_app(&mut app).expect("run");
        }
        return;
    }
    let mut app = App::new(shot, dpi_arg, controls_shot, lines_arg);
    let event_loop = EventLoop::new().expect("event loop");
    if mem_mode {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(5));
            let mut ws = [0u64; 3];
            let mut pv = [0u64; 3];
            for i in 0..3 {
                let m = crate::mem::sample_self().expect("psapi sample");
                ws[i] = m.ws;
                pv[i] = m.priv_bytes;
                if i < 2 {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            }
            println!("{}", crate::mem::report_line(ws, pv));
            std::process::exit(0);
        });
    }
    event_loop.run_app(&mut app).expect("run");
}
