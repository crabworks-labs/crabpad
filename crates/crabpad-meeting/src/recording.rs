use crate::{asr, chunk_name, parse_chunk_seq};
use std::path::{Path, PathBuf};

/// 续录坐标以真实 WAV 尾片长度为准，不能用「片数 × 15 秒」虚增静音。
pub fn recorded_samples(dir: &Path, chunk_seq: u32) -> u64 {
    if chunk_seq == 0 { return 0; }
    let tail = dir.join(chunk_name(chunk_seq));
    std::fs::File::open(tail).ok()
        .and_then(|mut f| asr::wav::parse(&mut f).ok())
        .map(|info| (chunk_seq as u64 - 1) * asr::wav::CHUNK_SAMPLES + info.total_samples())
        .unwrap_or(chunk_seq as u64 * asr::wav::CHUNK_SAMPLES)
}

/// 采样率（采集管线与 WAV 头同源；本构建无采集，常量仅用于切片合并/解析）
pub const SAMPLE_RATE: u32 = 16_000;
/// 完整录音合并产物名（回放通道保留名——`parse_chunk_seq` 不匹配，故不污染切片账目）
pub const FULL_RECORDING_NAME: &str = "recording-full.wav";
/// 合并 PCM 载荷上限（16k/16bit/mono ≈ 2.3 小时）：防异常目录撑爆内存
const FULL_RECORDING_MAX_PCM: u64 = 256 * 1024 * 1024;

/// 规范 44 字节 WAV 头（16k/16bit/mono 单声道 PCM）
pub fn build_wav(pcm: &[u8]) -> Vec<u8> {
    let byte_rate = SAMPLE_RATE * 2; // mono 16bit
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

/// 从 WAV 字节解析时长（毫秒）：须有规范 `data` 块且声明长度不超过实际载荷
/// （畸形头返回 None —— 合并路径据此拒绝，不静默拼入错位时长）
pub fn wav_duration_ms(bytes: &[u8]) -> Option<i64> {
    if bytes.len() < 44 || &bytes[36..40] != b"data" {
        return None;
    }
    let data = u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]) as i64;
    if data <= 0 || data as usize > bytes.len() - 44 {
        return None;
    }
    Some(data * 1000 / (SAMPLE_RATE as i64 * 2))
}

/// 会话目录切片合并为完整录音（老 `merge_full_recording` 逐字移植）：按序号拼接各
/// `chunk-NNN.wav` 的 PCM 载荷并重写规范头（同构纯拼接，无重采样）。已存在且载荷
/// 总量一致直接复用（续录补片后总量变化自动重建）；无切片/切片头畸形/超限 → Err。
/// 错误文案沿用 io::Error 的 Display（调用方前缀「录音合并失败: 」）
pub fn merge_full_recording(dir: &Path) -> Result<PathBuf, String> {
    let io = |kind: std::io::ErrorKind, msg: &str| std::io::Error::new(kind, msg).to_string();
    let entries = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
    let mut chunks: Vec<(u32, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            parse_chunk_seq(&name).map(|seq| (seq, e.path()))
        })
        .collect();
    if chunks.is_empty() {
        return Err(io(std::io::ErrorKind::NotFound, "会话目录无录音切片"));
    }
    chunks.sort_unstable_by_key(|(seq, _)| *seq);

    // 先按文件大小累计载荷总量（缓存复用判定 + 超限早退），再读内容拼接
    let mut total_pcm: u64 = 0;
    for (_, path) in &chunks {
        let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
        if len < 44 {
            return Err(io(std::io::ErrorKind::InvalidData, "切片文件头不完整"));
        }
        total_pcm += len - 44;
        if total_pcm > FULL_RECORDING_MAX_PCM {
            return Err(io(std::io::ErrorKind::InvalidData, "录音过大，不予合并"));
        }
    }
    let out = dir.join(FULL_RECORDING_NAME);
    if let Ok(meta) = std::fs::metadata(&out) {
        if meta.len() == 44 + total_pcm {
            return Ok(out); // 切片集合未变：复用已合并产物
        }
    }

    let mut pcm = Vec::with_capacity(total_pcm as usize);
    for (seq, path) in &chunks {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        // 每片都须是规范 44 字节头产物（畸形即拒——拼进去的时长错位比整体失败更难排查）
        if bytes.len() < 44 || wav_duration_ms(&bytes).is_none() {
            return Err(io(
                std::io::ErrorKind::InvalidData,
                &format!("切片 {seq} 头异常"),
            ));
        }
        pcm.extend_from_slice(&bytes[44..]);
    }
    let tmp = dir.join(format!("{FULL_RECORDING_NAME}.tmp"));
    std::fs::write(&tmp, build_wav(&pcm)).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &out).map_err(|e| e.to_string())?;
    Ok(out)
}
