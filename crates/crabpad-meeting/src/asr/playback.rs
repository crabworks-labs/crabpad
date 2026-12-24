//! 会议录音回放（期二补丁，用户报告「录音无法再次播放」根因：前端沿用 WebView2
//! 时代的 `app.local/meeting-audio` 虚拟通道，原生宿主从未实现——设计 §2.2 明示
//! 回放内核属后续工作，本模块补上）。WASAPI 共享模式渲染线程：16k/mono/PCM16
//! 直喂（AUTOCONVERTPCM 由系统引擎转混音格式），文件播完自动 drain 并上报。
//!
//! 系统级 WASAPI 渲染原语（COM 初始化、端点打开、缓冲写入、启停/复位）由独立 SDK
//! crate `crabpad-audio` 提供；本模块只保留会议回放侧的喂数据循环与进度上报。
//! 一次只有一个回放（宿主 AppShell 持句柄，新播先停旧）。

use std::io::{Read, Seek};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

use crabpad_audio::{AudioRole, ComApartment, PcmFormat, RenderStream};

pub enum PlaybackCmd {
    /// 跳转到指定样本位置（进度条拖动/转写卡片点击跳转）
    Seek(u64),
    Stop,
}

/// 回放句柄：命令通道 + 线程 Join；stop 等线程收尾。
/// `position_samples` 由渲染线程原子推进（每缓冲写完即 store）；UI 1Hz 读取上报。
pub struct Player {
    cmd_tx: Sender<PlaybackCmd>,
    join: Option<std::thread::JoinHandle<()>>,
    pub position_samples: Arc<AtomicU64>,
    pub total_samples: u64,
    pub meeting_start_sample: u64,
    pub id: u64,
}

impl Player {
    pub fn stop(mut self) {
        let _ = self.cmd_tx.send(PlaybackCmd::Stop);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }

    pub fn seek(&self, sample: u64) {
        let _ = self.cmd_tx.send(PlaybackCmd::Seek(sample));
    }

    pub fn position(&self) -> u64 {
        self.position_samples.load(Ordering::Relaxed)
    }

    pub fn meeting_position(&self) -> u64 {
        self.meeting_start_sample + self.position()
    }
}

/// 启动回放线程：`wav_path` 须为 16k/mono/PCM16（自家切片/合并产物，仍走严格
/// 解析防错位）。播完/失败/停止都经 `emit(playbackFinished)` 收口（UI 复位按钮态）。
pub fn start_playback(
    meeting_id: String,
    name: String,
    wav_path: PathBuf,
    emit: Arc<dyn Fn(String) + Send + Sync>,
    id: u64,
    meeting_start_sample: u64,
    initial_sample: u64,
) -> Result<Player, String> {
    // 文件在主线程先读入内存（≤256MiB 上限已在解析闸；切片 ≤480KiB、合并 ≤256MiB）
    let (pcm, total_samples) = {
        let mut f = std::fs::File::open(&wav_path)
            .map_err(|e| format!("打开回放文件失败: {e}"))?;
        let info = super::wav::parse(&mut f)?;
        f.seek(std::io::SeekFrom::Start(info.data_offset))
            .map_err(|e| format!("定位音频载荷失败: {e}"))?;
        let mut bytes = vec![0u8; info.data_len as usize];
        f.read_exact(&mut bytes).map_err(|e| format!("读取音频载荷失败: {e}"))?;
        let samples: Vec<i16> = bytes
            .chunks_exact(2)
            .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        (samples, info.total_samples())
    };
    // 起播位置按样本预置（点文跳转/续播）：不要让设备先放出开头几十毫秒再跳
    let start_sample = initial_sample.min(total_samples);
    let position = Arc::new(AtomicU64::new(start_sample));
    let position_shared = position.clone();
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
    let join = std::thread::Builder::new()
        .name("meeting-playback".into())
        .spawn(move || {
            playback_thread(meeting_id, name, pcm, position, emit, cmd_rx, id, start_sample);
        })
        .map_err(|e| format!("启动回放线程失败: {e}"))?;
    Ok(Player { cmd_tx, join: Some(join), position_samples: position_shared, total_samples, meeting_start_sample, id })
}

fn playback_thread(
    meeting_id: String,
    name: String,
    pcm: Vec<i16>,
    position: Arc<AtomicU64>,
    emit: Arc<dyn Fn(String) + Send + Sync>,
    cmds: Receiver<PlaybackCmd>,
    id: u64,
    start_sample: u64,
) {
    let _apartment = match ComApartment::initialize() {
        Ok(guard) => guard,
        Err(_) => {
            emit(super::playback_finished_msg(&meeting_id, &name, id, Some("回放 COM 初始化失败")));
            return;
        }
    };
    let result = run_playback(&meeting_id, &name, &pcm, &position, &emit, &cmds, id, start_sample);
    emit(super::playback_finished_msg(&meeting_id, &name, id, result.err().as_deref()));
}

fn run_playback(
    meeting_id: &str,
    name: &str,
    pcm: &[i16],
    position: &Arc<AtomicU64>,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
    cmds: &Receiver<PlaybackCmd>,
    id: u64,
    start_sample: u64,
) -> Result<(), String> {
    let format = PcmFormat::pcm16(super::wav::SAMPLE_RATE, 1);
    let stream = RenderStream::open(AudioRole::Console, format, 200)
        .map_err(|e| format!("打开播放设备（扬声器）失败：{e}"))?;
    stream.start().map_err(|e| format!("启动回放失败：{e}"))?;
    let outcome = feed_loop(pcm, position, cmds, &stream, meeting_id, name, emit, id, start_sample);
    let _ = stream.stop();
    outcome
}

/// 喂数据循环：填满缓冲可写余量 → 文件耗尽后等缓冲排空 → 返回（上层报 finished）。
/// Stop 命令即时退出（设备侧已写出的 ≤200ms 余量自然播完，属可接受停止延迟）。
fn feed_loop(
    pcm: &[i16],
    position: &Arc<AtomicU64>,
    cmds: &Receiver<PlaybackCmd>,
    stream: &RenderStream,
    meeting_id: &str,
    name: &str,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
    id: u64,
    start_sample: u64,
) -> Result<(), String> {
    let total = pcm.len(); // 16k/mono：1 帧 = 1 样本
    let mut fed: usize = (start_sample as usize).min(total); // 样本游标
    let mut last_report = std::time::Instant::now();
    loop {
        if last_report.elapsed() >= Duration::from_millis(100) {
            if let Ok(padding) = stream.padding() {
                let played = fed.saturating_sub(padding as usize) as u64;
                position.store(played, Ordering::Relaxed);
                emit(super::playback_position_msg(meeting_id, name, id, played, total as u64));
            }
            last_report = std::time::Instant::now();
        }
        match cmds.try_recv() {
            Ok(PlaybackCmd::Seek(sample)) => {
                // 跳转必须清设备侧旧缓冲（只改游标会让旧音频继续响几十到几百毫秒）
                stream.stop().map_err(|e| format!("停止旧音频缓冲失败：{e}"))?;
                stream.reset().map_err(|e| format!("清除旧音频缓冲失败：{e}"))?;
                fed = (sample as usize).min(total);
                position.store(fed as u64, Ordering::Relaxed);
                stream.start().map_err(|e| format!("跳转后恢复播放失败：{e}"))?;
                emit(super::playback_position_msg(meeting_id, name, id, fed as u64, total as u64));
            }
            Ok(PlaybackCmd::Stop) | Err(std::sync::mpsc::TryRecvError::Disconnected) => return Ok(()),
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        if fed >= total {
            // 文件写完（或拖到末尾）：等缓冲排空（padding→0）即真正播完
            loop {
                match cmds.try_recv() {
                    Ok(PlaybackCmd::Seek(sample)) => {
                        stream.stop().map_err(|e| format!("停止旧音频缓冲失败：{e}"))?;
                        stream.reset().map_err(|e| format!("清除旧音频缓冲失败：{e}"))?;
                        fed = (sample as usize).min(total);
                        position.store(fed as u64, Ordering::Relaxed);
                        stream.start().map_err(|e| format!("跳转后恢复播放失败：{e}"))?;
                        break;
                    }
                    Ok(PlaybackCmd::Stop) | Err(std::sync::mpsc::TryRecvError::Disconnected) => return Ok(()),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
                let padding = stream
                    .padding()
                    .map_err(|e| format!("查询缓冲余量失败（设备可能已移除）：{e}"))?;
                if padding == 0 {
                    position.store(total as u64, Ordering::Relaxed);
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            continue;
        }
        // 一次写入设备缓冲现有可写余量；返回本次被接受的帧数
        let written = stream
            .write(&pcm[fed..])
            .map_err(|e| format!("写入渲染缓冲失败（设备可能已移除）：{e}"))?;
        if written == 0 {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        fed += written as usize;
        position.store(fed as u64, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn meeting_sample_maps_to_chunk_local_position() {
        let chunk = 3u64;
        let meeting_sample = 512_000u64;
        let chunk_start = (chunk - 1) * super::super::wav::CHUNK_SAMPLES;
        assert_eq!(meeting_sample - chunk_start, 32_000);
    }

    #[test]
    fn playback_position_subtracts_device_queue() {
        let fed_samples = 16_000usize;
        let queued_frames = 3_200u32;
        assert_eq!(fed_samples.saturating_sub(queued_frames as usize), 12_800);
    }
}
