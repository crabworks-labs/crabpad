//! 纯 Rust SHA-256（FIPS 180-4）——热修 §6.3 资产对账用。
//!
//! 为什么自己写：`sha2` 之类是**新增直接依赖**，项目硬约定要用户确认才能加；
//! 资产对账只需要一个 32 字节摘要，百来行纯函数 + NIST/openssl 交叉验证的测试向量
//! 比引入一个 crate 更划算（也保证 debug/release 与任何 target 都能算）。
//! K/H 常量表由 `crabpad-tools sha256-const`（`src/tools/assets.rs`，原
//! `tools/sha256-const.mjs`）从素数立方根/平方根小数部分**推导**生成，不是手抄
//! （手抄错位只会让校验恒失败，排查成本高）；同一条对账也是 `cargo test --lib` 的断言。

/// 前 64 个素数立方根的小数前 32 位（FIPS 180-4 表 4）。
///
/// `pub` 是给 `crabpad-tools sha256-const` 对账用的：常量表**必须是推导出来的**，
/// 手抄错位只会让校验恒失败，所以要有一条「推导值 == 表内值」的判据。
pub const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// 前 8 个素数平方根的小数前 32 位（初始哈希值）；可见性同 [`K`]。
pub const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

#[derive(Clone)]
pub struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    /// `buf` 里已积累字节数（0..63）
    filled: usize,
    /// 已喂入的总字节数（用于长度块；按 2^64 回绕即规范口径）
    total: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Sha256 { h: H0, buf: [0u8; 64], filled: 0, total: 0 }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);
        if self.filled > 0 {
            let take = (64 - self.filled).min(data.len());
            self.buf[self.filled..self.filled + take].copy_from_slice(&data[..take]);
            self.filled += take;
            data = &data[take..];
            if self.filled == 64 {
                let block = self.buf;
                self.compress(&block);
                self.filled = 0;
            }
        }
        while data.len() >= 64 {
            self.compress(&data[..64]);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.filled = data.len();
        }
    }

    pub fn finish(mut self) -> [u8; 32] {
        // 补位：0x80 + 若干 0 使长度 ≡ 56 (mod 64)，再跟 8 字节大端位长。
        // zeros ≡ 55 - filled (mod 64)；filled ∈ 0..=63 ⇒ 119-filled 恒非负。
        // （曾写成 `55+64-(filled+1)%64`：filled=0 时得 54，空输入的摘要退化成 H0 本体）
        let bits = self.total.wrapping_mul(8);
        let zeros = (119 - self.filled) % 64;
        let mut tail = [0u8; 72];
        tail[0] = 0x80;
        let n = 1 + zeros;
        tail[n..n + 8].copy_from_slice(&bits.to_be_bytes());
        self.update(&tail[..n + 8]);
        let mut out = [0u8; 32];
        for (i, word) in self.h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8]) {
        debug_assert_eq!(block.len(), 64);
        let mut w = [0u32; 64];
        for (i, slot) in w.iter_mut().take(16).enumerate() {
            *slot = u32::from_be_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, v) in self.h.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(v);
        }
    }
}

/// 一次算完的便捷口：小文件（bundle 几百 KB）够用——清单校验就是整读文件。
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut ctx = Sha256::new();
    ctx.update(bytes);
    to_hex(&ctx.finish())
}

pub fn to_hex(digest: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for byte in digest {
        s.push_str(&format!("{byte:02x}"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 标准向量（node `crypto.createHash('sha256')` 交叉核对，非记忆）
    #[test]
    fn known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"The quick brown fox jumps over the lazy dog"),
            "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592"
        );
        // 恰好一个整块（64 字节）：不走补位短路径
        assert_eq!(
            sha256_hex("a".repeat(64).as_bytes()),
            "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb"
        );
        // 跨多块 + 补位进位（1000 字节 → 16 块带残余）
        assert_eq!(
            sha256_hex("a".repeat(1000).as_bytes()),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
        );
        assert_eq!(
            sha256_hex(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            ),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    /// 分块喂入必须与一次算完等价（真实读盘是分块 read 的形态）
    #[test]
    fn incremental_update_matches_one_shot() {
        let data: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
        let whole = sha256_hex(&data);
        for chunk in [1usize, 7, 63, 64, 65, 512, 4096] {
            let mut ctx = Sha256::new();
            for part in data.chunks(chunk) {
                ctx.update(part);
            }
            assert_eq!(to_hex(&ctx.finish()), whole, "chunk={chunk}");
        }
    }

    /// 空输入与 64 字节边界的长度块不得串台
    #[test]
    fn padding_boundary_is_block_aligned() {
        assert_ne!(sha256_hex(&[0u8; 55]), sha256_hex(&[0u8; 56]));
        assert_ne!(sha256_hex(&[0u8; 63]), sha256_hex(&[0u8; 64]));
    }
}
