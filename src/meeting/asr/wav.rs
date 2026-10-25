//! 严格 WAV 输入面（16k/单声道/PCM16）+ 15 秒连续切片（设计 §4.1）。
//!
//! 外部 WAV **不得按 44 字节假设读取**：RIFF 逐块遍历、有界元数据（16MiB）、
//! 边界与整数溢出检查；RF64/RIFX/压缩格式/重复块/越界载荷一律拒绝并给出实际
//! 参数。切片按**原始样本索引**连续覆盖全部样本（静音也保留，不把 VAD 剔除
//! 静音后的拼接冒充完整录音）；VAD 的 max_speech 只是促使切分的配置，真正的
//! 硬边界由本模块 15 秒窗口保障（边界截断记 forced split，不承诺零损失）。

use std::io::{Read, Seek, SeekFrom};

/// 与会议域共用同一采样率常量（16_000）
pub const SAMPLE_RATE: u32 = crate::meeting::SAMPLE_RATE;
/// 单切片秒数（设计 §4.1 固定值）
pub const CHUNK_SECONDS: u64 = 15;
/// 单切片样本数 = 240_000（≈480KiB PCM16）
pub const CHUNK_SAMPLES: u64 = SAMPLE_RATE as u64 * CHUNK_SECONDS;
/// PCM 载荷上限（与会议域合并上限对齐 ≈2.33 小时）
pub const MAX_PCM_BYTES: u64 = 256 * 1024 * 1024;
/// 非 fmt/data 元数据块累计上限
pub const MAX_META_BYTES: u64 = 16 * 1024 * 1024;
/// fmt 块固定读取长度（PCM fmt ≥16 字节）
const FMT_MIN: u32 = 16;

/// 解析结果：data 块的位置与长度（其余信息在本构建的输入契约下固定）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WavInfo {
    pub data_offset: u64,
    pub data_len: u64,
}

impl WavInfo {
    pub fn total_samples(&self) -> u64 {
        self.data_len / 2
    }
    pub fn duration_secs(&self) -> u64 {
        self.total_samples() / SAMPLE_RATE as u64
    }
    /// 切片窗口数（向上取整；尾片为余数）
    pub fn chunk_count(&self) -> u64 {
        (self.data_len + CHUNK_SAMPLES * 2 - 1) / (CHUNK_SAMPLES * 2)
    }
}

/// 逐块遍历 WAV 头。只读头部与块表，不读音频载荷（小时级文件不进内存）。
pub fn parse<R: Read + Seek>(r: &mut R) -> Result<WavInfo, String> {
    let file_len = r
        .seek(SeekFrom::End(0))
        .map_err(|e| format!("读取文件长度失败: {e}"))?;
    r.seek(SeekFrom::Start(0))
        .map_err(|e| format!("回退文件头失败: {e}"))?;
    if file_len < 12 {
        return Err(format!("WAV 文件过短（{file_len} 字节，不足 RIFF 头）"));
    }
    let mut riff = [0u8; 12];
    r.read_exact(&mut riff).map_err(|e| format!("读取 RIFF 头失败: {e}"))?;
    if &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        if &riff[0..4] == b"RF64" || &riff[0..4] == b"RIFX" {
            return Err("不支持 RF64/RIFX 容器（仅 16k/单声道/PCM16 的 WAV）".into());
        }
        return Err("不是 RIFF/WAVE 文件".into());
    }
    let mut fmt: Option<(u16, u16, u32, u16)> = None; // (format, channels, rate, bits)
    let mut data: Option<WavInfo> = None;
    let mut meta_bytes: u64 = 0;
    let mut offset: u64 = 12;
    while offset + 8 <= file_len {
        r.seek(SeekFrom::Start(offset))
            .map_err(|e| format!("定位块头失败: {e}"))?;
        let mut head = [0u8; 8];
        if r.read_exact(&mut head).is_err() {
            break; // 尾部截断的零散字节：不再有完整块
        }
        let id = [head[0], head[1], head[2], head[3]];
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as u64;
        let body = offset + 8;
        let padded = size + (size & 1); // RIFF 规范：奇数长度补 1 字节
        if body + size > file_len {
            return Err(format!(
                "块 {} 声明长度 {size} 超出文件实际范围（文件 {file_len} 字节）",
                String::from_utf8_lossy(&id)
            ));
        }
        match &id {
            b"fmt " => {
                if fmt.is_some() {
                    return Err("重复的 fmt 块".into());
                }
                if size < FMT_MIN as u64 {
                    return Err(format!("fmt 块过短（{size} 字节）"));
                }
                let mut f = [0u8; FMT_MIN as usize];
                r.read_exact(&mut f).map_err(|e| format!("读取 fmt 失败: {e}"))?;
                let format = u16::from_le_bytes([f[0], f[1]]);
                let channels = u16::from_le_bytes([f[2], f[3]]);
                let rate = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
                let bits = u16::from_le_bytes([f[14], f[15]]);
                fmt = Some((format, channels, rate, bits));
            }
            b"data" => {
                if data.is_some() {
                    return Err("重复的 data 块（不支持多段音频）".into());
                }
                if size == 0 {
                    return Err("data 块为空（无音频载荷）".into());
                }
                if size > MAX_PCM_BYTES {
                    return Err(format!(
                        "音频载荷 {size} 字节超过上限 {MAX_PCM_BYTES}（约 2.33 小时）"
                    ));
                }
                data = Some(WavInfo { data_offset: body, data_len: size });
            }
            _ => {
                meta_bytes += padded;
                if meta_bytes > MAX_META_BYTES {
                    return Err(format!("非音频元数据累计 {meta_bytes} 字节超过上限"));
                }
            }
        }
        offset = body + padded;
    }
    let Some((format, channels, rate, bits)) = fmt else {
        return Err("缺少 fmt 块".into());
    };
    if format != 1 {
        return Err(format!("音频编码 format={format}（仅支持 PCM=1，压缩 WAV 不支持）"));
    }
    if channels != 1 {
        return Err(format!("声道数 channels={channels}（仅支持单声道）"));
    }
    if rate != SAMPLE_RATE {
        return Err(format!("采样率 {rate}Hz（仅支持 {}Hz）", SAMPLE_RATE));
    }
    if bits != 16 {
        return Err(format!("位深 {bits}bit（仅支持 16bit PCM）"));
    }
    let info = data.ok_or("缺少 data 块（无音频载荷）")?;
    Ok(info)
}

/// 切片窗口表：`(chunk_seq 从 1 起, 样本起点, 样本数)`；按原始样本索引连续覆盖
pub fn chunk_windows(info: &WavInfo) -> Vec<(u64, u64, u64)> {
    let total = info.total_samples();
    let mut out = Vec::new();
    let mut start = 0u64;
    let mut seq = 1u64;
    while start < total {
        let n = (total - start).min(CHUNK_SAMPLES);
        out.push((seq, start, n));
        seq += 1;
        start += n;
    }
    out
}

/// 读入一段 PCM16 载荷（文件内 `[offset, offset+len)`）并转 f32 [-1,1]
pub fn read_samples_f32<R: Read + Seek>(
    r: &mut R,
    info: &WavInfo,
    start_sample: u64,
    samples: u64,
) -> Result<Vec<f32>, String> {
    let byte_off = info.data_offset + start_sample * 2;
    let byte_len = samples * 2;
    r.seek(SeekFrom::Start(byte_off))
        .map_err(|e| format!("定位音频载荷失败: {e}"))?;
    let mut pcm = vec![0u8; byte_len as usize];
    r.read_exact(&mut pcm).map_err(|e| format!("读取音频载荷失败: {e}"))?;
    Ok(pcm16_to_f32(&pcm))
}

pub fn pcm16_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(2)
        .map(|p| i16::from_le_bytes([p[0], p[1]]) as f32 / 32768.0)
        .collect()
}

/// 规范 44 字节 WAV（复用会议域构建器，16k/mono/PCM16）
pub fn build_chunk_wav(pcm: &[u8]) -> Vec<u8> {
    crate::meeting::build_wav(pcm)
}

/// 流式拷贝：把源 data 载荷写成 `recording-full.wav` + 连续 `chunk-NNN.wav`
/// 全部落 `out_dir`（导入暂存目录），逐片返回样本范围与切片 sha256。
/// 全程小缓冲（1MiB）读源，不把整段 PCM 装进内存。
pub fn stream_copy_chunks<R: Read + Seek>(
    r: &mut R,
    info: &WavInfo,
    out_dir: &std::path::Path,
) -> Result<CopyReport, String> {
    use crate::sha256::Sha256;
    std::fs::create_dir_all(out_dir).map_err(|e| format!("创建暂存目录失败: {e}"))?;
    r.seek(SeekFrom::Start(info.data_offset))
        .map_err(|e| format!("定位音频起点失败: {e}"))?;
    let total_samples = info.total_samples();
    let full_path = out_dir.join("recording-full.wav");
    let mut chunks = Vec::new();
    let n_chunks = info.chunk_count();
    // 预建各切片文件句柄（句柄数 = 切片数，上限 559 个，可接受）
    let mut files: Vec<(std::fs::File, u64)> = Vec::with_capacity(n_chunks as usize);
    for (seq, start, n) in chunk_windows(info) {
        let pcm_bytes = n * 2;
        let path = out_dir.join(crate::meeting::chunk_name(seq as u32));
        let mut f = std::fs::File::create(&path).map_err(|e| format!("创建切片失败: {e}"))?;
        // 先写声明真实载荷长度的 44 字节规范头；载荷由下方流式搬运从偏移 44 起补齐
        std::io::Write::write_all(&mut f, &build_chunk_header(pcm_bytes as u32))
            .map_err(|e| format!("写切片头失败: {e}"))?;
        files.push((f, pcm_bytes));
        chunks.push((seq, start, n, path));
    }
    // 流式搬运：1MiB 缓冲逐段读源，同时喂给完整录音哈希与各切片文件
    let mut src_hash = Sha256::new();
    let mut written: u64 = 0;
    let buf_len = 1024 * 1024usize;
    let mut buf = vec![0u8; buf_len];
    let chunk_hashes: Vec<String>;
    {
        // 切片哈希独立累计（载荷级）
        let mut hashers: Vec<(Sha256, u64)> = files.iter().map(|(_, len)| (Sha256::new(), *len)).collect();
        while written < info.data_len {
            let want = (info.data_len - written).min(buf_len as u64) as usize;
            r.read_exact(&mut buf[..want]).map_err(|e| format!("读取音频载荷失败: {e}"))?;
            src_hash.update(&buf[..want]);
            let mut fed: u64 = 0;
            for ((f, remain), (h, _)) in files.iter_mut().zip(hashers.iter_mut()) {
                if *remain == 0 {
                    continue;
                }
                let take = (want as u64 - fed).min(*remain) as usize;
                let seg = &buf[fed as usize..fed as usize + take];
                std::io::Write::write_all(f, seg).map_err(|e| format!("写入切片失败: {e}"))?;
                h.update(seg);
                *remain -= take as u64;
                fed += take as u64;
                if fed >= want as u64 {
                    break;
                }
            }
            written += want as u64;
        }
        chunk_hashes = hashers.into_iter().map(|(h, _)| crate::sha256::to_hex(&h.finish())).collect();
    }
    let src_sha = crate::sha256::to_hex(&src_hash.finish());
    // 完整录音 = 44 头 + 全部载荷（切片已在本目录，顺序读回拼接，不二次读源）
    let mut full_file = std::fs::File::create(&full_path).map_err(|e| format!("创建完整录音失败: {e}"))?;
    std::io::Write::write_all(&mut full_file, &build_chunk_header(info.data_len as u32)).ok();
    for (seq, _, _, path) in &chunks {
        let bytes = std::fs::read(path).map_err(|e| format!("读回切片失败: {e}"))?;
        if bytes.len() < 44 {
            return Err(format!("切片 {seq} 头异常"));
        }
        std::io::Write::write_all(&mut full_file, &bytes[44..]).map_err(|e| format!("写完整录音失败: {e}"))?;
    }
    Ok(CopyReport {
        source_sha256: src_sha,
        total_samples,
        chunks: chunks
            .iter()
            .zip(chunk_hashes.iter())
            .map(|((seq, start, n, _), sha)| ChunkRecord {
                seq: *seq as u32,
                start_sample: *start,
                samples: *n,
                sha256: sha.clone(),
            })
            .collect(),
    })
}

/// 44 字节规范头（16k/mono/PCM16，指定载荷长度）
pub fn build_chunk_header(data_len: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + data_len).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&1u16.to_le_bytes());
    h[24..28].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
    h[28..32].copy_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    h[32..34].copy_from_slice(&2u16.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_len.to_le_bytes());
    h
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChunkRecord {
    pub seq: u32,
    pub start_sample: u64,
    pub samples: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CopyReport {
    pub source_sha256: String,
    pub total_samples: u64,
    pub chunks: Vec<ChunkRecord>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn wav_bytes(pcm: &[u8], rate: u32, channels: u16, bits: u16, format: u16) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&((36 + pcm.len()) as u32).to_le_bytes());
        v.extend_from_slice(b"WAVE");
        v.extend_from_slice(b"fmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&format.to_le_bytes());
        v.extend_from_slice(&channels.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * channels as u32 * bits as u32 / 8).to_le_bytes());
        v.extend_from_slice(&(channels * bits / 8).to_le_bytes());
        v.extend_from_slice(&bits.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        v.extend_from_slice(pcm);
        v
    }

    fn pcm(seconds: u64) -> Vec<u8> {
        // 1Hz 方波 16k：正负交替，便于断言样本值
        let n = seconds * SAMPLE_RATE as u64;
        (0..n)
            .flat_map(|i| (if i % 16000 < 8000 { 1000i16 } else { -1000i16 }).to_le_bytes())
            .collect()
    }

    #[test]
    fn parses_canonical_and_reports_bounds() {
        let p = pcm(2);
        let bytes = wav_bytes(&p, 16000, 1, 16, 1);
        let mut cur = Cursor::new(bytes);
        let info = parse(&mut cur).unwrap();
        assert_eq!(info.data_offset, 44);
        assert_eq!(info.data_len, p.len() as u64);
        assert_eq!(info.total_samples(), 32000);
        assert_eq!(info.duration_secs(), 2);
        assert_eq!(info.chunk_count(), 1);
    }

    #[test]
    fn walks_extra_chunks_and_odd_padding() {
        let p = pcm(1);
        let mut bytes = wav_bytes(&p, 16000, 1, 16, 1);
        // 在 fmt 前插入一个 LIST 块（奇数长度，测补齐）
        let mut with_list: Vec<u8> = Vec::new();
        with_list.extend_from_slice(b"RIFF");
        // RIFF size = WAVE(4) + LIST(8+6) + fmt(8+16) + data(8+len)
        let riff_size = 4 + (8 + 6) + (8 + 16) + (8 + p.len() as u32);
        with_list.extend_from_slice(&riff_size.to_le_bytes());
        with_list.extend_from_slice(b"WAVE");
        with_list.extend_from_slice(b"LIST");
        with_list.extend_from_slice(&5u32.to_le_bytes());
        with_list.extend_from_slice(b"INFOx");
        with_list.push(0); // 奇数补齐
        with_list.extend_from_slice(&bytes[12..]);
        bytes = with_list;
        let mut cur = Cursor::new(bytes);
        let info = parse(&mut cur).unwrap();
        assert_eq!(info.data_len, p.len() as u64);
        assert_eq!(info.data_offset, 12 + 14 + 24 + 8, "data 载荷偏移 = LIST+fmt 块之后");
    }

    #[test]
    fn rejects_wrong_shape_and_lies() {
        let ok = wav_bytes(&pcm(1), 16000, 1, 16, 1);
        // 声明长度超界
        let mut over = ok.clone();
        over[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse(&mut Cursor::new(over)).unwrap_err().contains("超出"));
        // 非 PCM 编码
        assert!(parse(&mut Cursor::new(wav_bytes(&pcm(1), 16000, 1, 16, 7)))
            .unwrap_err()
            .contains("format=7"));
        // 立体声 / 44.1k / 8bit
        assert!(parse(&mut Cursor::new(wav_bytes(&pcm(1), 16000, 2, 16, 1)))
            .unwrap_err()
            .contains("声道"));
        assert!(parse(&mut Cursor::new(wav_bytes(&pcm(1), 44100, 1, 16, 1)))
            .unwrap_err()
            .contains("采样率"));
        assert!(parse(&mut Cursor::new(wav_bytes(&pcm(1), 16000, 1, 8, 1)))
            .unwrap_err()
            .contains("位深"));
        // 不是 RIFF
        assert!(parse(&mut Cursor::new(b"OGGS....".to_vec())).is_err());
        // RF64 明确点名
        let mut rf64 = wav_bytes(&pcm(1), 16000, 1, 16, 1);
        rf64[0..4].copy_from_slice(b"RF64");
        assert!(parse(&mut Cursor::new(rf64)).unwrap_err().contains("RF64"));
        // 缺 data（fmt-only 截断）
        let truncated = ok[..40].to_vec();
        assert!(parse(&mut Cursor::new(truncated)).is_err());
        // 空 data
        assert!(parse(&mut Cursor::new(wav_bytes(&[], 16000, 1, 16, 1)))
            .unwrap_err()
            .contains("为空"));
        // 重复 data 块
        let mut dup = wav_bytes(&pcm(1), 16000, 1, 16, 1);
        dup.extend_from_slice(b"data");
        dup.extend_from_slice(&4u32.to_le_bytes());
        dup.extend_from_slice(&[0, 0, 0, 0]);
        assert!(parse(&mut Cursor::new(dup)).unwrap_err().contains("重复"));
    }

    #[test]
    fn chunk_windows_cover_all_samples_contiguously() {
        // 31 秒 → 3 片（15+15+1）
        let info = WavInfo { data_offset: 44, data_len: 31 * SAMPLE_RATE as u64 * 2 };
        let wins = chunk_windows(&info);
        assert_eq!(wins.len(), 3);
        assert_eq!(wins[0], (1, 0, 240_000));
        assert_eq!(wins[1], (2, 240_000, 240_000));
        assert_eq!(wins[2], (3, 480_000, 16_000));
        // 连续性：后一片起点 = 前一片终点
        for w in wins.windows(2) {
            assert_eq!(w[0].1 + w[0].2, w[1].1);
        }
        // 尾片可能为 0 样本？不可能：data_len>0 ⇒ total>0 ⇒ 至少一片
        assert!(!wins.is_empty());
    }

    #[test]
    fn pcm16_to_f32_normalized() {
        let f = pcm16_to_f32(&[0x00, 0x80, 0xff, 0x7f]); // -32768, 32767
        assert!((f[0] + 1.0).abs() < 1e-6);
        assert!((f[1] - (32767.0 / 32768.0)).abs() < 1e-6);
        assert!(pcm16_to_f32(&[0u8; 1]).is_empty(), "单字节不成对 = 空");
        assert_eq!(pcm16_to_f32(&[0u8; 3]).len(), 1, "奇数尾：完整对保留、尾字节丢弃");
    }

    #[test]
    fn stream_copy_produces_canonical_chunks_and_full() {
        let seconds = 31;
        let p = pcm(seconds);
        let bytes = wav_bytes(&p, 16000, 1, 16, 1);
        let dir = std::env::temp_dir().join(format!("crabpad-wav-{}-{:?}",
            std::process::id(), std::thread::current().id()));
        std::fs::remove_dir_all(&dir).ok();
        let mut cur = Cursor::new(bytes);
        let info = parse(&mut cur).unwrap();
        let report = stream_copy_chunks(&mut cur, &info, &dir).unwrap();
        assert_eq!(report.chunks.len(), 3);
        assert_eq!(report.total_samples, seconds as u64 * 16000);
        // 每片都是规范头，头声明与实际一致；样本起点连续
        for (i, c) in report.chunks.iter().enumerate() {
            let bytes = std::fs::read(&dir.join(crate::meeting::chunk_name(c.seq))).unwrap();
            assert_eq!(&bytes[0..4], b"RIFF");
            assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as u64, c.samples * 2);
            assert_eq!(bytes.len() as u64, 44 + c.samples * 2);
            if i > 0 {
                assert_eq!(c.start_sample, report.chunks[i - 1].start_sample + report.chunks[i - 1].samples);
            }
        }
        // 完整录音时长 = 源时长，载荷哈希 = 源载荷哈希
        let full = std::fs::read(dir.join("recording-full.wav")).unwrap();
        assert_eq!(full.len() as u64, 44 + p.len() as u64);
        assert_eq!(
            crate::sha256::sha256_hex(&full[44..]),
            report.source_sha256,
            "完整录音载荷哈希必须等于源载荷哈希"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
