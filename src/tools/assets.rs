//! 第十五批 C：随包资产的两件对账工具（原 `tools/prepare-fonts.ps1`、
//! `tools/sha256-const.mjs`）。
//!
//! 这两件东西的共同点是「**答案只取决于仓库内容**」：
//!
//! · [`fonts`]：随包 CJK 兜底字体的在场 + 哈希闸门。第十二批的血训是「打包脚本里
//!   凡『缺了就跳过』的都是随机项」——所以这里缺文件与哈希不符都必须非零退出，
//!   且**逐个文件**把期望/实得两个哈希打出来（只说「不匹配」会让人去猜是哪一个字节变了）。
//! · [`sha_const`]：`crates/crabpad-runtime/src/sha256.rs` 的 K/H 常量表由素数根的小数位**推导**而非手抄。
//!   原 mjs 只打印表、由人贴进 Rust——「贴错一位」只会让校验恒失败，且没有任何闸门
//!   会发现。搬进 Rust 后顺手把它从「生成器」升级成「生成器 + 对账闸」：
//!   推导值与编译期常量不相等即非零退出（并有 `cargo test` 的同一条断言）。
//!
//! 零新增依赖：哈希用 crate 内自研 [`crate::sha256`]，整数开方手写二分（u128 足够）。

use std::io::Read;
use std::path::Path;

use super::{fail, Repo};

/// 随包字体清单：文件名 → 期望 SHA-256（十六进制小写）。
///
/// 2026-10-22 实测：Adobe 维护的 Noto Sans SC 静态实例（30898 字形，name 表带
/// OFL 1.1 声明）。**保序**——输出与「不合规清单」的拼接顺序以此为准。
const WANT_FONT: &[(&str, &str)] = &[
    ("NotoSansSC-Regular.ttf", "ae82f4e2a55e1316a55bcc1d05e9555ce08d8bda07e893b486896b626fd852ff"),
    ("NotoSansSC-Bold.ttf", "297c1dd08c6176525405620d8425213906a7759cc3fe2b8dfa22991163bead36"),
    ("OFL.txt", "e35ffdebb2225b49814c31889cbb3ce69cb3509e6a9f431edaba5e1a6de8cd15"),
];

/// 原 `tools/prepare-fonts.ps1`：只校验、不下载（本机无外网出口，且「哈希对得上」
/// 不等于「来源可追溯」——缺文件一律走 `git checkout -- assets/fonts` 恢复）。
pub fn fonts(repo: &Repo, args: &[String]) -> i32 {
    // 与原脚本一致：根 = 脚本目录的上一级；这里允许第一个参数覆盖，便于在别处复跑。
    let root = args.first().map(Path::new).unwrap_or(repo.root.as_path());
    let dir = root.join("assets").join("fonts");
    let mut bad: Vec<String> = Vec::new();
    for (name, want) in WANT_FONT {
        let p = dir.join(name);
        if !p.exists() {
            println!("prepare-fonts: 缺失 {name}（恢复：git checkout -- assets/fonts）");
            bad.push((*name).to_string());
            continue;
        }
        let (hex, size) = match sha256_file(&p) {
            Ok(v) => v,
            Err(e) => {
                // 原脚本这里是 `throw`（终止错误）；单独归因后继续走完清单更好——
                // 一次就能看到「哪个文件读不出来」而不是「脚本中断在第几个」。
                println!("prepare-fonts: {name} 读取/计算失败：{e}");
                bad.push((*name).to_string());
                continue;
            }
        };
        if hex != *want {
            println!("prepare-fonts: {name} sha256 不匹配（期望 {want} 实得 {hex}）");
            bad.push((*name).to_string());
            continue;
        }
        println!("prepare-fonts: {name} OK（{} MB）", mb(size));
    }
    if !bad.is_empty() {
        return fail(format!(
            "prepare-fonts: 随包字体不合规（{}）——打包会缺 CJK 兜底，先修资产",
            bad.join(", ")
        ));
    }
    println!(
        "prepare-fonts: 完成（{}，{} 个文件）",
        dir.display(),
        WANT_FONT.len()
    );
    0
}

/// 字节 → MB 两位小数（对应 `[math]::Round(len/1MB, 2)`；小数尾零同样不显示）。
fn mb(size: u64) -> String {
    let v = size as f64 / (1024.0 * 1024.0);
    let rounded = (v * 100.0).round() / 100.0;
    format!("{rounded}")
}

/// 流式 SHA-256（字体 10MB 量级，不能整读进内存）。返回（十六进制小写, 字节数）。
pub(crate) fn sha256_file(path: &Path) -> Result<(String, u64), String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut h = crate::sha256::Sha256::new();
    let mut total = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        total += n as u64;
    }
    let digest = h.finish();
    Ok((digest.iter().map(|b| format!("{b:02x}")).collect(), total))
}

// ─────────────────────────── SHA-256 常量推导 ───────────────────────────

/// 前 n 个素数（试除；n ≤ 64，第 64 个素数 = 313）。
fn primes(count: usize) -> Vec<u128> {
    let mut out = Vec::with_capacity(count);
    let mut c = 2u128;
    while out.len() < count {
        let mut isp = true;
        let mut d = 2u128;
        while d * d <= c {
            if c % d == 0 {
                isp = false;
                break;
            }
            d += 1;
        }
        if isp {
            out.push(c);
        }
        c += 1;
    }
    out
}

/// ⌊√n⌋（二分，用除法比较避免 u128 溢出）。
fn isqrt(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    let (mut lo, mut hi) = (1u128, n);
    while lo < hi {
        let mid = lo + (hi - lo + 1) / 2;
        if mid <= n / mid {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/// ⌊∛n⌋（同法，`mid ≤ n/mid/mid` 即 `mid³ ≤ n`）。
fn icbrt(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    // 上界：∛(2^128) < 2^43
    let (mut lo, mut hi) = (1u128, n.min(1u128 << 43));
    while lo < hi {
        let mid = lo + (hi - lo + 1) / 2;
        if mid <= n / mid / mid {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/// `⌊root(p) 的小数前 32 位⌋`。
///
/// 定标 2^32 而非原 mjs 的 2^96：`isqrt(p<<64) = ⌊√p·2^32⌋ = I·2^32 + ⌊f·2^32⌋`
/// （I 为整数部分，`I·2^32` 是整数，故小数位的 32 位**恰好**落在低 32 位上），
/// 立方根同理（`p<<96` ≤ 2^105，`icbrt` ≤ 2^43，全在 u128 内）。
/// 两条路径算出的 32 位相同，而这里不需要 BigInt。
fn frac32_sqrt(p: u128) -> u32 {
    (isqrt(p << 64) & 0xFFFF_FFFF) as u32
}

fn frac32_cbrt(p: u128) -> u32 {
    (icbrt(p << 96) & 0xFFFF_FFFF) as u32
}

/// FIPS 180-4 初始哈希值（前 8 个素数平方根的小数前 32 位）。
pub fn derive_h0() -> [u32; 8] {
    let mut out = [0u32; 8];
    for (i, p) in primes(8).iter().enumerate() {
        out[i] = frac32_sqrt(*p);
    }
    out
}

/// FIPS 180-4 轮常量（前 64 个素数立方根的小数前 32 位）。
pub fn derive_k() -> [u32; 64] {
    let mut out = [0u32; 64];
    for (i, p) in primes(64).iter().enumerate() {
        out[i] = frac32_cbrt(*p);
    }
    out
}

/// 原 `tools/sha256-const.mjs`：打印推导表并与 `crates/crabpad-runtime/src/sha256.rs` 的编译期常量对账。
pub fn sha_const(_repo: &Repo, _args: &[String]) -> i32 {
    let h = derive_h0();
    let k = derive_k();
    println!("H  = [{}]", h.iter().map(|v| format!("0x{v:08x}")).collect::<Vec<_>>().join(", "));
    for i in (0..64).step_by(8) {
        println!(
            "     {},"
            ,
            k[i..i + 8].iter().map(|v| format!("0x{v:08x}")).collect::<Vec<_>>().join(", ")
        );
    }
    // 交叉校验（原脚本以注释形式写死，这里变成真判据）
    let mut diffs: Vec<String> = Vec::new();
    for i in 0..8 {
        if h[i] != crate::sha256::H0[i] {
            diffs.push(format!("H0[{i}] 推导 0x{:08x} ≠ 表内 0x{:08x}", h[i], crate::sha256::H0[i]));
        }
    }
    for i in 0..64 {
        if k[i] != crate::sha256::K[i] {
            diffs.push(format!("K[{i}] 推导 0x{:08x} ≠ 表内 0x{:08x}", k[i], crate::sha256::K[i]));
        }
    }
    if diffs.is_empty() {
        println!("sha256-const: 推导 == crates/crabpad-runtime/src/sha256.rs 常量表（H 8 + K 64），来源可复核");
        return 0;
    }
    for d in &diffs {
        println!("  ✗ {d}");
    }
    fail(format!("sha256-const: 常量表与推导不符（{} 处）——crates/crabpad-runtime/src/sha256.rs 需按上面重贴", diffs.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_roots_are_exact() {
        assert_eq!(isqrt(0), 0);
        assert_eq!(isqrt(1), 1);
        assert_eq!(isqrt(2), 1);
        assert_eq!(isqrt((1u128 << 64) - 1), (1u128 << 32) - 1);
        assert_eq!(isqrt(1u128 << 64), 1u128 << 32);
        assert_eq!(icbrt(0), 0);
        assert_eq!(icbrt(7), 1);
        assert_eq!(icbrt(8), 2);
        assert_eq!(icbrt(9), 2);
        assert_eq!(icbrt(1u128 << 96), 1u128 << 32);
        // 边界：n/mid/mid 在 mid=1 时不炸
        assert_eq!(icbrt(1), 1);
    }

    #[test]
    fn primes_start_known() {
        assert_eq!(primes(64)[0], 2);
        assert_eq!(primes(64)[63], 311);
        assert_eq!(primes(8), vec![2, 3, 5, 7, 11, 13, 17, 19]);
    }

    #[test]
    fn derived_constants_equal_the_baked_tables() {
        // FIPS 180-4 公开值（也是原 mjs 注释里的交叉校验）
        assert_eq!(derive_h0()[0], 0x6a09e667);
        assert_eq!(derive_k()[0], 0x428a2f98);
        assert_eq!(derive_h0(), crate::sha256::H0);
        assert_eq!(derive_k(), crate::sha256::K);
    }

    #[test]
    fn mb_matches_powershell_round_two_decimals() {
        // [math]::Round(10560380/1MB, 2) = 10.07；4481/1MB = 0.0 → PS 打 "0"
        assert_eq!(mb(10560380), "10.07");
        assert_eq!(mb(10550116), "10.06");
        assert_eq!(mb(4481), "0");
        assert_eq!(mb(1024 * 1024), "1");
    }

    #[test]
    fn sha256_file_agrees_with_known_vector() {
        // NIST："abc" → ba7816bf…f2a2
        let dir = std::env::temp_dir();
        let p = dir.join("crabpad-tools-sha-test.bin");
        std::fs::write(&p, b"abc").unwrap();
        let (hex, size) = sha256_file(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(hex, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(size, 3);
    }

    #[test]
    fn missing_font_is_named_not_silently_skipped() {
        // 第十二批血训：`if (Test-Path)` 静默跳过 ⇒ 随包字体消失而全链路全绿。
        // 这里用一个必然不存在的临时根，断言非零退出（stdout 由 mb/sha 用例分别覆盖）。
        let root = std::env::temp_dir().join("crabpad-tools-no-fonts");
        let repo = Repo {
            root: root.clone(),
            target: root.join("target"),
            bundles: root.join("target").join("bundles"),
            appshell: root.join("src").join("appshell.rs"),
            ui_src: root.join("ui").join("src"),
            ledger: root.join("docs").join("ledger.md"),
        };
        assert_eq!(fonts(&repo, &[]), 1);
    }
}
