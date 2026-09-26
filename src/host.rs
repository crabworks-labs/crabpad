//! 宿主文件服务：读（编码检测）/ 写（保码写回）/ 系统对话框（rfd）/ 本地图片读取（P3 预览）
//! / 截图粘贴落盘（P3：md 目录 assets/ 下保存剪贴板图片，返回相对引用路径）
//! / 大文件流式服务（P3 Task 6：嗅探 / 行窗口读取 / 切片写回 / 流式全文查找）。
//! 桥 fileOpen/fileSave/fileSaveAs/readImage/imagePaste/readLines/writeSlice/searchFile 的纯文件层；
//! 编排（回发消息/recent 更新）在 main.rs。

use std::io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::ffi::local_timestamp;
use crate::find::{self, Condition};
use crate::lang::{self, Encoding};

/// 读取上限默认值（32MB；大文件阈值可配时由 main.rs 传入实际值）
pub(crate) const MAX_FILE_BYTES_DEFAULT: u64 = 32 * 1024 * 1024;

pub(crate) struct FileContent {
    pub text: String,
    pub encoding: String,
    pub format: String,
    /// 文件头部是否检出 BOM（读写往返的关键位：保存时按此决定是否写回 BOM）
    pub bom: bool,
}

/// 读取文件：编码自动检测 + 解码 + 格式识别（超过 max_bytes 拒绝——大文件改走只读窗口模式）
pub(crate) fn read_file_with_cap(path: &str, max_bytes: u64) -> Result<FileContent, String> {
    let p = Path::new(path);
    let meta = std::fs::metadata(p).map_err(|e| format!("无法读取: {e}"))?;
    if meta.len() > max_bytes {
        return Err(format!("文件 {}MB 超过 {}MB 上限", meta.len() / 1024 / 1024, max_bytes / 1024 / 1024));
    }
    let bytes = std::fs::read(p).map_err(|e| format!("无法读取: {e}"))?;
    let (enc, bom) = Encoding::detect(&bytes);
    let text = enc.decode(&bytes);
    let format = lang::detect(Some(p)).name();
    Ok(FileContent {
        text,
        encoding: enc.name().to_string(),
        format: format.to_string(),
        bom,
    })
}

/// 按指定编码读文件（编码转换「以…重读」；不做自动检测）：BOM 位按目标编码判定
/// （GBK 无 BOM 概念恒 false；UTF-8/UTF-16 查实际 BOM 头，decode 语义与检测通道一致——
/// 剥 BOM + lossy/兜底）；超 max_bytes 拒绝（大文件走 readLines 窗口通道，不可整体重读）
pub(crate) fn read_file_as(path: &str, encoding: &str, max_bytes: u64) -> Result<FileContent, String> {
    let enc = Encoding::from_name(encoding)
        .ok_or_else(|| format!("不支持的编码: {encoding}"))?;
    let p = Path::new(path);
    let meta = std::fs::metadata(p).map_err(|e| format!("无法读取: {e}"))?;
    if meta.len() > max_bytes {
        return Err(format!(
            "文件 {}MB 超过 {}MB 上限",
            meta.len() / 1024 / 1024,
            max_bytes / 1024 / 1024
        ));
    }
    let bytes = std::fs::read(p).map_err(|e| format!("无法读取: {e}"))?;
    let bom = match enc {
        Encoding::Utf8 => bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
        Encoding::Utf16Le => bytes.starts_with(&[0xFF, 0xFE]),
        Encoding::Utf16Be => bytes.starts_with(&[0xFE, 0xFF]),
        Encoding::Gbk => false,
    };
    let text = enc.decode(&bytes);
    let format = lang::detect(Some(p)).name();
    Ok(FileContent {
        text,
        encoding: enc.name().to_string(),
        format: format.to_string(),
        bom,
    })
}

/// 写入文件：按指定编码写回，是否带 BOM 由第 4 参显式决定（None = 旧语义缺省）。
/// encoding 省略（None）= UTF-8（bom 位为 true 时带 BOM，缺省无 BOM）。返回实际写入字节数。
pub(crate) fn write_file(
    path: &str,
    text: &str,
    encoding: Option<&str>,
    bom: Option<bool>,
) -> Result<usize, String> {
    let (enc, with_bom) = match encoding {
        Some(name) => (
            Encoding::from_name(name).ok_or_else(|| format!("不支持的编码: {name}"))?,
            bom.unwrap_or(true), // 位缺省 = 旧语义：显式编码视为打开时带了 BOM，保留
        ),
        None => (Encoding::Utf8, bom.unwrap_or(false)),
    };
    let mut bytes = enc.encode(text);
    if with_bom {
        if let Some(bom) = enc.bom_bytes() {
            bytes.splice(0..0, bom.iter().copied());
        }
    }
    let n = bytes.len();
    std::fs::write(Path::new(path), bytes).map_err(|e| format!("无法写入: {e}"))?;
    Ok(n)
}

/// 系统打开对话框（UI 线程；None = 用户取消）
pub(crate) fn prompt_open() -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter("所有文件", &["*"]).pick_file()
}

/// 系统另存为对话框（default_name 预填文件名；None = 用户取消）
pub(crate) fn prompt_save(default_name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_file_name(default_name).save_file()
}

/// 系统目录选择对话框（P3 Task 7 缓存位置；None = 用户取消）
pub(crate) fn prompt_pick_folder() -> Option<PathBuf> {
    rfd::FileDialog::new().pick_folder()
}

/// 图片读取上限（P3 预览；base64 后体积约 ×4/3，8MB 图片 data URL ≈ 10.7MB）
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;

/// 常见图片扩展名 → MIME（白名单外扩展名拒绝读取；`..` 路径穿越由桥层拦截）
fn image_mime(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        _ => return None,
    })
}

/// base64 标准字母表（不引入 base64 crate，内置实现）
const BASE64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// 标准 base64 编码（含尾部 '=' 填充；输出长度恒为 4 的倍数）
pub(crate) fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(BASE64_TABLE[(n >> 18 & 0x3f) as usize] as char);
        out.push(BASE64_TABLE[(n >> 12 & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 { BASE64_TABLE[(n >> 6 & 0x3f) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { BASE64_TABLE[(n & 0x3f) as usize] as char } else { '=' });
    }
    out
}

/// 读取本地图片 → data URL（P3 预览 readImage 桥的文件层）：
/// 扩展名白名单 + 8MB 上限 + base64 内联（svg 亦走 base64，统一 data:<mime>;base64,… 形态）
pub(crate) fn read_image(path: &str) -> Result<String, String> {
    let p = Path::new(path);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let mime = image_mime(&ext).ok_or("不支持的图片格式")?;
    let meta = std::fs::metadata(p).map_err(|e| format!("无法读取: {e}"))?;
    if meta.len() > MAX_IMAGE_BYTES {
        return Err(format!("图片 {}MB 超过 8MB 上限", meta.len() / 1024 / 1024));
    }
    let bytes = std::fs::read(p).map_err(|e| format!("无法读取: {e}"))?;
    Ok(format!("data:{mime};base64,{}", base64_encode(&bytes)))
}

/// 标准 base64 解码（与 base64_encode 配对；P3 截图粘贴用）。
/// 输入须为含 '=' 填充、总长 4 的倍数的标准形态（前端 FileReader data URL 去前缀后即此形态）。
pub(crate) fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let body = s.trim_end_matches('=');
    if s.len() % 4 != 0 || s.len() - body.len() > 2 {
        return Err("非法 base64 长度".to_string());
    }
    if !body.bytes().all(|b| matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/')) {
        return Err("非法 base64 字符".to_string());
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut acc: u32 = 0;
    let mut nbits: u32 = 0;
    for b in body.bytes() {
        let v = match b {
            b'A'..=b'Z' => u32::from(b - b'A'),
            b'a'..=b'z' => u32::from(b - b'a' + 26),
            b'0'..=b'9' => u32::from(b - b'0' + 52),
            b'+' => 62,
            _ => 63, // '/'（字符集已在上方校验）
        };
        acc = (acc << 6) | v;
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            out.push((acc >> nbits) as u8);
        }
    }
    Ok(out)
}

/// 剪贴板图片字节 → 扩展名（魔数嗅探；截图粘贴不信任前端声明的 MIME，未知格式 None）
fn sniff_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF8") {
        Some("gif")
    } else if bytes.starts_with(b"BM") {
        Some("bmp")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// 截图粘贴落盘（P3 imagePaste 桥的文件层）：md 文件目录下 assets/截图-yyyymmdd-hhmmss.<ext>；
/// 同秒重名追加 -2/-3…（上限 99）；返回相对 md 目录的引用路径（'/' 分隔，可直接入 Markdown）
pub(crate) fn save_pasted_image(md_path: &str, data_base64: &str) -> Result<String, String> {
    let bytes = base64_decode(data_base64)?;
    if bytes.is_empty() {
        return Err("截图数据为空".to_string());
    }
    let ext = sniff_image_ext(&bytes).ok_or("无法识别的图片格式")?;
    let dir = Path::new(md_path)
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or_else(|| "无法确定 Markdown 文件目录".to_string())?;
    let assets = dir.join("assets");
    std::fs::create_dir_all(&assets).map_err(|e| format!("无法创建 assets 目录: {e}"))?;
    let stamp = local_timestamp();
    let mut seq = 1u32;
    let file_name = loop {
        let name = if seq == 1 {
            format!("截图-{stamp}.{ext}")
        } else {
            format!("截图-{stamp}-{seq}.{ext}")
        };
        if !assets.join(&name).exists() {
            break name;
        }
        seq += 1;
        if seq > 99 {
            return Err("同一秒同名截图过多".to_string());
        }
    };
    std::fs::write(assets.join(&file_name), &bytes)
        .map_err(|e| format!("无法写入截图: {e}"))?;
    Ok(format!("assets/{file_name}"))
}

// ---------- 大文件流式服务（P3 Task 6：只读窗口 / 切片写回 / 流式查找） ----------

/// 嗅探缓冲：64KB（编码检测 + 格式识别足够，不整体读入）
const SNIFF_BYTES: usize = 64 * 1024;
/// 行窗口单次上限（前端窗口尺寸 500，留裕量防恶意大请求）
const MAX_WINDOW_LINES: u64 = 2000;
/// 流式查找命中上限（超限置 truncated 提前停扫）
const MAX_SEARCH_HITS: usize = 10000;

/// 大文件信息（fileLarge 回包载荷）：大小 + 嗅探编码 + 扩展名格式 + 头部 BOM 位
pub(crate) struct LargeInfo {
    pub size_bytes: u64,
    pub encoding: String,
    pub format: String,
    pub bom: bool,
}

/// 大文件嗅探：只读前 64KB 检测编码（BOM 优先 + chardetng 启发式）+ 扩展名识别格式
pub(crate) fn sniff_large(path: &str) -> Result<LargeInfo, String> {
    let p = Path::new(path);
    let meta = std::fs::metadata(p).map_err(|e| format!("无法读取: {e}"))?;
    let mut file = std::fs::File::open(p).map_err(|e| format!("无法读取: {e}"))?;
    let mut buf = vec![0u8; SNIFF_BYTES];
    let mut n = 0usize;
    while n < buf.len() {
        match file.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("无法读取: {e}")),
        }
    }
    buf.truncate(n);
    let (enc, bom) = Encoding::detect(&buf);
    Ok(LargeInfo {
        size_bytes: meta.len(),
        encoding: enc.name().to_string(),
        format: lang::detect(Some(p)).name().to_string(),
        bom,
    })
}

/// 大文件支持的编码解析（UTF-16 多字节切行不安全，拒绝）
fn large_encoding(name: Option<&str>) -> Result<Encoding, String> {
    let enc = Encoding::from_name(name.unwrap_or("UTF-8"))
        .ok_or_else(|| "不支持的编码".to_string())?;
    match enc {
        Encoding::Utf8 | Encoding::Gbk => Ok(enc),
        _ => Err("大文件模式暂不支持 UTF-16 编码".to_string()),
    }
}

/// 行窗口读取结果：窗口文本（\n 连接）+ 实际起点/行数 + 全文件总行数
pub(crate) struct LinesWindow {
    pub start_line: u64,
    pub count: u64,
    pub total_lines: u64,
    pub text: String,
}

/// 行窗口流式读取：BufReader 按 \n 字节切行（UTF-8/GBK 的多字节序列不含 0x0A，
/// 逐行解码安全），收集 [start_line, start_line+count) 的解码文本。
/// v1 取舍：totalLines 每请求全文件扫描一次（无宿主侧缓存；百 MB 级 BufReader
/// 顺序读耗时可接受，换取实现无状态）。
pub(crate) fn read_lines(
    path: &str,
    encoding: Option<&str>,
    start_line: u64,
    count: u64,
) -> Result<LinesWindow, String> {
    let enc = large_encoding(encoding)?;
    if start_line < 1 {
        return Err("startLine 从 1 开始".to_string());
    }
    let count = count.clamp(1, MAX_WINDOW_LINES);
    let file = std::fs::File::open(path).map_err(|e| format!("无法读取: {e}"))?;
    let mut r = BufReader::with_capacity(SNIFF_BYTES, file);
    let mut total: u64 = 0;
    let mut lines: Vec<String> = Vec::new();
    loop {
        let mut buf = Vec::with_capacity(256);
        let n = r.read_until(b'\n', &mut buf).map_err(|e| format!("无法读取: {e}"))?;
        if n == 0 {
            break;
        }
        total += 1;
        if buf.last() == Some(&b'\n') {
            buf.pop();
            if buf.last() == Some(&b'\r') {
                buf.pop();
            }
        }
        if total == 1 && enc == Encoding::Utf8 && buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
            buf.drain(0..3); // 首行 BOM 只影响显示，不入窗口文本
        }
        if total >= start_line && total - start_line < count {
            lines.push(enc.decode(&buf));
        }
    }
    let served = lines.len() as u64;
    Ok(LinesWindow {
        start_line,
        count: served,
        total_lines: total,
        text: lines.join("\n"),
    })
}

/// 切片写回：原子替换原文件 [start_line, end_line]（1-based 闭区间）为 text。
/// 两遍流式：第一遍数行 + 记录区间首尾字节偏移 + 检测主导行尾与 BOM；
/// 第二遍头/尾原样字节拷贝到同目录临时文件，中间写切片（同编码重编码、
/// 行尾跟随主导风格、尾随换行与被替换区间一致），rename 覆盖原文件。
/// total_lines_before 不符（文件被外部改动）拒绝。返回写回后的新总行数。
pub(crate) fn write_slice(
    path: &str,
    encoding: Option<&str>,
    start_line: u64,
    end_line: u64,
    total_lines_before: u64,
    text: &str,
) -> Result<u64, String> {
    let enc = large_encoding(encoding)?;
    if start_line < 1 || end_line < start_line {
        return Err("非法行号区间".to_string());
    }
    let file = std::fs::File::open(path).map_err(|e| format!("无法读取: {e}"))?;
    let mut r = BufReader::with_capacity(SNIFF_BYTES, file);

    // 头部 BOM 预读（start_line == 1 时头段为空，BOM 需单独补写）；fill_buf 不消费游标
    let mut bom: Vec<u8> = Vec::new();
    if enc == Encoding::Utf8 {
        let probe = r.fill_buf().map_err(|e| format!("无法读取: {e}"))?;
        if probe.starts_with(&[0xEF, 0xBB, 0xBF]) {
            bom = vec![0xEF, 0xBB, 0xBF];
        }
    }

    // 第一遍：数行 + 偏移 + 主导行尾 + 末行是否带换行
    // （off 从 0 计：带 BOM 文件的行 1 字节区间含 BOM，头段拷贝自然保留；
    // 仅 start_line==1 时头段为空，由下方 BOM 补写分支处理）
    let mut total: u64 = 0;
    let mut off: u64 = 0;
    let mut head_end: Option<u64> = None;
    let mut tail_start: Option<u64> = None;
    let mut crlf: u64 = 0;
    let mut lf: u64 = 0;
    let mut last_ends_nl = false;
    loop {
        let mut buf = Vec::with_capacity(256);
        let n = r.read_until(b'\n', &mut buf).map_err(|e| format!("无法读取: {e}"))?;
        if n == 0 {
            break;
        }
        total += 1;
        let ends_nl = buf.last() == Some(&b'\n');
        if ends_nl {
            if buf.len() >= 2 && buf[buf.len() - 2] == b'\r' {
                crlf += 1;
            } else {
                lf += 1;
            }
        }
        last_ends_nl = ends_nl;
        if total == start_line {
            head_end = Some(off);
        }
        if total == end_line {
            tail_start = Some(off + n as u64);
        }
        off += n as u64;
    }
    if total != total_lines_before {
        return Err(format!(
            "文件行数已变化（当前 {total} 行 ≠ 加载时 {total_lines_before} 行），请重新加载窗口后再编辑"
        ));
    }
    let head_end = head_end.ok_or("startLine 超出文件行数")?;
    let tail_start = tail_start.ok_or("endLine 超出文件行数")?;

    // 切片文本：统一 LF 后按主导行尾重排；尾随换行与被替换区间语义一致
    let eol = if crlf > lf { "\r\n" } else { "\n" };
    let normalized = text.replace("\r\n", "\n");
    let slice_lines = if normalized.is_empty() { 0 } else { normalized.matches('\n').count() as u64 + 1 };
    let mut slice_text = if eol == "\r\n" {
        normalized.replace('\n', "\r\n")
    } else {
        normalized
    };
    let tail_exists = end_line < total;
    let need_trailing = tail_exists || last_ends_nl;
    if need_trailing {
        if !slice_text.ends_with(eol) {
            slice_text.push_str(eol);
        }
    } else {
        while slice_text.ends_with('\n') || slice_text.ends_with('\r') {
            slice_text.pop();
        }
    }

    // 第二遍：头段 + 切片 + 尾段 → 同目录临时文件 → rename 覆盖
    let orig = Path::new(path);
    let stem = orig
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "slice".to_string());
    let tmp = orig
        .parent()
        .unwrap_or(Path::new("."))
        .join(format!(".{stem}.crabpad-slice-{}.tmp", std::process::id()));
    let write = || -> Result<(), String> {
        let mut src = std::fs::File::open(orig).map_err(|e| format!("无法读取: {e}"))?;
        let mut out = BufWriter::new(
            std::fs::File::create(&tmp).map_err(|e| format!("无法写入临时文件: {e}"))?,
        );
        if head_end == 0 && !bom.is_empty() {
            out.write_all(&bom).map_err(|e| format!("无法写入临时文件: {e}"))?;
        }
        src.seek(SeekFrom::Start(0)).map_err(|e| format!("无法读取: {e}"))?;
        std::io::copy(&mut (&mut src).take(head_end), &mut out)
            .map_err(|e| format!("无法写入临时文件: {e}"))?;
        out.write_all(&enc.encode(&slice_text))
            .map_err(|e| format!("无法写入临时文件: {e}"))?;
        src.seek(SeekFrom::Start(tail_start)).map_err(|e| format!("无法读取: {e}"))?;
        std::io::copy(&mut src, &mut out).map_err(|e| format!("无法写入临时文件: {e}"))?;
        out.flush().map_err(|e| format!("无法写入临时文件: {e}"))?;
        Ok(())
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, orig) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("替换文件失败: {e}"));
    }
    Ok(total - (end_line - start_line + 1) + slice_lines)
}

/// 流式查找命中上限（超限置 truncated 提前停扫）——见 MAX_SEARCH_HITS
/// 命中批次大小：满批先上送（行号升序，先到批次即可用），不必等全扫完
const SEARCH_BATCH_HITS: usize = 500;
/// 进度回报行间隔（原 65536 行一报——稀疏命中的大文件上久不更新造成「已扫 0 行」
/// 观感；现仅保留作算力节流下限，实际以时间闸 SEARCH_PROGRESS_EVERY_MS 兜底）
const SEARCH_PROGRESS_EVERY_LINES: u64 = 8192;
/// 进度回报时间间隔：超此时长即强制上报（用户可感知的进度条节律）
const SEARCH_PROGRESS_EVERY_MS: u64 = 350;

/// 流式查找事件（后台线程驱动；回调返回 false = 上层已取消，立即停扫）
pub(crate) enum SearchEvent {
    /// 进度：scanned = 已扫行数；hits = 累计命中数；scanned_bytes = 已扫字节偏移
    /// （配合 total_bytes 供前端按真实字节比例画进度条）
    Progress { scanned: u64, hits: usize, scanned_bytes: u64, total_bytes: u64 },
    /// 命中批次上送（行号 1-based 升序）：首命中单条急送（前端立即跳转定位），
    /// 其后每满 SEARCH_BATCH_HITS 条一批
    Batch(Vec<u64>),
}

/// 流式查找结局
pub(crate) enum SearchOutcome {
    /// 扫描完成：rest = 未满一批的剩余命中；truncated = 达上限提前停扫
    Done { rest: Vec<u64>, truncated: bool },
    /// 上层取消（回调返回 false）：不再上送任何内容
    Cancelled,
}

/// 流式全文查找：逐行解码 + find::line_matches（与前端引擎同语义）。
/// on_event 上送进度/命中批次并兼作取消检查点（返回 false 立即停扫）；
/// 首命中单条急送（不等满批）——稀疏命中场景前端第一时间拿到行号跳转；
/// 返回 rest 为未满一批的剩余命中（与已上送批次按序拼接即全量）。
pub(crate) fn search_file(
    path: &str,
    encoding: Option<&str>,
    conditions: &[Condition],
    on_event: &mut dyn FnMut(SearchEvent) -> bool,
) -> Result<SearchOutcome, String> {
    let enc = large_encoding(encoding)?;
    let file = std::fs::File::open(path).map_err(|e| format!("无法读取: {e}"))?;
    let mut r = BufReader::with_capacity(SNIFF_BYTES, file);
    let mut line_no: u64 = 0;
    let mut pending: Vec<u64> = Vec::new();
    let mut total_hits: usize = 0;
    let mut truncated = false;
    let mut first = true;
    let mut flushed = false; // 首命中已单条急送
    // 进度节律：行闸（8192 行）或时间闸（350ms）任一满足即报；scanned_bytes 供字典节
    let total_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let mut scanned_bytes: u64 = 0;
    let mut last_progress_line: u64 = 0;
    let mut last_progress_at = std::time::Instant::now();
    loop {
        let mut buf = Vec::with_capacity(256);
        let n = r.read_until(b'\n', &mut buf).map_err(|e| format!("无法读取: {e}"))?;
        if n == 0 {
            break;
        }
        line_no += 1;
        scanned_bytes += n as u64;
        if buf.last() == Some(&b'\n') {
            buf.pop();
            if buf.last() == Some(&b'\r') {
                buf.pop();
            }
        }
        if first {
            first = false;
            if enc == Encoding::Utf8 && buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
                buf.drain(0..3);
            }
        }
        if find::line_matches(conditions, &enc.decode(&buf)) {
            pending.push(line_no);
            total_hits += 1;
            if !flushed {
                // 首命中即送（单条）：前端无需等满批/扫完即可跳转定位首个命中
                flushed = true;
                if !on_event(SearchEvent::Batch(std::mem::take(&mut pending))) {
                    return Ok(SearchOutcome::Cancelled);
                }
            } else if pending.len() >= SEARCH_BATCH_HITS {
                if !on_event(SearchEvent::Batch(std::mem::take(&mut pending))) {
                    return Ok(SearchOutcome::Cancelled);
                }
            }
            if total_hits >= MAX_SEARCH_HITS {
                truncated = true;
                break;
            }
        }
        // 进度节律：行闸（算力节流下限）或时间闸（可感知节律）任一满足即报；
        // scanned_bytes 供前端按真实字节比例画进度条
        let due_line = line_no - last_progress_line >= SEARCH_PROGRESS_EVERY_LINES;
        let due_time = last_progress_at.elapsed().as_millis() as u64 >= SEARCH_PROGRESS_EVERY_MS;
        if (due_line || due_time)
            && !on_event(SearchEvent::Progress {
                scanned: line_no,
                hits: total_hits,
                scanned_bytes,
                total_bytes,
            })
        {
            return Ok(SearchOutcome::Cancelled);
        }
        if due_line || due_time {
            last_progress_line = line_no;
            last_progress_at = std::time::Instant::now();
            // 时间闸兜底的行号复位（贴齐 8192 网格，防行闸过期纪念日久悬）
            if !due_line {
                last_progress_line = (line_no / SEARCH_PROGRESS_EVERY_LINES) * SEARCH_PROGRESS_EVERY_LINES;
            }
        }
    }
    Ok(SearchOutcome::Done { rest: pending, truncated })
}

/// 命中行提取的字符总量上限（防超长行撑爆桥消息/新标签；与行数上限 MAX_SEARCH_HITS 并列）
const EXTRACT_MAX_CHARS: usize = 8_000_000;

/// 命中行提取结果（大文件查找「导出命中行」）
pub(crate) struct ExtractResult {
    /// 命中行按文件序拼接（\n 分隔，无尾随换行）
    pub text: String,
    /// 实际提取的命中行数
    pub hits: usize,
    /// 达行数/字符上限提前截断
    pub truncated: bool,
}

/// 命中行流式提取：复用 find::line_matches 谓词（与 search_file 同语义同扫描口径），
/// 收集命中行的解码文本而非仅行号——供查找面板「导出命中行」生成独立分析文档。
/// 与 search_file 的差异：不带进度/批次（一次性回包），上限 = 行数 + 字符总量双闸。
pub(crate) fn extract_matched_lines(
    path: &str,
    encoding: Option<&str>,
    conditions: &[Condition],
) -> Result<ExtractResult, String> {
    let enc = large_encoding(encoding)?;
    let file = std::fs::File::open(path).map_err(|e| format!("无法读取: {e}"))?;
    let mut r = BufReader::with_capacity(SNIFF_BYTES, file);
    let mut out = String::new();
    let mut hits = 0usize;
    let mut truncated = false;
    let mut first = true;
    loop {
        let mut buf = Vec::with_capacity(256);
        let n = r.read_until(b'\n', &mut buf).map_err(|e| format!("无法读取: {e}"))?;
        if n == 0 {
            break;
        }
        if buf.last() == Some(&b'\n') {
            buf.pop();
            if buf.last() == Some(&b'\r') {
                buf.pop();
            }
        }
        if first {
            first = false;
            if enc == Encoding::Utf8 && buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
                buf.drain(0..3);
            }
        }
        let line = enc.decode(&buf);
        if find::line_matches(conditions, &line) {
            if hits > 0 {
                out.push('\n');
            }
            out.push_str(&line);
            hits += 1;
            if hits >= MAX_SEARCH_HITS || out.len() >= EXTRACT_MAX_CHARS {
                truncated = true;
                break;
            }
        }
    }
    Ok(ExtractResult { text: out, hits, truncated })
}

// ---------- 工作区目录列表（P4 文件夹工作区） ----------

/// 目录条目（一层；dir 优先 + 名称不区分大小写排序）
pub(crate) struct DirEntryInfo {
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

/// 列目录一层。reparse point（符号链接/junction）的 file_type().is_dir() 为 false
/// → 归为文件，天然不会展开成环
pub(crate) fn list_dir(path: &str) -> Result<Vec<DirEntryInfo>, String> {
    let rd = std::fs::read_dir(path).map_err(|e| format!("无法读取目录: {e}"))?;
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        let dir = ft.is_dir();
        let name = entry.file_name().to_string_lossy().into_owned();
        let size = if dir { 0 } else { entry.metadata().map(|m| m.len()).unwrap_or(0) };
        out.push(DirEntryInfo { name, dir, size });
    }
    out.sort_by(|a, b| match (a.dir, b.dir) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
    });
    Ok(out)
}

// ---------- 跨文件查找 / 替换（P4 Find in Files） ----------

/// 单文件查找体积上限（超过跳过并计 skipped）
const SIF_MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// 总命中行上限（超限置 truncated 提前停扫）
const SIF_MAX_TOTAL_HITS: usize = 2000;
/// 扫描文件数上限
const SIF_MAX_FILES: usize = 20000;
/// 回包预览行长上限（超长行截断，防单行撑爆桥消息）
const SIF_PREVIEW_CHARS: usize = 300;

/// 单文件命中集合（行号 1-based + 预览文本）
pub(crate) struct FileHits {
    pub path: String,
    pub hits: Vec<(u64, String)>,
}

/// 整树查找结果
pub(crate) struct SearchTreeResult {
    pub results: Vec<FileHits>,
    pub truncated: bool,
    pub scanned: usize,
    pub skipped: usize,
}

/// 替换统计
pub(crate) struct ReplaceStats {
    pub files: usize,
    pub replacements: usize,
    pub errors: Vec<String>,
}

/// 过滤器匹配（分号分隔已拆分的模式列表；空 = 全部）。
/// 模式支持 "*.ext"（扩展名）与裸名；"*"/"*.*" 视为全匹配；比较不区分大小写
fn filter_accept(filters: &[String], file_name: &str) -> bool {
    if filters.is_empty() {
        return true;
    }
    let lower = file_name.to_lowercase();
    filters.iter().any(|raw| {
        let f = raw.to_lowercase();
        if f == "*" || f == "*.*" {
            return true;
        }
        match f.strip_prefix("*.") {
            Some(ext) if !ext.is_empty() => lower.ends_with(&format!(".{ext}")),
            _ => lower == f,
        }
    })
}

/// 递归收集 root 下通过过滤器的常规文件（迭代 DFS；超 SIF_MAX_FILES 停止）
fn walk_files(root: &Path, filters: &[String]) -> (Vec<PathBuf>, bool) {
    let mut out = Vec::new();
    let mut truncated = false;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            if out.len() >= SIF_MAX_FILES {
                truncated = true;
                return (out, truncated);
            }
            let Ok(ft) = entry.file_type() else { continue };
            let p = entry.path();
            if ft.is_dir() {
                stack.push(p); // reparse point 目录 is_dir()=false，不入栈 → 无环
            } else {
                let name = entry.file_name().to_string_lossy().into_owned();
                if filter_accept(filters, &name) {
                    out.push(p);
                }
            }
        }
    }
    (out, truncated)
}

/// 整树查找：逐文件读入（检测编码）→ 逐行 plain_find_all → 命中行入列。
/// 二进制（解码后含 NUL）与超限文件计 skipped
pub(crate) fn search_in_files(
    root: &str,
    pattern: &str,
    case_sensitive: bool,
    whole_word: bool,
    filters: &[String],
) -> Result<SearchTreeResult, String> {
    let root_path = Path::new(root);
    if !root_path.is_dir() {
        return Err(format!("目录不存在或不可访问: {root}"));
    }
    let (files, mut truncated) = walk_files(root_path, filters);
    let mut results: Vec<FileHits> = Vec::new();
    let mut scanned = 0usize;
    let mut skipped = 0usize;
    let mut total_hits = 0usize;
    for path in &files {
        scanned += 1;
        if std::fs::metadata(path).map(|m| m.len() > SIF_MAX_FILE_BYTES).unwrap_or(true) {
            skipped += 1;
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else {
            skipped += 1;
            continue;
        };
        let (enc, _) = Encoding::detect(&bytes);
        let text = enc.decode(&bytes);
        if text.contains('\0') {
            skipped += 1; // 二进制内容跳过
            continue;
        }
        let mut hits: Vec<(u64, String)> = Vec::new();
        for (i, line) in text.split('\n').enumerate() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if !find::plain_find_all(line, pattern, case_sensitive, whole_word).is_empty() {
                let preview: String = line.chars().take(SIF_PREVIEW_CHARS).collect();
                hits.push(((i + 1) as u64, preview));
            }
        }
        if !hits.is_empty() {
            total_hits += hits.len();
            results.push(FileHits { path: path.to_string_lossy().into_owned(), hits });
            if total_hits >= SIF_MAX_TOTAL_HITS {
                truncated = true;
                break;
            }
        }
    }
    Ok(SearchTreeResult { results, truncated, scanned, skipped })
}

/// 按原编码回写（BOM 有无跟随原文件；与 write_file 的显式编码语义互补）
pub(crate) fn write_file_preserve(path: &str, text: &str, encoding: &str, with_bom: bool) -> Result<(), String> {
    let enc = Encoding::from_name(encoding).ok_or_else(|| format!("不支持的编码: {encoding}"))?;
    let mut bytes = enc.encode(text);
    if with_bom {
        if let Some(bom) = enc.bom_bytes() {
            bytes.splice(0..0, bom.iter().copied());
        }
    }
    std::fs::write(Path::new(path), bytes).map_err(|e| format!("无法写入: {e}"))
}

/// 整树替换：逐文件读入 → 逐行 plain_replace → 有变化先经 on_backup 留底
/// （main 传 backup::write_backup，可从恢复目录找回原文本）再按原编码 + BOM 标志回写。
/// 单文件失败计入 errors 继续（尽量完成其余文件）
pub(crate) fn replace_in_files(
    root: &str,
    pattern: &str,
    replacement: &str,
    case_sensitive: bool,
    whole_word: bool,
    filters: &[String],
    on_backup: &dyn Fn(&str, &str),
) -> Result<ReplaceStats, String> {
    let root_path = Path::new(root);
    if !root_path.is_dir() {
        return Err(format!("目录不存在或不可访问: {root}"));
    }
    let (files, _) = walk_files(root_path, filters);
    let mut stats = ReplaceStats { files: 0, replacements: 0, errors: Vec::new() };
    for path in &files {
        let ps = path.to_string_lossy().into_owned();
        if std::fs::metadata(path).map(|m| m.len() > SIF_MAX_FILE_BYTES).unwrap_or(true) {
            continue; // 与查找侧一致：超限文件静默跳过（结果面板已提示 skipped 语义）
        }
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                stats.errors.push(format!("{ps}: 读取失败 {e}"));
                continue;
            }
        };
        let (enc, had_bom) = Encoding::detect(&bytes);
        let text = enc.decode(&bytes);
        if text.contains('\0') {
            continue; // 二进制内容跳过
        }
        let replaced: String = text
            .split('\n')
            .map(|line| {
                let (body, cr) = match line.strip_suffix('\r') {
                    Some(b) => (b, "\r"),
                    None => (line, ""),
                };
                format!("{}{cr}", find::plain_replace(body, pattern, replacement, case_sensitive, whole_word))
            })
            .collect::<Vec<_>>()
            .join("\n");
        if replaced == text {
            continue;
        }
        let n = text.split('\n').zip(replaced.split('\n'))
            .filter(|(a, b)| a != b)
            .count();
        // 留底：替换前文本经回调写入崩溃备份目录（恢复横幅可找回）
        on_backup(&ps, &text);
        if let Err(e) = write_file_preserve(&ps, &replaced, enc.name(), had_bom) {
            stats.errors.push(format!("{ps}: 写入失败 {e}"));
            continue;
        }
        stats.files += 1;
        stats.replacements += n;
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 编码往返：UTF-8 / UTF-8+BOM / GBK / UTF-16LE+BOM 写入→读出，文本与编码名一致
    #[test]
    fn write_then_read_roundtrips_encodings() {
        let dir = std::env::temp_dir().join(format!("crabpad_host_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text = "蟹编辑器 CrabPad 中文内容 ABC 123";

        for (i, enc) in ["UTF-8", "GBK", "UTF-16LE", "UTF-16BE"].iter().enumerate() {
            let p = dir.join(format!("rt{i}.txt"));
            let ps = p.to_string_lossy().into_owned();
            write_file(&ps, text, Some(enc), None).expect("写入");
            let fc = read_file_with_cap(&ps, MAX_FILE_BYTES_DEFAULT).expect("读回");
            assert_eq!(fc.text, text, "{enc} 往返文本不一致");
            assert_eq!(fc.encoding, *enc, "{enc} 往返编码名不一致");
        }

        // 无 encoding 参数 = UTF-8 无 BOM
        let p = dir.join("noenc.txt");
        let ps = p.to_string_lossy().into_owned();
        write_file(&ps, text, None, None).unwrap();
        let raw = std::fs::read(&p).unwrap();
        assert_ne!(raw[0], 0xEF, "无 encoding 参数不应写 BOM");
        let fc = read_file_with_cap(&ps, MAX_FILE_BYTES_DEFAULT).unwrap();
        assert_eq!(fc.text, text);

        // 不支持的编码名
        assert!(write_file(&ps, text, Some("Latin-1"), None).is_err());

        // 超上限拒绝（1 字节上限 + 2 字节文件）
        assert!(read_file_with_cap(&ps, 1).is_err());

        // 读不存在文件
        assert!(read_file_with_cap("Z:/definitely/not/exist.txt", MAX_FILE_BYTES_DEFAULT).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// read_file_as（指定编码重读）：GBK 字节按 GBK 解出正确文本、按 UTF-8 解出乱码；
    /// BOM 位按目标编码判定（UTF-8 查实际头 / UTF-16LE 有头 true / GBK 恒 false）；
    /// 不支持编码与超上限拒绝
    #[test]
    fn read_file_as_specified_encoding() {
        let dir = std::env::temp_dir().join(format!("crabpad_host_asr_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text = "蟹编辑器 重读测试 ABC";

        // GBK 文件（写入不带 BOM）：按 GBK 重读正确
        let gbk_p = dir.join("f.txt").to_string_lossy().into_owned();
        write_file(&gbk_p, text, Some("GBK"), None).unwrap();
        let fc = read_file_as(&gbk_p, "GBK", MAX_FILE_BYTES_DEFAULT).unwrap();
        assert_eq!(fc.text, text, "GBK 字节按 GBK 重读应还原");
        assert_eq!(fc.encoding, "GBK");
        assert!(!fc.bom, "GBK 无 BOM 概念，bom 恒 false");

        // 同一 GBK 字节按 UTF-8 重读：不报错（lossy），内容 = UTF-8 有损解释
        let fc8 = read_file_as(&gbk_p, "UTF-8", MAX_FILE_BYTES_DEFAULT).unwrap();
        assert_eq!(fc8.encoding, "UTF-8");
        assert!(!fc8.bom);
        assert_ne!(fc8.text, text, "GBK 字节按 UTF-8 解释与原文不同（乱码语义）");

        // UTF-8 BOM 文件：目标 UTF-8 报 bom=true；目标 GBK 报 bom=false（BOM 字节按 GBK 解释）
        let u8_p = dir.join("u8.txt").to_string_lossy().into_owned();
        write_file(&u8_p, text, Some("UTF-8"), Some(true)).unwrap();
        assert!(read_file_as(&u8_p, "UTF-8", MAX_FILE_BYTES_DEFAULT).unwrap().bom);
        assert!(!read_file_as(&u8_p, "GBK", MAX_FILE_BYTES_DEFAULT).unwrap().bom);

        // UTF-16LE BOM 文件：目标 UTF-16LE 报 bom=true，重读还原
        let u16_p = dir.join("u16.txt").to_string_lossy().into_owned();
        write_file(&u16_p, text, Some("UTF-16LE"), Some(true)).unwrap();
        let f16 = read_file_as(&u16_p, "UTF-16LE", MAX_FILE_BYTES_DEFAULT).unwrap();
        assert_eq!(f16.text, text);
        assert!(f16.bom);

        // 格式识别跟随扩展名
        let js_p = dir.join("a.json").to_string_lossy().into_owned();
        write_file(&js_p, "1", None, None).unwrap();
        assert_eq!(read_file_as(&js_p, "UTF-8", MAX_FILE_BYTES_DEFAULT).unwrap().format, "JSON");

        // 不支持的编码名 / 超上限 / 文件不存在
        assert!(read_file_as(&u8_p, "Latin-1", MAX_FILE_BYTES_DEFAULT).is_err());
        assert!(read_file_as(&u8_p, "UTF-8", 1).is_err());
        assert!(read_file_as("Z:/definitely/not/as.txt", "UTF-8", MAX_FILE_BYTES_DEFAULT).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// write_file 显式 BOM 位矩阵：Some(enc)×Some(bom) 按位写；None(enc)=UTF-8 可显式带 BOM；
    /// encoding 省略时位缺省 = 旧语义（显式编码带 BOM / UTF-8 无 BOM）；GBK 无 BOM 概念恒不写。
    #[test]
    fn write_file_explicit_bom_flag_matrix() {
        let dir = std::env::temp_dir().join(format!("crabpad_host_bom_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text = "内容";
        let head = |name: &str| std::fs::read(dir.join(name)).unwrap()[0];

        // 显式编码 × 显式位
        write_file(dir.join("a.txt").to_str().unwrap(), text, Some("UTF-8"), Some(true)).unwrap();
        assert_eq!(head("a.txt"), 0xEF, "UTF-8×Some(true) 应有 BOM");
        write_file(dir.join("b.txt").to_str().unwrap(), text, Some("UTF-8"), Some(false)).unwrap();
        assert_ne!(head("b.txt"), 0xEF, "UTF-8×Some(false) 不应有 BOM");

        // 显式编码 × 位缺省 = 旧语义（带 BOM 编码保留 BOM）
        write_file(dir.join("c.txt").to_str().unwrap(), text, Some("UTF-16LE"), None).unwrap();
        assert_eq!(head("c.txt"), 0xFF, "UTF-16LE×None 应保留 BOM");

        // encoding 省略 × 显式位（UTF-8 也允许显式带 BOM 写出）
        write_file(dir.join("d.txt").to_str().unwrap(), text, None, Some(true)).unwrap();
        assert_eq!(head("d.txt"), 0xEF, "None×Some(true) 应写 UTF-8 BOM");
        write_file(dir.join("e.txt").to_str().unwrap(), text, None, None).unwrap();
        assert_ne!(head("e.txt"), 0xEF, "None×None = UTF-8 无 BOM");

        // GBK 无 BOM 概念：位为 true 也不写
        write_file(dir.join("f.txt").to_str().unwrap(), text, Some("GBK"), Some(true)).unwrap();
        assert_ne!(head("f.txt"), 0xEF, "GBK 无 BOM 可写");

        // 不支持的编码名仍拒绝
        assert!(write_file(dir.join("g.txt").to_str().unwrap(), text, Some("Latin-1"), Some(true)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// BOM 标志往返：写入带/不带 BOM → read_file_with_cap 报告的 bom 位与文本、编码名一致
    #[test]
    fn bom_flag_round_trip() {
        let dir = std::env::temp_dir().join(format!("crabpad_host_bomrt_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text = "内容";
        let read = |name: &str| {
            read_file_with_cap(dir.join(name).to_str().unwrap(), MAX_FILE_BYTES_DEFAULT).unwrap()
        };

        write_file(dir.join("on.txt").to_str().unwrap(), text, Some("UTF-8"), Some(true)).unwrap();
        let fc = read("on.txt");
        assert!(fc.bom, "带 BOM 写入后读回 bom 应为 true");
        assert_eq!(fc.text, text);
        assert_eq!(fc.encoding, "UTF-8");

        write_file(dir.join("off.txt").to_str().unwrap(), text, Some("UTF-8"), Some(false)).unwrap();
        let fc = read("off.txt");
        assert!(!fc.bom, "无 BOM 写入后读回 bom 应为 false");
        assert_eq!(fc.text, text);

        write_file(dir.join("u16.txt").to_str().unwrap(), text, Some("UTF-16BE"), None).unwrap();
        let fc = read("u16.txt");
        assert!(fc.bom, "UTF-16BE 缺省带 BOM，读回 bom 应为 true");
        assert_eq!(fc.encoding, "UTF-16BE");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// base64 已知向量（RFC 4648）+ 任意长度输出恒为 4 的倍数（data URL 拼接前提）
    #[test]
    fn base64_encoder_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"h"), "aA==");
        assert_eq!(base64_encode(b"he"), "aGU=");
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(base64_encode(&[0xff, 0xef, 0xff]), "/+//");
        for n in 0..=64usize {
            assert_eq!(base64_encode(&vec![0xa5; n]).len() % 4, 0, "长度 {n} 输出应补齐到 4 的倍数");
        }
    }

    /// read_image：png 头 → data:image/png;base64 前缀；白名单外扩展名 / 不存在文件拒绝
    #[test]
    fn read_image_guards_and_data_url() {
        let dir = std::env::temp_dir().join(format!("crabpad_img_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // PNG 魔数头（内容不校验，仅验证读取+编码链路）
        let p = dir.join("dot.png");
        std::fs::write(&p, [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]).unwrap();
        let url = read_image(&p.to_string_lossy()).expect("读取 png");
        assert_eq!(url, format!("data:image/png;base64,{}", base64_encode(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])));

        // jpg 大小写扩展名等价（jpeg 二级映射）
        let p = dir.join("pic.JPG");
        std::fs::write(&p, [0xFF, 0xD8]).unwrap();
        assert!(read_image(&p.to_string_lossy()).unwrap().starts_with("data:image/jpeg;base64,"));

        // 白名单外扩展名拒绝
        let t = dir.join("x.txt");
        std::fs::write(&t, b"hello").unwrap();
        assert_eq!(read_image(&t.to_string_lossy()).unwrap_err(), "不支持的图片格式");

        // 不存在文件拒绝
        assert!(read_image("Z:/definitely/not/exist.png").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// base64 解码已知向量（与编码器 RFC 4648 向量互逆）+ 0..=64 全长度编解码往返
    #[test]
    fn base64_decoder_known_vectors_and_roundtrip() {
        assert_eq!(base64_decode("").unwrap(), b"");
        assert_eq!(base64_decode("aA==").unwrap(), b"h");
        assert_eq!(base64_decode("aGU=").unwrap(), b"he");
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("/+//").unwrap(), vec![0xff, 0xef, 0xff]);
        for n in 0..=64usize {
            let data: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(base64_decode(&base64_encode(&data)).unwrap(), data, "长度 {n} 往返不一致");
        }
        // 非法输入拒绝：未补齐 / 非法字符 / 填充超限
        assert!(base64_decode("aGVsbG8").is_err());
        assert!(base64_decode("aGVs!G8=").is_err());
        assert!(base64_decode("AAAA====").is_err());
    }

    /// save_pasted_image：PNG/JPEG 魔数 → assets/截图-*.{png,jpg} + 相对路径回值；
    /// 同秒重名追加序号；未知魔数 / 非法 base64 / 无父目录拒绝
    #[test]
    fn save_pasted_image_guards_and_paths() {
        let dir = std::env::temp_dir().join(format!("crabpad_paste_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let md = dir.join("note.md");
        std::fs::write(&md, b"# t").unwrap();
        let mds = md.to_string_lossy().into_owned();

        let png = [0x89u8, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        let rel = save_pasted_image(&mds, &base64_encode(&png)).expect("落盘");
        assert!(rel.starts_with("assets/截图-") && rel.ends_with(".png"), "相对路径形态: {rel}");
        let written = std::fs::read(dir.join(rel.replace('/', "\\"))).expect("文件应存在");
        assert_eq!(written, png);

        // 同秒重名（时间戳跨秒亦不等）→ 序号后缀区分
        let rel2 = save_pasted_image(&mds, &base64_encode(&png)).expect("落盘 2");
        assert_ne!(rel, rel2);

        // JPEG 魔数 → .jpg
        let rel3 = save_pasted_image(&mds, &base64_encode(&[0xFF, 0xD8, 0xFF, 0xE0])).unwrap();
        assert!(rel3.ends_with(".jpg"));

        // 未知魔数 / 空数据 / 非法 base64 拒绝
        assert_eq!(save_pasted_image(&mds, &base64_encode(b"plain")).unwrap_err(), "无法识别的图片格式");
        assert_eq!(save_pasted_image(&mds, "").unwrap_err(), "截图数据为空");
        assert!(save_pasted_image(&mds, "!!!").is_err());

        // 无父目录的裸文件名（相对路径 md）拒绝，不在 cwd 误建 assets/
        assert_eq!(
            save_pasted_image("a.md", &base64_encode(&png)).unwrap_err(),
            "无法确定 Markdown 文件目录"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /* ---------- 大文件流式服务（P3 Task 6） ---------- */

    /// 临时源目录（大文件测试共用）
    fn large_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("crabpad_large_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// read_lines：UTF-8 窗口切片 + 总行数 + CRLF 剥离 + BOM 剥离 + GBK 解码 + 越界钳制
    #[test]
    fn read_lines_window_and_total() {
        let dir = large_test_dir("rl");
        let p = dir.join("a.log");
        // 10 行 CRLF、首行带 BOM
        let body: String = (1..=10).map(|i| format!("line{i}\r\n")).collect();
        std::fs::write(&p, [0xEF, 0xBB, 0xBF].iter().chain(body.as_bytes()).copied().collect::<Vec<u8>>()).unwrap();
        let ps = p.to_string_lossy().into_owned();

        let w = read_lines(&ps, Some("UTF-8"), 3, 4).unwrap();
        assert_eq!(w.text, "line3\nline4\nline5\nline6");
        assert_eq!(w.total_lines, 10);
        assert_eq!(w.count, 4);
        // 首行窗口：BOM 剥离
        let w = read_lines(&ps, Some("UTF-8"), 1, 2).unwrap();
        assert_eq!(w.text, "line1\nline2");
        // 尾部越界：只收到 EOF
        let w = read_lines(&ps, Some("UTF-8"), 9, 500).unwrap();
        assert_eq!(w.text, "line9\nline10");
        assert_eq!(w.count, 2);
        // GBK：逐行解码正确
        let gbk = dir.join("g.log");
        let raw = Encoding::Gbk.encode(&"第一行\nERROR 中错误\n第三行\n");
        std::fs::write(&gbk, raw).unwrap();
        let w = read_lines(&gbk.to_string_lossy(), Some("GBK"), 2, 1).unwrap();
        assert_eq!(w.text, "ERROR 中错误");
        assert_eq!(w.total_lines, 3);
        // UTF-16 拒绝 / startLine 非法 / 不存在文件
        assert!(read_lines(&ps, Some("UTF-16LE"), 1, 1).is_err());
        assert!(read_lines(&ps, Some("UTF-8"), 0, 1).is_err());
        assert!(read_lines("Z:/definitely/not/exist.log", Some("UTF-8"), 1, 1).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// write_slice：中段替换（头尾原样、总行数返回）+ BOM 保留 + totalLinesBefore 守卫
    #[test]
    fn write_slice_replaces_middle() {
        let dir = large_test_dir("ws1");
        let p = dir.join("a.log");
        std::fs::write(&p, "h1\nh2\nold1\nold2\nold3\nt1\nt2\n").unwrap();
        let ps = p.to_string_lossy().into_owned();

        // 替换 [3,5] 为 2 行
        let new_total = write_slice(&ps, Some("UTF-8"), 3, 5, 7, "new1\nnew2").unwrap();
        assert_eq!(new_total, 6);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "h1\nh2\nnew1\nnew2\nt1\nt2\n");

        // 行数守卫：外部改动后拒绝
        std::fs::write(&p, "x\n").unwrap();
        let err = write_slice(&ps, Some("UTF-8"), 1, 1, 7, "y").unwrap_err();
        assert!(err.contains("行数已变化"), "守卫错误信息应可读: {err}");

        // 非法区间 / 越界 / UTF-16 拒绝
        assert!(write_slice(&ps, Some("UTF-8"), 0, 1, 1, "y").is_err());
        assert!(write_slice(&ps, Some("UTF-8"), 5, 3, 1, "y").is_err());
        assert!(write_slice(&ps, Some("UTF-8"), 1, 99, 1, "y").is_err());
        assert!(write_slice(&ps, Some("UTF-16BE"), 1, 1, 1, "y").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// write_slice：CRLF 主导文件行尾跟随 + GBK 保码写回 + 首行替换 BOM 保留 + 末段无换行
    #[test]
    fn write_slice_crlf_gbk_bom_edges() {
        // CRLF 主导：切片行尾转 CRLF，头尾原样
        let dir = large_test_dir("ws2");
        let p = dir.join("crlf.log");
        std::fs::write(&p, "a\r\nb\r\nc\r\nd\r\n").unwrap();
        let ps = p.to_string_lossy().into_owned();
        write_slice(&ps, Some("UTF-8"), 2, 3, 4, "X\nY").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "a\r\nX\r\nY\r\nd\r\n");

        // GBK：切片中文按 GBK 重编码，头尾原样
        let g = dir.join("g.log");
        let raw = Encoding::Gbk.encode(&"头1\n旧2\n旧3\n尾4\n");
        std::fs::write(&g, raw).unwrap();
        let gs = g.to_string_lossy().into_owned();
        write_slice(&gs, Some("GBK"), 2, 3, 4, "新甲\n新乙").unwrap();
        let expect = Encoding::Gbk.encode(&"头1\n新甲\n新乙\n尾4\n");
        assert_eq!(std::fs::read(&g).unwrap(), expect, "GBK 切片应保码写回");

        // 首行替换：BOM 保留
        let b = dir.join("bom.log");
        std::fs::write(&b, b"\xEF\xBB\xBFone\ntwo\n").unwrap();
        let bs = b.to_string_lossy().into_owned();
        write_slice(&bs, Some("UTF-8"), 1, 1, 2, "一").unwrap();
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "\u{FEFF}一\ntwo\n");

        // 末行替换且原文件不以换行结尾：不补尾随换行
        let n = dir.join("nonl.log");
        std::fs::write(&n, "a\nb\nc").unwrap();
        let ns = n.to_string_lossy().into_owned();
        write_slice(&ns, Some("UTF-8"), 3, 3, 3, "C\nC2").unwrap();
        assert_eq!(std::fs::read_to_string(&n).unwrap(), "a\nb\nC\nC2");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// search_file：UTF-8/GBK 命中行号（1-based）+ 条件链语义 + 无命中
    #[test]
    fn search_file_streaming_hits() {
        let dir = large_test_dir("srch");
        let p = dir.join("a.log");
        std::fs::write(&p, "INFO ok\nERROR 连接失败\nWARN timeout\nERROR retry\n").unwrap();
        let ps = p.to_string_lossy().into_owned();
        let conds = |c: Vec<Condition>| c;
        // 全量收集（拼接急送/满批 + 终包 rest = 完整命中表）
        let run = |path: &str, enc: Option<&str>, c: &[Condition]| {
            let mut all: Vec<u64> = Vec::new();
            let out = search_file(path, enc, c, &mut |ev| {
                if let SearchEvent::Batch(b) = ev {
                    all.extend(b);
                }
                true
            })
            .unwrap();
            match out {
                SearchOutcome::Done { rest, truncated } => {
                    all.extend(rest);
                    (all, truncated)
                }
                SearchOutcome::Cancelled => panic!("不应取消"),
            }
        };

        // 单条件 contains（不区分大小写）
        let (hits, trunc) = run(&ps, Some("UTF-8"), &conds(vec![Condition {
            connector: None,
            rule: find::Rule::Contains,
            text: "error".into(),
            case_sensitive: false,
        }]));
        assert_eq!(hits, vec![2, 4]);
        assert!(!trunc);

        // 条件链：包含 ERROR 并且 不包含 retry
        let (hits, _) = run(&ps, Some("UTF-8"), &conds(vec![
            Condition { connector: None, rule: find::Rule::Contains, text: "ERROR".into(), case_sensitive: true },
            Condition { connector: Some(find::Connector::Not), rule: find::Rule::Contains, text: "retry".into(), case_sensitive: false },
        ]));
        assert_eq!(hits, vec![2]);

        // GBK 中文命中
        let g = dir.join("g.log");
        std::fs::write(&g, Encoding::Gbk.encode(&"正常\n中文错误行\n正常\n")).unwrap();
        let (hits, _) = run(&g.to_string_lossy(), Some("GBK"), &conds(vec![Condition {
            connector: None,
            rule: find::Rule::Contains,
            text: "错误".into(),
            case_sensitive: false,
        }]));
        assert_eq!(hits, vec![2]);

        // 无命中 / UTF-16 拒绝
        let (hits, _) = run(&ps, Some("UTF-8"), &conds(vec![Condition {
            connector: None,
            rule: find::Rule::Contains,
            text: "不存在".into(),
            case_sensitive: false,
        }]));
        assert!(hits.is_empty());
        assert!(search_file(&ps, Some("UTF-16LE"), &[], &mut |_| true).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// search_file 批次/进度/取消：批次拼接与 rest 合成全量；进度行号正确；回调 false 即停
    #[test]
    fn search_file_batch_progress_cancel() {
        let dir = large_test_dir("srchb");
        let p = dir.join("big.log");
        // 1200 行命中（> 2 批 × 500）+ 头部 100 行噪音
        let mut body = String::new();
        for i in 0..100 {
            body.push_str(&format!("noise {i}\n"));
        }
        for i in 0..1200 {
            body.push_str(&format!("HIT {i}\n"));
        }
        std::fs::write(&p, &body).unwrap();
        let ps = p.to_string_lossy().into_owned();
        let cond = vec![Condition {
            connector: None,
            rule: find::Rule::Contains,
            text: "HIT".into(),
            case_sensitive: false,
        }];

        // 批次：首命中单条急送 + 2 满批 + 终包 rest 199（1200 命中 = 1 + 500 + 500 + 199）
        let mut batches: Vec<Vec<u64>> = Vec::new();
        let out = search_file(&ps, Some("UTF-8"), &cond, &mut |ev| {
            if let SearchEvent::Batch(b) = ev {
                batches.push(b);
            }
            true
        })
        .unwrap();
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0], vec![101]); // 首命中（第 101 行）单条急送
        assert!(batches[1..].iter().all(|b| b.len() == SEARCH_BATCH_HITS));
        let mut all: Vec<u64> = batches.concat();
        match out {
            SearchOutcome::Done { rest, truncated } => {
                assert!(!truncated);
                assert_eq!(rest.len(), 199);
                all.extend(rest);
            }
            SearchOutcome::Cancelled => panic!("不应取消"),
        }
        assert_eq!(all, (101..=1300).collect::<Vec<u64>>());

        // 进度：65536 行间隔回报；首批（首命中急送）即取消 → 未到任何进度点
        let p2 = dir.join("huge.log");
        let mut huge = String::new();
        for i in 0..300_000u32 {
            huge.push_str(&format!("x{i}\n"));
        }
        std::fs::write(&p2, &huge).unwrap();
        let cond2 = vec![Condition {
            connector: None,
            rule: find::Rule::Contains,
            text: "x".into(),
            case_sensitive: false,
        }];
        let mut last_progress: Option<(u64, usize)> = None;
        let out = search_file(&p2.to_string_lossy(), Some("UTF-8"), &cond2, &mut |ev| {
            match ev {
                SearchEvent::Progress { scanned, hits, .. } => {
                    last_progress = Some((scanned, hits));
                    true
                }
                SearchEvent::Batch(_) => false, // 首命中急送即取消
            }
        })
        .unwrap();
        assert!(matches!(out, SearchOutcome::Cancelled));
        // 取消发生在首命中（第 1 行）处：进度（行闸/时间闸均未到）未到
        assert_eq!(last_progress, None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// extract_matched_lines：命中行全文按序提取 + 末行无换行 + GBK + 双闸截断 + 与 search_file 同口径
    #[test]
    fn extract_matched_lines_content_and_caps() {
        let dir = large_test_dir("extr");
        let p = dir.join("a.log");
        // 末行命中且无尾随换行；BOM 行命中
        std::fs::write(
            &p,
            b"\xEF\xBB\xBFERROR first\nnoise\nERROR second\n tail\nERROR last(no newline)",
        )
        .unwrap();
        let ps = p.to_string_lossy().into_owned();
        let cond = vec![Condition {
            connector: None,
            rule: find::Rule::Contains,
            text: "ERROR".into(),
            case_sensitive: true,
        }];
        let r = extract_matched_lines(&ps, Some("UTF-8"), &cond).unwrap();
        assert_eq!(r.hits, 3);
        assert!(!r.truncated);
        assert_eq!(r.text, "ERROR first\nERROR second\nERROR last(no newline)");

        // 与 search_file 行号口径一致（同谓词同扫描）
        let mut lines: Vec<u64> = Vec::new();
        let out = search_file(&ps, Some("UTF-8"), &cond, &mut |ev| {
            if let SearchEvent::Batch(b) = ev {
                lines.extend(b);
            }
            true
        })
        .unwrap();
        if let SearchOutcome::Done { rest, .. } = out {
            lines.extend(rest);
        }
        assert_eq!(lines, vec![1, 3, 5]);

        // GBK 中文条件
        let g = dir.join("g.log");
        std::fs::write(&g, Encoding::Gbk.encode(&"正常\n错误甲\n错误乙\n")).unwrap();
        let r = extract_matched_lines(
            &g.to_string_lossy(),
            Some("GBK"),
            &[Condition {
                connector: None,
                rule: find::Rule::Contains,
                text: "错误".into(),
                case_sensitive: false,
            }],
        )
        .unwrap();
        assert_eq!(r.text, "错误甲\n错误乙");

        // 行数截断：构造超小上限场景不可行（常量为 10000），改验字符闸语义——
        // 用整体替换方式验证：1 万+ 行命中触发 truncated
        let big = dir.join("many.log");
        let body: String = (0..10_500).map(|i| format!("HIT {i}\n")).collect();
        std::fs::write(&big, body).unwrap();
        let r = extract_matched_lines(
            &big.to_string_lossy(),
            Some("UTF-8"),
            &[Condition {
                connector: None,
                rule: find::Rule::Contains,
                text: "HIT".into(),
                case_sensitive: false,
            }],
        )
        .unwrap();
        assert_eq!(r.hits, MAX_SEARCH_HITS);
        assert!(r.truncated);

        // UTF-16 拒绝 / 无命中空文本
        assert!(extract_matched_lines(&ps, Some("UTF-16LE"), &cond).is_err());
        let r = extract_matched_lines(
            &ps,
            Some("UTF-8"),
            &[Condition {
                connector: None,
                rule: find::Rule::Contains,
                text: "不存在".into(),
                case_sensitive: false,
            }],
        )
        .unwrap();
        assert_eq!(r.hits, 0);
        assert!(r.text.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /* ---------- P4：目录列表 / 跨文件查找替换 ---------- */

    /// 跨文件测试目录（嵌套 + 多格式 + GBK + BOM 文件；tag 隔离并行测试目录）
    fn sif_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("crabpad_sif_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.log"), "INFO ok\nERROR one\nnormal\nERROR two\n").unwrap();
        std::fs::write(dir.join("b.md"), "# T\n错误出现\n").unwrap();
        std::fs::write(dir.join("sub/c.log"), "error deep\nfine\n").unwrap();
        // BOM 的 UTF-8：替换回写保码保 BOM
        let bom_path = dir.join("bom.txt");
        std::fs::write(&bom_path, [0xEF, 0xBB, 0xBF].iter().chain(b"ERROR bom\n").copied().collect::<Vec<u8>>()).unwrap();
        // 无 BOM GBK
        let gbk_path = dir.join("g.txt");
        std::fs::write(&gbk_path, Encoding::Gbk.encode(&"错误甲\n正常\n")).unwrap();
        // 二进制（含 NUL）应跳过
        std::fs::write(dir.join("bin.log"), b"ERROR\x00binary").unwrap();
        dir
    }

    /// list_dir：目录优先 + 名称排序 + 文件大小
    #[test]
    fn list_dir_orders_dirs_first() {
        let dir = sif_test_dir("ls");
        let entries = list_dir(&dir.to_string_lossy()).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"sub") && names.contains(&"a.log"));
        // 目录排在所有文件前
        assert!(entries[0].dir, "首条应为目录: {:?}", names);
        assert!(!entries.iter().any(|e| e.dir && e.name == "a.log"));
        let a = entries.iter().find(|e| e.name == "a.log").unwrap();
        assert!(!a.dir);
        assert!(a.size > 0);
        // 不存在目录拒绝
        assert!(list_dir("Z:/definitely/not/exist").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// search_in_files：递归命中 + 过滤器 + 大小写/整词 + 二进制跳过
    #[test]
    fn search_in_files_walk_and_filters() {
        let dir = sif_test_dir("sw");
        let root = dir.to_string_lossy().into_owned();

        // 全部文件、不区分大小写：a.log(2) + sub/c.log(1) + bom.txt(1)
        let r = search_in_files(&root, "error", false, false, &[]).unwrap();
        assert_eq!(r.scanned, 6);
        assert_eq!(r.skipped, 1, "二进制 bin.log 应计 skipped");
        assert!(!r.truncated);
        assert_eq!(r.results.len(), 3);
        let a = r.results.iter().find(|f| f.path.ends_with("a.log")).unwrap();
        assert_eq!(a.hits.len(), 2);
        assert_eq!(a.hits[0].0, 2);
        assert_eq!(a.hits[0].1, "ERROR one");

        // 过滤器 *.log：b.md/bom.txt 排除
        let r = search_in_files(&root, "error", false, false, &["*.log".into()]).unwrap();
        assert!(r.results.iter().all(|f| f.path.ends_with(".log")));

        // 区分大小写：sub/c.log 小写 error 不命中 → 2 文件
        let r = search_in_files(&root, "ERROR", true, false, &[]).unwrap();
        assert_eq!(r.results.len(), 2);

        // 中文 GBK 文件命中
        let r = search_in_files(&root, "错误", false, false, &[]).unwrap();
        assert!(r.results.iter().any(|f| f.path.ends_with("g.txt")));

        // 不存在根目录拒绝 / 空 pattern 由桥层拦截（此处不测）
        assert!(search_in_files("Z:/definitely/not/exist", "x", false, false, &[]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// replace_in_files：保码保 BOM 回写 + 留底回调 + 统计 + CRLF 保留
    /// （备份留底由 main 注入 backup::write_backup；此处 no-op，避免测试写真实备份目录）
    #[test]
    fn replace_in_files_preserves_encoding_and_bom() {
        let dir = sif_test_dir("rp");
        let root = dir.to_string_lossy().into_owned();
        let backed_up: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        let hook = |p: &str, t: &str| {
            assert_eq!(t.len() > 0, true, "留底应为替换前非空文本");
            backed_up.lock().unwrap().push(p.to_string());
        };

        let stats = replace_in_files(&root, "error", "FIX", false, false, &[], &hook).unwrap();
        // a.log(2) + sub/c.log(1) + bom.txt(1) = 3 文件 4 处
        assert_eq!(stats.files, 3);
        assert_eq!(stats.replacements, 4);
        assert!(stats.errors.is_empty());

        // 内容替换正确
        let a = std::fs::read_to_string(dir.join("a.log")).unwrap();
        assert_eq!(a, "INFO ok\nFIX one\nnormal\nFIX two\n");

        // BOM 保留
        let bom_raw = std::fs::read(dir.join("bom.txt")).unwrap();
        assert_eq!(&bom_raw[..3], &[0xEF, 0xBB, 0xBF]);
        assert!(bom_raw.ends_with(b"FIX bom\n"));

        // GBK 保码
        let g_raw = std::fs::read(dir.join("g.txt")).unwrap();
        assert_eq!(g_raw, Encoding::Gbk.encode(&"错误甲\n正常\n"), "无命中文件不应被改写");

        // CRLF 文件行尾保留
        let crlf = dir.join("crlf.txt");
        std::fs::write(&crlf, "ERROR x\r\nplain\r\n").unwrap();
        replace_in_files(&root, "ERROR", "Y", true, false, &["crlf.txt".into()], &hook).unwrap();
        assert_eq!(std::fs::read_to_string(&crlf).unwrap(), "Y x\r\nplain\r\n");

        // 留底回调覆盖全部被改写文件（第一轮 3 + crlf 1）
        assert_eq!(backed_up.lock().unwrap().len(), 4);

        // 不存在根目录拒绝
        assert!(replace_in_files("Z:/definitely/not/exist", "a", "b", false, false, &[], &hook).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// write_file_preserve：BOM 标志两种形态
    #[test]
    fn write_file_preserve_bom_flag() {
        let dir = std::env::temp_dir().join(format!("crabpad_wfp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("x.txt");
        let ps = p.to_string_lossy().into_owned();
        write_file_preserve(&ps, "内容", "UTF-8", true).unwrap();
        let raw = std::fs::read(&p).unwrap();
        assert_eq!(&raw[..3], &[0xEF, 0xBB, 0xBF]);
        write_file_preserve(&ps, "内容", "UTF-8", false).unwrap();
        let raw = std::fs::read(&p).unwrap();
        assert_ne!(raw[0], 0xEF, "无 BOM 形态不应写入 BOM");
        // 不支持的编码名拒绝
        assert!(write_file_preserve(&ps, "x", "Latin-1", false).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
