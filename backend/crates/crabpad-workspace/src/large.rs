//! 大文件模式 + 图片域宿主服务（E5/R6 A.15）。
//!
//! 覆盖老架构 6 条桥命令的宿主侧实现：
//!   `readLines` / `writeSlice` / `searchFile` / `searchFileExtract` / `readImage` / `imagePaste`
//!
//! **本模块的写法**：逐字段照抄老实现（`src/host.rs` + `src/bridge.rs`），不「按感觉合理」
//! 另定口径——A.12 那次教训（自造上限/自造跳过目录 → 结果集与老版不同）就是反面教材。
//! 每条命令的出处：
//!   - `read_lines`：老 `host.rs:315-357`（BufReader 按 `\n` 切行、剥 `\r`、首行剥 UTF-8 BOM、
//!     `startLine` 从 1 起、`count` clamp 到 `MAX_WINDOW_LINES`、每次都全文件数总行数）
//!   - `write_slice`：老 `host.rs:364-488`（两遍流式：第一遍数行 + 记录区间字节偏移 +
//!     主导行尾 + 末行是否带换行；第二遍头/尾原样字节拷贝 + 中间重编码；同目录 tmp + rename；
//!     `totalLinesBefore` 不符即拒绝；返回写回后总行数）
//!   - `search_file`：老 `host.rs:521-604`（首命中单条急送、其后每 500 条一批、
//!     进度双闸 8192 行 / 350ms、命中上限 10000 截断、回调返回 false = 取消）
//!   - `extract_matched_lines`：老 `host.rs:622-666`（命中行**全文**收集，行数 10000 +
//!     字符 800 万双闸）
//!   - `read_image`：老 `host.rs:152-166`（扩展名白名单 + 8MB 上限 + data URL）
//!   - `save_pasted_image`：老 `host.rs:218-…`（md 同目录 `assets/截图-<时间戳>.<ext>`，
//!     同秒重名 `-2/-3…`，返回相对路径 `assets/…`）
//! 回包 JSON 形状照抄老 `bridge.rs:1676-1802`（键名逐个对齐，前端校验器少一个键就整包丢弃）。
//!
//! **与老架构的差异（如实记录）**：
//!   1. 老架构的 `imagePaste` 有意留在 UI 线程（百 KB 级毫秒耗时）；本实现同样同步返回。
//!   2. 截图文件名时间戳用固定 UTC+8 计算（老架构取系统本地时间）——文件名语义相同，
//!      时区不是 UTC+8 的机器上时间戳会偏。
//!   3. 老架构 `searchCancel` 会让「在途旧查询」失效；本实现同样用进程级取消位 +
//!      `seq` 回显，前端按 seq 丢弃旧包。

use std::io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crabpad_editor::find::{Condition, Connector, Rule};

// ───────────────────────────── 常量（照抄老架构） ─────────────────────────────

/// 嗅探缓冲：64KB（编码检测 + 格式识别足够，不整体读入）
pub const SNIFF_BYTES: usize = 64 * 1024;
/// 行窗口单次上限（前端窗口尺寸 500，留裕量防恶意大请求）
pub const MAX_WINDOW_LINES: u64 = 2000;
/// 流式查找命中上限（超限置 truncated 提前停扫）
pub const MAX_SEARCH_HITS: usize = 10000;
/// 命中批次大小：满批先上送（行号升序，先到批次即可用）
pub const SEARCH_BATCH_HITS: usize = 500;
/// 进度回报行间隔（算力节流下限）
pub const SEARCH_PROGRESS_EVERY_LINES: u64 = 8192;
/// 进度回报时间间隔：超此时长即强制上报（用户可感知的进度条节律）
pub const SEARCH_PROGRESS_EVERY_MS: u64 = 350;
/// 命中行提取的字符总量上限（防超长行撑爆桥消息/新标签）
pub const EXTRACT_MAX_CHARS: usize = 8_000_000;
/// 图片读取上限（base64 后体积约 ×4/3，8MB 图片 data URL ≈ 10.7MB）
pub const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;

// ───────────────────────────── 编码（大文件仅 UTF-8 / GBK） ─────────────────────────────

/// 大文件支持的编码（UTF-16 多字节切行不安全，拒绝——同老 `large_encoding`）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Enc {
    Utf8,
    Gbk,
}

/// 编码名解析：老架构 `Encoding::from_name` + 白名单的等价物。
/// 名字不可识别 → 「不支持的编码」；可识别但非 UTF-8/GBK → UTF-16 提示（与老文案一致）。
pub fn large_encoding(name: Option<&str>) -> Result<Enc, String> {
    let n = name.unwrap_or("UTF-8");
    match n {
        "UTF-8" | "UTF-8 BOM" | "utf-8" | "utf8" => Ok(Enc::Utf8),
        "GBK" | "gbk" | "GB18030" | "gb18030" => Ok(Enc::Gbk),
        "UTF-16LE" | "UTF-16BE" | "utf-16le" | "utf-16be" => {
            Err("大文件模式暂不支持 UTF-16 编码".to_string())
        }
        _ => Err("不支持的编码".to_string()),
    }
}

impl Enc {
    pub(crate) fn decode(&self, b: &[u8]) -> String {
        match self {
            Enc::Utf8 => String::from_utf8_lossy(b).into_owned(),
            Enc::Gbk => encoding_rs::GBK.decode(b).0.into_owned(),
        }
    }
    fn encode(&self, s: &str) -> Vec<u8> {
        match self {
            Enc::Utf8 => s.as_bytes().to_vec(),
            Enc::Gbk => encoding_rs::GBK.encode(s).0.into_owned(),
        }
    }
}

// ───────────────────────────── base64 / 图片 ─────────────────────────────

/// base64 标准字母表（不引入 base64 crate，内置实现——同老架构）
const BASE64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// 标准 base64 编码（含尾部 '=' 填充；输出长度恒为 4 的倍数）
pub fn base64_encode(bytes: &[u8]) -> String {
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

/// 标准 base64 解码（P3 截图粘贴）：输入须含 '=' 填充且总长为 4 的倍数（同老架构严格口径）
pub fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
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
            _ => 63,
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

/// 常见图片扩展名 → MIME（白名单外扩展名拒绝读取）
pub fn image_mime(ext: &str) -> Option<&'static str> {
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

/// 剪贴板图片字节 → 扩展名（魔数嗅探；不信任前端声明的 MIME）
pub fn sniff_image_ext(bytes: &[u8]) -> Option<&'static str> {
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

/// 读取本地图片 → data URL（扩展名白名单 + 8MB 上限 + base64 内联）
pub fn read_image(path: &str) -> Result<String, String> {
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

/// 固定 UTC+8 的 yyyymmdd-hhmmss（老架构取系统本地时间；见模块头差异 2）
fn local_timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + 8 * 3600;
    let days = secs.div_euclid(86400);
    let tod = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}

/// 天数 → (年, 月, 日)（Howard Hinnant civil_from_days）
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 截图粘贴落盘：md 同目录 `assets/截图-<stamp>.<ext>`，同秒重名 `-2/-3…`（上限 99）；
/// 返回相对 md 目录的引用路径（'/' 分隔，可直接入 Markdown）
pub fn save_pasted_image(md_path: &str, data_base64: &str) -> Result<String, String> {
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
            return Err("同秒截图过多，请稍后再试".to_string());
        }
    };
    std::fs::write(assets.join(&file_name), &bytes).map_err(|e| format!("无法写入截图: {e}"))?;
    Ok(format!("assets/{file_name}"))
}

// ───────────────────────────── 行窗口读取 ─────────────────────────────

/// 大文件信息（fileLarge 回包载荷）：大小 + 嗅探编码 + 扩展名格式 + 头部 BOM 位。
/// 字段名/语义照抄老架构 `host::LargeInfo`（src/host.rs:261）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LargeInfo {
    pub size_bytes: u64,
    pub encoding: String,
    pub format: String,
    pub bom: bool,
}

/// 大文件嗅探（A.18）：只读前 64KB 检测编码（BOM 优先 + UTF-8 严格校验 + GBK 回退，
/// 与 `appio::detect_and_decode` 同口径）+ 扩展名识别格式。**不整体读入**。
pub fn sniff_large(path: &str) -> Result<LargeInfo, String> {
    use std::io::Read;
    let p = std::path::Path::new(path);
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
    // 编码名沿用 appio 口径（含 "UTF-8 BOM" 这一写法），前端按名原样回传 readLines
    let (_, enc_name) = crabpad_text::detect_and_decode(&buf);
    let bom = buf.starts_with(&[0xEF, 0xBB, 0xBF])
        || buf.starts_with(&[0xFF, 0xFE])
        || buf.starts_with(&[0xFE, 0xFF]);
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    Ok(LargeInfo {
        size_bytes: meta.len(),
        encoding: enc_name.to_string(),
        format: crabpad_text::file_format_display(&ext).to_string(),
        bom,
    })
}

/// fileLarge 出站包（字段名照抄老架构 `bridge::outbound_file_large`）
pub fn outbound_file_large(
    path: &str,
    size_bytes: u64,
    encoding: &str,
    format: &str,
    bom: bool,
) -> String {
    serde_json::json!({
        "t": "fileLarge", "path": path, "sizeBytes": size_bytes,
        "encoding": encoding, "format": format, "bom": bom,
    })
    .to_string()
}

/// 行窗口读取结果：窗口文本（\n 连接）+ 实际起点/行数 + 全文件总行数
#[derive(Debug, PartialEq, Eq)]
pub struct LinesWindow {
    pub start_line: u64,
    pub count: u64,
    pub total_lines: u64,
    pub text: String,
}

/// 行窗口流式读取：BufReader 按 `\n` 字节切行（UTF-8/GBK 的多字节序列不含 0x0A，逐行解码安全），
/// 收集 `[start_line, start_line+count)` 的解码文本。
/// 取舍（同老架构）：totalLines 每请求全文件扫描一次（无宿主侧缓存，换取实现无状态）。
pub fn read_lines(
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
        if total == 1 && enc == Enc::Utf8 && buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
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

// ───────────────────────────── 切片写回 ─────────────────────────────

/// 切片写回：原子替换原文件 `[start_line, end_line]`（1-based 闭区间）为 text。
/// 两遍流式（同老 `host::write_slice`，逐字节语义对齐——行尾/BOM/尾随换行都保真）：
/// 第一遍数行 + 记录区间首尾字节偏移 + 主导行尾 + 末行是否带换行；
/// 第二遍头/尾原样字节拷贝到同目录临时文件，中间写切片，rename 覆盖原文件。
/// `total_lines_before` 不符（文件被外部改动）拒绝。返回写回后的新总行数。
pub fn write_slice(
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
    if enc == Enc::Utf8 {
        let probe = r.fill_buf().map_err(|e| format!("无法读取: {e}"))?;
        if probe.starts_with(&[0xEF, 0xBB, 0xBF]) {
            bom = vec![0xEF, 0xBB, 0xBF];
        }
    }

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
    let slice_lines = if normalized.is_empty() {
        0
    } else {
        normalized.matches('\n').count() as u64 + 1
    };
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

// ───────────────────────────── 流式全文查找 ─────────────────────────────

/// 流式查找事件（后台线程驱动；回调返回 false = 上层已取消，立即停扫）
#[derive(Debug, PartialEq, Eq)]
pub enum SearchEvent {
    /// 进度：scanned = 已扫行数；hits = 累计命中数；字节偏移供前端画真实字节比例进度条
    Progress {
        scanned: u64,
        hits: usize,
        scanned_bytes: u64,
        total_bytes: u64,
    },
    /// 命中批次上送（行号 1-based 升序）：首命中单条急送，其后每满 SEARCH_BATCH_HITS 一批
    Batch(Vec<u64>),
}

/// 流式查找结局
#[derive(Debug, PartialEq, Eq)]
pub enum SearchOutcome {
    /// 扫描完成：rest = 未满一批的剩余命中；truncated = 达上限提前停扫
    Done { rest: Vec<u64>, truncated: bool },
    /// 上层取消（回调返回 false）：不再上送任何内容
    Cancelled,
}

/// 流式全文查找：逐行解码 + `edit::find::line_matches`（与老架构 `find::line_matches` 同语义）。
/// `on_event` 上送进度/命中批次并兼作取消检查点（返回 false 立即停扫）。
pub fn search_file(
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
    let mut flushed = false;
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
            if enc == Enc::Utf8 && buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
                buf.drain(0..3);
            }
        }
        if crabpad_editor::find::line_matches(conditions, &enc.decode(&buf)) {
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
        // 进度节律：行闸（算力节流下限）或时间闸（可感知节律）任一满足即报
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
            if !due_line {
                last_progress_line = (line_no / SEARCH_PROGRESS_EVERY_LINES) * SEARCH_PROGRESS_EVERY_LINES;
            }
        }
    }
    Ok(SearchOutcome::Done {
        rest: pending,
        truncated,
    })
}

/// 命中行提取结果（大文件查找「导出命中行」）
#[derive(Debug, PartialEq, Eq)]
pub struct ExtractResult {
    /// 命中行按文件序拼接（\n 分隔，无尾随换行）
    pub text: String,
    pub hits: usize,
    pub truncated: bool,
}

/// 命中行流式提取：复用 `find::line_matches` 谓词（与 `search_file` 同语义同扫描口径），
/// 收集命中行**全文**而非仅行号；上限 = 行数 + 字符总量双闸。
pub fn extract_matched_lines(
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
            if enc == Enc::Utf8 && buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
                buf.drain(0..3);
            }
        }
        let line = enc.decode(&buf);
        if crabpad_editor::find::line_matches(conditions, &line) {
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
    Ok(ExtractResult {
        text: out,
        hits,
        truncated,
    })
}

// ───────────────────────────── 回包构造（键名逐个照抄老 bridge.rs） ─────────────────────────────

/// 文件 IO 错误（op: "readLines" | "slice" | …）：
/// **键名必须与前端 `FileIOErrorMessage { t, op, error }` 完全一致**——新架构 appshell
/// 曾把该包写成 `{op, path, message}`，前端校验 `typeof o.error === 'string'` 不通过 →
/// 整包被丢弃 → 文件 IO 失败静默无提示（A.15 顺手修复的既有缺陷，见台账）。
pub fn outbound_file_io_error(op: &str, error: &str) -> String {
    serde_json::json!({ "t": "fileIOError", "op": op, "error": error }).to_string()
}

/// 图片读取回包：成功无 error 字段、dataUrl = data:<mime>;base64,…；失败 dataUrl 空串
pub fn outbound_image_data(path: &str, data_url: &str, error: Option<&str>) -> String {
    match error {
        Some(e) => {
            serde_json::json!({ "t": "imageData", "path": path, "dataUrl": data_url, "error": e })
        }
        None => serde_json::json!({ "t": "imageData", "path": path, "dataUrl": data_url }),
    }
    .to_string()
}

/// 截图粘贴成功：path = 相对 md 目录的引用路径
pub fn outbound_image_pasted(path: &str) -> String {
    serde_json::json!({ "t": "imagePasted", "path": path }).to_string()
}

/// 截图粘贴失败：error 为用户可读提示
pub fn outbound_image_paste_failed(error: &str) -> String {
    serde_json::json!({ "t": "imagePasteFailed", "error": error }).to_string()
}

/// 行窗口回包：startLine/count 为实际服务值（count 在 EOF 处可小于请求）
pub fn outbound_lines_read(
    path: &str,
    start_line: u64,
    count: u64,
    total_lines: u64,
    text: &str,
) -> String {
    serde_json::json!({
        "t": "linesRead", "path": path, "startLine": start_line,
        "count": count, "totalLines": total_lines, "text": text,
    })
    .to_string()
}

/// 流式查找进度回包：scannedBytes/totalBytes 供前端画真实字节比例进度条
pub fn outbound_search_progress(
    path: &str,
    seq: i64,
    scanned_lines: u64,
    hits: usize,
    scanned_bytes: u64,
    total_bytes: u64,
) -> String {
    serde_json::json!({
        "t": "searchProgress", "path": path, "seq": seq,
        "scannedLines": scanned_lines, "hits": hits,
        "scannedBytes": scanned_bytes, "totalBytes": total_bytes,
    })
    .to_string()
}

/// 流式查找回包：lines = 本批新增命中行号（1-based 升序）；done=false 为增量批次
pub fn outbound_search_result(
    path: &str,
    seq: i64,
    lines: &[u64],
    truncated: bool,
    done: bool,
) -> String {
    serde_json::json!({
        "t": "searchResult", "path": path, "seq": seq,
        "lines": lines, "truncated": truncated, "done": done,
    })
    .to_string()
}

/// 命中行提取回包
pub fn outbound_search_extract_result(
    path: &str,
    text: &str,
    hits: usize,
    truncated: bool,
) -> String {
    serde_json::json!({
        "t": "searchExtractResult", "path": path, "text": text,
        "hits": hits, "truncated": truncated,
    })
    .to_string()
}

/// 切片写回成功：totalLines = 写回后的新总行数（前端据此刷新映射）
pub fn outbound_slice_saved(path: &str, total_lines: u64) -> String {
    serde_json::json!({ "t": "sliceSaved", "path": path, "totalLines": total_lines }).to_string()
}

// ───────────────────────────── 载荷解析 ─────────────────────────────

fn rule_from(s: &str) -> Option<Rule> {
    Some(match s {
        "contains" => Rule::Contains,
        "notContains" => Rule::NotContains,
        "startsWith" => Rule::StartsWith,
        "endsWith" => Rule::EndsWith,
        "wholeWord" => Rule::WholeWord,
        _ => return None,
    })
}

fn connector_from(s: &str) -> Option<Connector> {
    Some(match s {
        "and" => Connector::And,
        "or" => Connector::Or,
        "not" => Connector::Not,
        _ => return None,
    })
}

/// 解析 `conditions` 数组（老 `bridge.rs::parse_find_conditions` 的等价物）。
/// 任一条目非法 → Err（调用方按老语义**静默忽略**整条命令：老 bridge parse_inbound
/// 失败即丢包，不回 error 包）。
pub fn parse_conditions(v: &serde_json::Value) -> Result<Vec<Condition>, String> {
    let arr = v["conditions"]
        .as_array()
        .ok_or_else(|| "conditions 必须是数组".to_string())?;
    if arr.is_empty() {
        return Err("conditions 不能为空".to_string());
    }
    let mut out = Vec::with_capacity(arr.len());
    for (i, c) in arr.iter().enumerate() {
        let text = c["text"].as_str().unwrap_or("");
        if text.is_empty() {
            return Err(format!("conditions[{i}].text 缺失"));
        }
        let rule = rule_from(c["rule"].as_str().unwrap_or(""))
            .ok_or_else(|| format!("conditions[{i}].rule 非法"))?;
        let connector = match c.get("connector") {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(s)) => {
                Some(connector_from(s).ok_or_else(|| format!("conditions[{i}].connector 非法"))?)
            }
            Some(_) => return Err(format!("conditions[{i}].connector 类型非法")),
        };
        out.push(Condition {
            connector,
            rule,
            text: text.to_string(),
            case_sensitive: c["caseSensitive"].as_bool().unwrap_or(false),
        });
    }
    Ok(out)
}

// ───────────────────────────── 单测 ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_tree(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("crabpad-large-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cond(text: &str) -> Condition {
        Condition {
            connector: None,
            rule: Rule::Contains,
            text: text.to_string(),
            case_sensitive: false,
        }
    }

    #[test]
    fn base64_known_vectors() {
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"a"), "YQ==");
        assert_eq!(base64_encode(b"ab"), "YWI=");
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert!(base64_decode("aGVsbG8").is_err(), "缺填充须拒绝（老架构严格口径）");
        assert!(base64_decode("aGVs!G8=").is_err(), "非法字符须拒绝");
    }

    // ---- A.18 大文件嗅探 + fileLarge 出站包（字段名/语义照抄老架构）----

    #[test]
    fn sniff_large_detects_encoding_format_and_bom() {
        let dir = tmp_tree("sniff");
        // UTF-8 无 BOM + .md
        let a = dir.join("a.md");
        std::fs::write(&a, "# 标题\n正文\n").unwrap();
        let ia = sniff_large(a.to_str().unwrap()).unwrap();
        assert_eq!(ia.encoding, "UTF-8");
        assert_eq!(ia.format, "Markdown");
        assert!(!ia.bom);
        assert_eq!(ia.size_bytes, 16); // "# 标题\n正文\n" = 16 bytes in UTF-8 (标/题/正/文 each 3 bytes)
        // UTF-8 BOM
        let b = dir.join("b.json");
        let mut bb = vec![0xEF, 0xBB, 0xBF];
        bb.extend_from_slice(b"{\"a\":1}");
        std::fs::write(&b, &bb).unwrap();
        let ib = sniff_large(b.to_str().unwrap()).unwrap();
        assert_eq!(ib.encoding, "UTF-8 BOM");
        assert_eq!(ib.format, "JSON");
        assert!(ib.bom, "BOM 位须为真");
        // GBK（非法 UTF-8 字节）→ GBK 回退
        let c = dir.join("c.log");
        std::fs::write(&c, [0xB2, 0xE2, 0xCA, 0xD4]).unwrap();
        let ic = sniff_large(c.to_str().unwrap()).unwrap();
        assert_eq!(ic.encoding, "GBK");
        assert_eq!(ic.format, "Log");
        assert!(!ic.bom);
        // 不存在的路径须报错而非 panic
        assert!(sniff_large(dir.join("nope.md").to_str().unwrap()).is_err());
    }

    #[test]
    fn sniff_large_only_reads_head_of_huge_file() {
        // 只读 64KB：构造 1MB 文件（首行 UTF-8 中文、其余为 0xB2 0xE2 噪声），
        // 断言嗅探仍能给出编码/格式，且不会因整体读入而变慢/爆内存。
        let dir = tmp_tree("sniff-big");
        let p = dir.join("big.txt");
        let mut v = String::from("# 头\n").into_bytes();
        v.extend(std::iter::repeat([0xB2u8, 0xE2]).take(512 * 1024).flatten());
        std::fs::write(&p, &v).unwrap();
        let i = sniff_large(p.to_str().unwrap()).unwrap();
        assert_eq!(i.size_bytes as usize, v.len());
        assert_eq!(i.format, "纯文本");
        assert!(!i.encoding.is_empty());
    }

    #[test]
    fn outbound_file_large_shape_matches_legacy() {
        let s = outbound_file_large("C:/big.log", 104857600, "GBK", "Log", false);
        let v: serde_json::Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["t"], "fileLarge");
        assert_eq!(v["path"], "C:/big.log");
        assert_eq!(v["sizeBytes"], 104857600u64);
        assert_eq!(v["encoding"], "GBK");
        assert_eq!(v["format"], "Log");
        assert_eq!(v["bom"], false);
        // 键集合与老架构一致（不得多出 totalLines 之类自造键）
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(|s| s.as_str()).collect();
        assert_eq!(keys, vec!["bom", "encoding", "format", "path", "sizeBytes", "t"]);
    }

    #[test]
    fn read_lines_window_and_total() {
        let dir = tmp_tree("lines");
        let p = dir.join("a.txt");
        std::fs::write(&p, "l1\nl2\nl3\nl4\nl5\n").unwrap();
        let w = read_lines(p.to_str().unwrap(), Some("UTF-8"), 2, 2).unwrap();
        assert_eq!((w.start_line, w.count, w.total_lines), (2, 2, 5));
        assert_eq!(w.text, "l2\nl3");
        // EOF 处 count 自然变小
        let w2 = read_lines(p.to_str().unwrap(), Some("UTF-8"), 4, 500).unwrap();
        assert_eq!((w2.count, w2.total_lines), (2, 5));
        assert_eq!(w2.text, "l4\nl5");
        // startLine 从 1 起
        assert!(read_lines(p.to_str().unwrap(), Some("UTF-8"), 0, 1).is_err());
        // count clamp 到 MAX_WINDOW_LINES
        let w3 = read_lines(p.to_str().unwrap(), Some("UTF-8"), 1, 99999).unwrap();
        assert_eq!(w3.count, 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_lines_crlf_bom_and_gbk() {
        let dir = tmp_tree("linesenc");
        let p = dir.join("crlf.txt");
        // UTF-8 + BOM + CRLF：BOM 不入窗口文本，\r 剥掉
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("甲\r\n乙\r\n".as_bytes());
        std::fs::write(&p, &bytes).unwrap();
        let w = read_lines(p.to_str().unwrap(), Some("UTF-8 BOM"), 1, 10).unwrap();
        assert_eq!(w.text, "甲\n乙");
        assert_eq!(w.total_lines, 2);
        // GBK：逐行按名解码
        let g = dir.join("gbk.txt");
        let mut gb = Vec::new();
        gb.extend(encoding_rs::GBK.encode("中文行\n二行\n").0.iter());
        std::fs::write(&g, &gb).unwrap();
        let wg = read_lines(g.to_str().unwrap(), Some("GBK"), 1, 10).unwrap();
        assert_eq!(wg.text, "中文行\n二行");
        // UTF-16 明确拒绝（多字节切行不安全）
        assert!(read_lines(g.to_str().unwrap(), Some("UTF-16LE"), 1, 1).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_slice_replaces_middle_and_checks_total() {
        let dir = tmp_tree("slice");
        let p = dir.join("a.txt");
        std::fs::write(&p, "l1\nl2\nl3\nl4\nl5\n").unwrap();
        let new_total = write_slice(p.to_str().unwrap(), Some("UTF-8"), 2, 3, 5, "X\nY\nZ").unwrap();
        assert_eq!(new_total, 6, "5 - 2 + 3");
        // 尾段存在（endLine 3 < total 5）→ 切片须补尾随换行，否则尾段会粘在 "Z" 后面。
        // 这不是实现选择，是老实现 `need_trailing = tail_exists || last_ends_nl` 的语义。
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "l1\nX\nY\nZ\nl4\nl5\n");
        // totalLinesBefore 不符 → 拒绝且不动文件
        let before = std::fs::read_to_string(&p).unwrap();
        let e = write_slice(p.to_str().unwrap(), Some("UTF-8"), 1, 1, 999, "q").unwrap_err();
        assert!(e.contains("行数已变化"), "实际: {e}");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_slice_crlf_bom_gbk_edges() {
        let dir = tmp_tree("sliceenc");
        // CRLF + BOM：写入按主导行尾 CRLF，BOM 保留
        let p = dir.join("crlf.txt");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("a\r\nb\r\nc\r\n".as_bytes());
        std::fs::write(&p, &bytes).unwrap();
        write_slice(p.to_str().unwrap(), Some("UTF-8 BOM"), 1, 1, 3, "A1\nA2").unwrap();
        let got = std::fs::read(&p).unwrap();
        assert_eq!(&got[..3], &[0xEF, 0xBB, 0xBF], "BOM 须保留（start_line==1 补写）");
        assert_eq!(&got[3..], "A1\r\nA2\r\nb\r\nc\r\n".as_bytes());
        // GBK 切片重编码
        let g = dir.join("gbk.txt");
        let mut gb = Vec::new();
        gb.extend(encoding_rs::GBK.encode("一\n二\n三\n").0.iter());
        std::fs::write(&g, &gb).unwrap();
        write_slice(g.to_str().unwrap(), Some("GBK"), 2, 2, 3, "中文二").unwrap();
        let raw = std::fs::read(&g).unwrap();
        let (dec, _, _) = encoding_rs::GBK.decode(&raw);
        assert_eq!(dec, "一\n中文二\n三\n");
        // 末行无换行 + 替换末行 → 不补尾随换行
        let t = dir.join("tail.txt");
        std::fs::write(&t, "x\ny").unwrap();
        write_slice(t.to_str().unwrap(), Some("UTF-8"), 2, 2, 2, "Y").unwrap();
        assert_eq!(std::fs::read_to_string(&t).unwrap(), "x\nY");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_file_streams_batches_and_finishes() {
        let dir = tmp_tree("search");
        let p = dir.join("a.log");
        let mut body = String::new();
        for i in 1..=1200 {
            if i % 100 == 0 {
                body.push_str(&format!("ERROR line {i}\n"));
            } else {
                body.push_str(&format!("ok line {i}\n"));
            }
        }
        std::fs::write(&p, &body).unwrap();
        let mut batches: Vec<Vec<u64>> = Vec::new();
        let mut progress = 0usize;
        let out = search_file(
            p.to_str().unwrap(),
            Some("UTF-8"),
            &[cond("ERROR")],
            &mut |ev| {
                match ev {
                    SearchEvent::Batch(b) => batches.push(b),
                    SearchEvent::Progress { .. } => progress += 1,
                }
                true
            },
        )
        .unwrap();
        let rest_all: Vec<u64>;
        match out {
            // 老实现：首命中单条急送，其后不满一批的命中留在 `rest` 随终包回送
            // （前端 batches + rest 拼接才是全量命中）——故 rest 非空是**正确**行为。
            SearchOutcome::Done { rest, truncated } => {
                assert!(!truncated, "12 条远未到 10000 上限");
                assert_eq!(
                    rest,
                    (2..=12).map(|i| i * 100).collect::<Vec<u64>>(),
                    "rest = 未满一批的剩余命中（首条已急送）"
                );
                rest_all = rest;
            }
            SearchOutcome::Cancelled => panic!("不应取消"),
        }
        // 首命中单条急送：第一条批次恰为 1 条
        assert_eq!(batches[0], vec![100u64]);
        assert_eq!(batches.len(), 1, "其余 11 条不满一批，随终包 rest 回送");
        let mut all: Vec<u64> = batches.iter().flatten().copied().collect();
        all.extend(rest_all);
        all.sort_unstable();
        assert_eq!(all, (1..=12).map(|i| i * 100).collect::<Vec<u64>>());
        assert_eq!(progress, 0, "1200 行两道闸（8192 行 / 350ms）都不触发 → 无进度事件");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_file_cancel_stops_immediately() {
        let dir = tmp_tree("cancel");
        let p = dir.join("a.log");
        let body: String = (1..=50_000).map(|i| format!("ERROR {i}\n")).collect();
        std::fs::write(&p, &body).unwrap();
        let mut seen = 0usize;
        let out = search_file(
            p.to_str().unwrap(),
            Some("UTF-8"),
            &[cond("ERROR")],
            &mut |_ev| {
                seen += 1;
                false // 立刻取消
            },
        )
        .unwrap();
        assert_eq!(out, SearchOutcome::Cancelled);
        assert_eq!(seen, 1, "取消后不得再上送任何内容");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_file_reports_progress_on_the_line_gate() {
        let dir = tmp_tree("progress");
        let p = dir.join("big.log");
        // 行闸 = 8192 行：造 30000 行、每 4 行一条命中（7500 命中 < 10000 上限，
        // 故不会触发命中上限截断扫，能真正跨过两道行闸）；行内含命中验证进度上报
        let mut body = String::with_capacity(30000 * 12);
        for i in 1..=30_000u64 {
            if i % 4 == 0 {
                body.push_str(&format!("ERROR {i}\n"));
            } else {
                body.push_str(&format!("ok {i}\n"));
            }
        }
        std::fs::write(&p, &body).unwrap();
        let mut scanned: Vec<u64> = Vec::new();
        let mut batches = 0usize;
        let out = search_file(
            p.to_str().unwrap(),
            Some("UTF-8"),
            &[cond("ERROR")],
            &mut |ev| {
                match ev {
                    SearchEvent::Progress { scanned: s, total_bytes, .. } => {
                        assert_eq!(total_bytes, body.len() as u64, "totalBytes 取文件长度");
                        scanned.push(s);
                    }
                    SearchEvent::Batch(_) => batches += 1,
                }
                true
            },
        )
        .unwrap();
        assert!(matches!(out, SearchOutcome::Done { .. }));
        assert!(scanned.len() >= 2, "20000 行应触发至少两次行闸进度，实际 {}", scanned.len());
        assert!(scanned[0] >= SEARCH_PROGRESS_EVERY_LINES, "首个进度不早于行闸");
        assert!(scanned.windows(2).all(|w| w[0] <= w[1]), "进度必须单调不减");
        // 命中 7500 条 > 500 批阈值 → 多个批次（首条急送 + 满批上送），rest 收尾
        assert!(batches >= 2, "命中远多于 500 条，应有多个批次（含首条急送）");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_collects_full_lines_with_cap() {
        let dir = tmp_tree("extract");
        let p = dir.join("a.txt");
        std::fs::write(&p, "hit 甲\nmiss\nhit 乙\n").unwrap();
        let r = extract_matched_lines(p.to_str().unwrap(), Some("UTF-8"), &[cond("hit")]).unwrap();
        assert_eq!(r.text, "hit 甲\nhit 乙", "命中行全文、\\n 连接、无尾随换行");
        assert_eq!(r.hits, 2);
        assert!(!r.truncated);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_image_guards_and_data_url() {
        let dir = tmp_tree("img");
        let p = dir.join("i.png");
        std::fs::write(&p, [0x89u8, 0x50, 0x4E, 0x47, 0x0D]).unwrap();
        let url = read_image(p.to_str().unwrap()).unwrap();
        assert!(url.starts_with("data:image/png;base64,"), "实际: {url}");
        // 白名单外扩展名拒绝
        let bad = dir.join("i.txt");
        std::fs::write(&bad, b"x").unwrap();
        assert!(read_image(bad.to_str().unwrap()).is_err());
        // 不存在
        assert!(read_image(dir.join("nope.png").to_str().unwrap()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_pasted_image_naming_and_dedup() {
        let dir = tmp_tree("paste");
        let md = dir.join("doc.md");
        std::fs::write(&md, "# x").unwrap();
        let png = [0x89u8, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        let b64 = base64_encode(&png);
        let rel1 = save_pasted_image(md.to_str().unwrap(), &b64).unwrap();
        let rel2 = save_pasted_image(md.to_str().unwrap(), &b64).unwrap();
        assert!(rel1.starts_with("assets/截图-") && rel1.ends_with(".png"), "实际: {rel1}");
        assert_ne!(rel1, rel2, "同秒重名须追加序号");
        assert!(rel2.contains("-2.png"), "实际: {rel2}");
        assert!(dir.join("assets").join(rel1.trim_start_matches("assets/")).exists());
        // 未保存标签由调用方拦截；此处校验空数据与非法格式
        assert!(save_pasted_image(md.to_str().unwrap(), "").is_err());
        assert!(save_pasted_image(md.to_str().unwrap(), &base64_encode(b"not an image")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn outbound_shapes_match_frontend_contract() {
        let v: serde_json::Value =
            serde_json::from_str(&outbound_lines_read("C:/a", 2, 3, 9, "x")).unwrap();
        assert_eq!(v["t"], "linesRead");
        assert_eq!((v["startLine"].as_u64(), v["count"].as_u64(), v["totalLines"].as_u64()), (Some(2), Some(3), Some(9)));
        let s: serde_json::Value =
            serde_json::from_str(&outbound_search_result("p", 7, &[1, 2], true, false)).unwrap();
        assert_eq!((s["t"].as_str(), s["seq"].as_i64(), s["done"].as_bool()), (Some("searchResult"), Some(7), Some(false)));
        assert_eq!(s["truncated"].as_bool(), Some(true));
        let pr: serde_json::Value =
            serde_json::from_str(&outbound_search_progress("p", 7, 10, 2, 100, 500)).unwrap();
        assert_eq!((pr["scannedLines"].as_u64(), pr["scannedBytes"].as_u64(), pr["totalBytes"].as_u64()), (Some(10), Some(100), Some(500)));
        let sv: serde_json::Value = serde_json::from_str(&outbound_slice_saved("p", 42)).unwrap();
        assert_eq!((sv["t"].as_str(), sv["totalLines"].as_u64()), (Some("sliceSaved"), Some(42)));
        let ex: serde_json::Value =
            serde_json::from_str(&outbound_search_extract_result("p", "a\nb", 2, false)).unwrap();
        assert_eq!((ex["hits"].as_u64(), ex["truncated"].as_bool()), (Some(2), Some(false)));
        // 图片：成功无 error 键、失败 dataUrl 空串
        let ok: serde_json::Value = serde_json::from_str(&outbound_image_data("p", "data:x", None)).unwrap();
        assert!(ok.get("error").is_none());
        let bad: serde_json::Value = serde_json::from_str(&outbound_image_data("p", "", Some("不支持"))).unwrap();
        assert_eq!((bad["dataUrl"].as_str(), bad["error"].as_str()), (Some(""), Some("不支持")));
        let ip: serde_json::Value = serde_json::from_str(&outbound_image_pasted("assets/a.png")).unwrap();
        assert_eq!(ip["t"], "imagePasted");
        let ipf: serde_json::Value = serde_json::from_str(&outbound_image_paste_failed("先保存")).unwrap();
        assert_eq!(ipf["error"], "先保存");
    }

    #[test]
    fn parse_conditions_matches_bridge_whitelist() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"conditions":[{"connector":null,"rule":"contains","text":"ERROR","caseSensitive":true},
                             {"connector":"not","rule":"contains","text":"retry"}]}"#,
        )
        .unwrap();
        let c = parse_conditions(&v).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].rule, Rule::Contains);
        assert!(c[0].case_sensitive);
        assert_eq!(c[0].connector, None);
        assert_eq!(c[1].connector, Some(Connector::Not));
        // 老架构拒绝的形态：空数组 / 非法 rule / 非法 connector / 缺 text
        for bad in [
            r#"{"conditions":[]}"#,
            r#"{"conditions":[{"rule":"regex","text":"x"}]}"#,
            r#"{"conditions":[{"rule":"contains","text":"x","connector":"xor"}]}"#,
            r#"{"conditions":[{"rule":"contains"}]}"#,
            r#"{}"#,
        ] {
            let v: serde_json::Value = serde_json::from_str(bad).unwrap();
            assert!(parse_conditions(&v).is_err(), "应拒绝: {bad}");
        }
    }

    #[test]
    fn large_encoding_names_and_utf16_rejection() {
        assert_eq!(large_encoding(None).unwrap(), Enc::Utf8);
        assert_eq!(large_encoding(Some("GBK")).unwrap(), Enc::Gbk);
        assert!(large_encoding(Some("UTF-16LE")).unwrap_err().contains("UTF-16"));
        assert!(large_encoding(Some("x-mac-roman")).is_err());
    }
}
