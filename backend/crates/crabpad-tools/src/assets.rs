//! 字体在场/哈希闸门与 SHA-256 常量推导；只校验，不下载。

use std::io::Read;
use std::path::Path;

use super::{fail, Repo};

const WANT_FONT: &[(&str, &str)] = &[
    ("NotoSansSC-Regular.ttf", "ae82f4e2a55e1316a55bcc1d05e9555ce08d8bda07e893b486896b626fd852ff"),
    ("NotoSansSC-Bold.ttf", "297c1dd08c6176525405620d8425213906a7759cc3fe2b8dfa22991163bead36"),
    ("OFL.txt", "e35ffdebb2225b49814c31889cbb3ce69cb3509e6a9f431edaba5e1a6de8cd15"),
];

pub fn fonts(repo: &Repo, args: &[String]) -> i32 {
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

fn mb(size: u64) -> String {
    let v = size as f64 / (1024.0 * 1024.0);
    let rounded = (v * 100.0).round() / 100.0;
    format!("{rounded}")
}

/// 流式 SHA-256；返回十六进制摘要与实际读取字节数。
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

fn icbrt(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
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

// 定标 2^32；平方/立方根的小数前 32 位恰好落在低 32 位。
fn frac32_sqrt(p: u128) -> u32 {
    (isqrt(p << 64) & 0xFFFF_FFFF) as u32
}

fn frac32_cbrt(p: u128) -> u32 {
    (icbrt(p << 96) & 0xFFFF_FFFF) as u32
}

pub fn derive_h0() -> [u32; 8] {
    let mut out = [0u32; 8];
    for (i, p) in primes(8).iter().enumerate() {
        out[i] = frac32_sqrt(*p);
    }
    out
}

pub fn derive_k() -> [u32; 64] {
    let mut out = [0u32; 64];
    for (i, p) in primes(64).iter().enumerate() {
        out[i] = frac32_cbrt(*p);
    }
    out
}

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
        println!("sha256-const: 推导 == backend/crates/crabpad-assets/src/sha256.rs 常量表（H 8 + K 64），来源可复核");
        return 0;
    }
    for d in &diffs {
        println!("  ✗ {d}");
    }
    fail(format!("sha256-const: 常量表与推导不符（{} 处）——backend/crates/crabpad-assets/src/sha256.rs 需按上面重贴", diffs.len()))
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
        assert_eq!(derive_h0()[0], 0x6a09e667);
        assert_eq!(derive_k()[0], 0x428a2f98);
        assert_eq!(derive_h0(), crate::sha256::H0);
        assert_eq!(derive_k(), crate::sha256::K);
    }

    #[test]
    fn mb_matches_powershell_round_two_decimals() {
        assert_eq!(mb(10560380), "10.07");
        assert_eq!(mb(10550116), "10.06");
        assert_eq!(mb(4481), "0");
        assert_eq!(mb(1024 * 1024), "1");
    }

    #[test]
    fn sha256_file_agrees_with_known_vector() {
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
        let root = std::env::temp_dir().join("crabpad-tools-no-fonts");
        let repo = Repo {
            root: root.clone(),
            target: root.join("target"),
            bundles: root.join("target").join("bundles"),
            appshell: root.join("backend/crates/crabpad-host/src/appshell/bridge.rs"),
            ui_src: root.join("ui").join("src"),
            ledger: root.join("docs").join("ledger.md"),
        };
        assert_eq!(fonts(&repo, &[]), 1);
    }
}
