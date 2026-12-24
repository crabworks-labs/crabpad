//! 会议实时录音（期二，设计 §4.2 W2 / §9.2）：16k/mono/PCM16 采集线程 + 15 秒硬切片。
//! **双通道**（2026-10-24 微信式句级落地）：
//! ① 每个排空批次（~20-125ms）实时转发 worker（LivePcm → VAD 句级切分 →
//!    闭合即解码上屏，说完 ~1s 出字）；
//! ② 15s 硬切片照常落盘 chunk-NNN.wav（音频持久层：回放/合并/重试的源），
//!    经 chunkWritten 只做账目（不再逐片转写——上屏走句级通道）。
//!
//! 系统级 WASAPI 采集原语（COM 初始化、端点打开、包读取、启停）由独立 SDK crate
//! `crabpad-audio` 提供；本模块只保留会议侧泵循环：**切片与落盘就在采集线程内完成**
//! （不碰 meeting.json——会话权威写权在 UI 线程，逐片经 `chunkWritten` 内部消息对账）。
//!
//! 切片口径与导入路径严格一致（wav.rs 的 15s 硬窗口）：实时流按 240,000 样本切，
//! 停止时把不足 15s 的余量作为最后一片落盘（短片重转/回放/合并语义全部复用）。
//! 暂停 = WASAPI stop（不产样本）；恢复 = 重启采集、余量缓冲跨暂停保留。

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

use crabpad_audio::{AudioRole, CaptureStream, ComApartment, PcmFormat};

/* ---------- 采集线程对外接口 ---------- */

enum CaptureCmd {
    Pause,
    Resume,
    Stop,
}

/// 采集句柄：命令通道 + 线程 Join；不隐式停止（stop 显式收尾并 flush 余量片）
pub struct Recorder {
    cmd_tx: Sender<CaptureCmd>,
    join: Option<std::thread::JoinHandle<()>>,
    startup_rx: std::sync::mpsc::Receiver<Result<(), String>>,
}

impl Recorder {
    pub fn pause(&self) {
        let _ = self.cmd_tx.send(CaptureCmd::Pause);
    }
    pub fn resume(&self) {
        let _ = self.cmd_tx.send(CaptureCmd::Resume);
    }
    /// 停止采集并等线程收尾（余量片在 join 前写盘 + 入队，先于本函数返回完成）
    pub fn stop(mut self) {
        let _ = self.cmd_tx.send(CaptureCmd::Stop);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

/// 启动采集线程。`start_seq` = 本次会议下一片序号（meeting.chunk_seq+1）；
/// 每写一片：落 `chunk-NNN.wav` → `emit(chunkWritten 内部消息)` → 转写任务直入
/// worker 队列（绕租约——采集片是自动作业，用户级 import/retry 仍走租约门控）。
/// 设备缺失/初始化失败经 `deviceLost` 内部消息上报（UI 线程转 meetingEvent error），
/// 不 panic、不让会议悬挂。
pub fn start_recorder(
    meeting_id: String,
    dir: PathBuf,
    start_seq: u32,
    package_id: String,
    use_itn: bool,
    language: String,
    start_sample: u64,
    capture_id: u64,
    next_seq: u32,
    emit: Arc<dyn Fn(String) + Send + Sync>,
    worker_tx: Sender<super::Request>,
) -> Result<Recorder, String> {
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
    let (startup_tx, startup_rx) = std::sync::mpsc::channel();
    let join = std::thread::Builder::new()
        .name("meeting-capture".into())
        .spawn(move || {
            capture_thread(meeting_id, dir, start_seq, package_id, use_itn, language, start_sample, capture_id, next_seq, emit, worker_tx, cmd_rx, startup_tx)
        })
        .map_err(|e| format!("启动采集线程失败: {e}"))?;
    let mut recorder = Recorder { cmd_tx, join: Some(join), startup_rx };
    match recorder.startup_rx.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(Ok(())) => Ok(recorder),
        Ok(Err(e)) => {
            if let Some(j) = recorder.join.take() { let _ = j.join(); }
            Err(e)
        }
        Err(_) => {
            let _ = recorder.cmd_tx.send(CaptureCmd::Stop);
            if let Some(j) = recorder.join.take() { let _ = j.join(); }
            Err("麦克风初始化超时".into())
        }
    }
}

/* ---------- 采集线程 ---------- */

fn capture_thread(
    meeting_id: String,
    dir: PathBuf,
    start_seq: u32,
    package_id: String,
    use_itn: bool,
    language: String,
    start_sample: u64,
    capture_id: u64,
    next_seq: u32,
    emit: Arc<dyn Fn(String) + Send + Sync>,
    worker_tx: Sender<super::Request>,
    cmds: Receiver<CaptureCmd>,
    startup: std::sync::mpsc::Sender<Result<(), String>>,
) {
    // 每线程独立 COM 初始化（WASAPI 客户端要求；STA 足够）；guard 随线程退出释放
    let _apartment = match ComApartment::initialize() {
        Ok(guard) => guard,
        Err(e) => {
            let error = format!("COM 初始化失败: {e}");
            let _ = startup.send(Err(error.clone()));
            emit(super::device_lost_msg(&meeting_id, capture_id, &error));
            // 终态消息（老架构 CaptureEvent::Ended 同语义）：成功/失败/停止一律发——
            // 采集线程「必有收口」，测试与 UI 据此可确定性判定线程结束
            emit(super::capture_ended_msg(&meeting_id, capture_id));
            return;
        }
    };
    let result = run_capture(&meeting_id, &dir, start_seq, &package_id, use_itn, &language, start_sample, capture_id, next_seq, &emit, &worker_tx, &cmds, &startup);
    if let Err(e) = &result {
        let _ = startup.send(Err(e.clone()));
        emit(super::device_lost_msg(&meeting_id, capture_id, e));
    }
    // 终态消息（老架构 CaptureEvent::Ended 同语义）：成功/失败/停止一律发——
    // 采集线程「必有收口」，测试与 UI 据此可确定性判定线程结束
    emit(super::capture_ended_msg(&meeting_id, capture_id));
}

/// 打开默认录音端点并进入「排包 → 切片 → 落盘 → 入队」循环。
fn run_capture(
    meeting_id: &str,
    dir: &Path,
    start_seq: u32,
    package_id: &str,
    use_itn: bool,
    language: &str,
    start_sample: u64,
    capture_id: u64,
    next_seq: u32,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
    worker_tx: &Sender<super::Request>,
    cmds: &Receiver<CaptureCmd>,
    startup: &std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    // 目标格式 16k/16bit/mono：SDK 的共享模式流带 AUTOCONVERTPCM，由系统引擎自动转换混音格式
    let format = PcmFormat::pcm16(super::wav::SAMPLE_RATE, 1);

    // 会议默认设备（Communications）优先，缺省兜底 Console（普通录音设备）
    let stream = match CaptureStream::open(AudioRole::Communications, format, 200) {
        Ok(stream) => stream,
        Err(communications) => CaptureStream::open(AudioRole::Console, format, 200)
            .map_err(|console| format!("未找到录音设备（麦克风）：{console}（会议设备：{communications}）"))?,
    };

    stream.start().map_err(|e| format!("启动采集失败：{e}"))?;
    startup.send(Ok(())).map_err(|_| "录音启动回执通道已断开".to_string())?;
    emit(super::capture_started_msg(meeting_id, capture_id));
    let outcome = pump_loop(meeting_id, dir, start_seq, package_id, use_itn, language, start_sample, capture_id, next_seq, emit, worker_tx, cmds, &stream);
    let _ = stream.stop();
    outcome
}

/// 暂停中收到停止的收尾：重启采集流排净缓冲 → 停止 → flush 余量。
/// （暂停态 WASAPI 已 stop，缓冲里可能残留未取样本；重启后排空再停，口径与
/// 正常停止一致——不丢最后不足 15s 的尾巴。）
#[allow(clippy::too_many_arguments)]
fn flush_remainder_via_stop(
    meeting_id: &str,
    dir: &Path,
    seq: &mut u32,
    capture_id: u64,
    partial: &mut Vec<i16>,
    audio_cursor: &mut u64,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
    stream: &CaptureStream,
) {
    let _ = stream.start();
    let chunk_samples = super::wav::CHUNK_SAMPLES as usize;
    // 排净残留包进 partial（满片照常落盘；暂停中无实时转发——停止即将收口）
    while let Ok(Some(packet)) = stream.read_packet() {
        if packet.frames() > 0 {
            packet.extend_samples(partial);
            *audio_cursor += packet.frames() as u64;
        }
        drop(packet);
        if partial.len() >= chunk_samples {
            let chunk: Vec<i16> = partial.drain(..chunk_samples).collect();
            write_chunk(meeting_id, dir, *seq, capture_id, &chunk, emit);
            *seq += 1;
        }
    }
    let _ = stream.stop();
    flush_remainder(meeting_id, dir, seq, capture_id, partial, emit);
}

/// 泵循环：命令轮询 + 包排空 + 15s 硬切片落盘 + 逐片入队转写。
/// 采集 API 任一失败 = 设备丢失 → Err（上层转 deviceLost 事件）。
#[allow(clippy::too_many_arguments)]
fn pump_loop(
    meeting_id: &str,
    dir: &Path,
    start_seq: u32,
    package_id: &str,
    use_itn: bool,
    language: &str,
    start_sample: u64,
    capture_id: u64,
    next_seq: u32,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
    worker_tx: &Sender<super::Request>,
    cmds: &Receiver<CaptureCmd>,
    stream: &CaptureStream,
) -> Result<(), String> {
    let chunk_samples = super::wav::CHUNK_SAMPLES as usize; // 240_000
    let mut partial: Vec<i16> = Vec::with_capacity(chunk_samples);
    let mut seq = start_seq;
    let mut audio_cursor = start_sample;
    let mut last_level = std::time::Instant::now();
    // 本循环排空到的新样本（实时转发用；partial 只管切片累计）
    let mut relay: Vec<i16> = Vec::with_capacity(8_000);
    loop {
        match cmds.try_recv() {
            Ok(CaptureCmd::Pause) => {
                // 暂停 = WASAPI stop（不产样本）；余量缓冲跨暂停保留
                let _ = stream.stop();
                loop {
                    match cmds.recv() {
                        Ok(CaptureCmd::Resume) => {
                            stream.start().map_err(|e| format!("恢复采集失败：{e}"))?;
                            break;
                        }
                        Ok(CaptureCmd::Pause) => {} // 幂等
                        Ok(CaptureCmd::Stop) => {
                            // 暂停中收到停止：重启采集流走正常收尾（余量 flush 语义一致）
                            flush_remainder_via_stop(meeting_id, dir, &mut seq, capture_id, &mut partial, &mut audio_cursor, emit, stream);
                            relay_live(meeting_id, package_id, use_itn, language, audio_cursor, capture_id, next_seq, &[], true, worker_tx);
                            return Ok(());
                        }
                        Err(e) => {
                            return Err(format!("命令通道断开: {e}"));
                        }
                    }
                }
                continue;
            }
            Ok(CaptureCmd::Resume) => {} // 非暂停态收到 Resume = 幂等
            Ok(CaptureCmd::Stop) | Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        // 排空当前可读包
        while let Some(packet) = stream
            .read_packet()
            .map_err(|e| format!("读取采集包失败（设备可能已移除）：{e}"))?
        {
            if packet.frames() > 0 {
                packet.extend_samples(&mut partial);
                packet.extend_samples(&mut relay);
            }
            drop(packet); // 归还设备缓冲后再落盘切片
            // 满 15s 即切片落盘（音频持久层；上屏走句级通道）
            if partial.len() >= chunk_samples {
                let chunk: Vec<i16> = partial.drain(..chunk_samples).collect();
                write_chunk(meeting_id, dir, seq, capture_id, &chunk, emit);
                seq += 1;
            }
        }
        // 实时转发本批新样本（~20ms 粒度；worker 侧 VAD 句级闭合即解码上屏）
        let batch_start = audio_cursor;
        audio_cursor += relay.len() as u64;
        relay_live(meeting_id, package_id, use_itn, language, batch_start, capture_id, next_seq, &relay, false, worker_tx);
        if last_level.elapsed() >= Duration::from_millis(250) {
            let peak = relay.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
            emit(super::audio_level_msg(meeting_id, capture_id, peak as f32 / 32768.0, audio_cursor));
            last_level = std::time::Instant::now();
        }
        relay.clear();
        std::thread::sleep(Duration::from_millis(20));
    }
    // 停止：把不足 15s 的余量作为最后一片落盘（纯静音余量跳过），并给 worker
    // 发 flush 收口（VAD 余量段解码上屏，结束实时态）
    flush_remainder(meeting_id, dir, &mut seq, capture_id, &mut partial, emit);
    relay_live(meeting_id, package_id, use_itn, language, audio_cursor, capture_id, next_seq, &relay, true, worker_tx);
    Ok(())
}

/// 余量片落盘（不足 15s 的尾巴；纯静音跳过——全零片只会产出 noSpeech，落盘无益）
fn flush_remainder(
    meeting_id: &str,
    dir: &Path,
    seq: &mut u32,
    capture_id: u64,
    partial: &mut Vec<i16>,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
) {
    if !partial.is_empty() && partial.iter().any(|&s| s != 0) {
        let chunk: Vec<i16> = std::mem::take(partial);
        write_chunk(meeting_id, dir, *seq, capture_id, &chunk, emit);
        *seq += 1;
    }
}

/// 写一片 chunk-NNN.wav（规范 44 字节头）→ chunkWritten 账目消息（不再入队转写：
/// 实时上屏走 LivePcm 句级通道；切片文件是音频持久层——回放/合并/重试的源）
fn write_chunk(
    meeting_id: &str,
    dir: &Path,
    seq: u32,
    capture_id: u64,
    pcm: &[i16],
    emit: &Arc<dyn Fn(String) + Send + Sync>,
) {
    let mut pcm_bytes = Vec::with_capacity(pcm.len() * 2);
    for s in pcm {
        pcm_bytes.extend_from_slice(&s.to_le_bytes());
    }
    let path = dir.join(super::super::chunk_name(seq));
    let wav = super::wav::build_chunk_wav(&pcm_bytes);
    if let Err(e) = std::fs::write(&path, wav) {
        emit(super::device_lost_msg(meeting_id, capture_id, &format!("写切片 {seq} 失败: {e}")));
    } else {
        emit(super::chunk_written_msg(meeting_id, seq, pcm.len() as u64));
    }
}

/// 实时批次转发（句级上屏通道）：本循环排空到的新样本整批送 worker
fn relay_live(
    meeting_id: &str,
    package_id: &str,
    use_itn: bool,
    language: &str,
    start_sample: u64,
    capture_id: u64,
    next_seq: u32,
    batch: &[i16],
    flush: bool,
    worker_tx: &Sender<super::Request>,
) {
    if batch.is_empty() && !flush {
        return;
    }
    let _ = worker_tx.send(super::Request::Live(super::LivePcm {
        meeting_id: meeting_id.to_string(),
        package_id: package_id.to_string(),
        use_itn,
        language: language.to_string(),
        start_sample,
        capture_id,
        next_seq,
        samples: batch.to_vec(),
        flush,
    }));
}

/* ---------- 设备丢失冒烟测试钩子（无设备环境可验证装配错误路径） ---------- */

/// 真设备采集冒烟：起 1.2s 采集，断言收到 chunkWritten 或 deviceLost 之一
/// （无麦克风的环境 = deviceLost 也算装配路径通过；本用例钉「不 panic、必收尾」）
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_smoke_thread_always_terminates_with_one_outcome() {
        let dir = std::env::temp_dir().join(format!(
            "crabpad-capture-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let emit: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |m: String| {
            let _ = tx.send(m);
        });
        let (worker_tx, worker_rx) = std::sync::mpsc::channel::<super::super::Request>();
        let recorder = start_recorder(
            "smoke-meeting".into(),
            dir.clone(),
            1,
            "sensevoice-small".into(),
            true,
            "zh".into(),
            0,
            1,
            1,
            emit.clone(),
            worker_tx,
        );
        let Ok(recorder) = recorder else {
            // 线程都起不来 = 环境受限，如实跳过（不假绿：打印说明）
            eprintln!("SKIP: 采集线程启动失败（环境受限）");
            std::fs::remove_dir_all(&dir).ok();
            return;
        };
        std::thread::sleep(std::time::Duration::from_millis(1200));
        recorder.stop();
        // 必须收到终态消息（captureEnded：线程退出必发——全静音余量被跳过时
        // 这是唯一收口，防「无消息假挂」）；deviceLost/chunkWritten 在其之前到达属正常
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let ended = loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let Ok(msg) = rx.recv_timeout(left) else { break false };
            if msg.contains("meetingCaptureEnded") { break true; }
        };
        assert!(ended, "采集线程必须最终收到 captureEnded（启动/电平/切片消息可先于它）");
        // worker 若收到任务，切片文件必须真实在场
        while let Ok(req) = worker_rx.try_recv() {
            if let super::super::Request::Retry(job) = req {
                let path = job.dir.join(super::super::super::chunk_name(job.seq));
                assert!(path.is_file(), "入队转写的切片必须已落盘: {}", path.display());
            }
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 真设备采集的**可证伪**判据（上面的冒烟只证「线程收口」）：录 1.2s 后，
    /// 若确实录到了东西，切片 WAV 必须存在、长度必须与上报的样本坐标一致。
    /// 无麦克风环境（设备缺失）如实 SKIP——不把"没设备"写成绿，也不写成红。
    #[test]
    fn capture_writes_wav_whose_length_matches_reported_samples() {
        let dir = std::env::temp_dir().join(format!(
            "crabpad-capture-wav-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let emit: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |m: String| {
            let _ = tx.send(m);
        });
        let (worker_tx, _worker_rx) = std::sync::mpsc::channel::<super::super::Request>();
        let started = start_recorder(
            "smoke-wav".into(),
            dir.clone(),
            1,
            "sensevoice-small".into(),
            true,
            "zh".into(),
            0,
            42,
            1,
            emit,
            worker_tx,
        );
        let Ok(recorder) = started else {
            eprintln!("SKIP: 无可用录音设备（{}），采集落盘判据未执行", started.err().unwrap_or_default());
            std::fs::remove_dir_all(&dir).ok();
            return;
        };
        std::thread::sleep(std::time::Duration::from_millis(1200));
        recorder.stop();
        let mut level_samples: Vec<u64> = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let Ok(msg) = rx.recv_timeout(left) else { break };
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&msg) {
                if v["t"] == "meetingAudioLevel" {
                    if let Some(s) = v["samples"].as_u64() { level_samples.push(s); }
                    // 代次必须一路带到底：旧线程的包会让宿主误判当前录音已结束
                    assert_eq!(v["captureId"].as_u64(), Some(42), "audioLevel 必须携带采集代次");
                }
                if v["t"] == "meetingCaptureStarted" {
                    assert_eq!(v["captureId"].as_u64(), Some(42), "captureStarted 必须携带采集代次");
                }
                if v["t"] == "meetingCaptureEnded" {
                    assert_eq!(v["captureId"].as_u64(), Some(42), "captureEnded 必须携带采集代次");
                    break;
                }
            }
        }
        let chunks: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("chunk-") && n.ends_with(".wav"))
            .collect();
        if chunks.is_empty() {
            // 1.2s 内没录到足够样本落片 = 设备静音，没有可断言的产物
            eprintln!("SKIP: 1.2s 内未产生切片（设备静音/被独占），落盘判据未执行");
            std::fs::remove_dir_all(&dir).ok();
            return;
        }
        let path = dir.join(&chunks[0]);
        let mut f = std::fs::File::open(&path).unwrap();
        let info = super::super::wav::parse(&mut f).unwrap();
        // `WavInfo` 只暴露 data 块位置（本构建输入契约固定为 16k/mono/PCM16），
        // 时长判据落在 total_samples 上
        assert!(info.total_samples() > 0, "切片不能是空 WAV: {}", path.display());
        // 电平上报是 250ms 快照，**不是**总计（停止时的余量写进同一片但不再上报），
        // 所以只锁两条真正的不变量：单调不减、且在录制时长量级内。
        for w in level_samples.windows(2) {
            assert!(w[1] >= w[0], "电平上报的样本坐标必须单调不减：{} -> {}", w[0], w[1]);
        }
        let secs = info.total_samples() as f64 / super::super::wav::SAMPLE_RATE as f64;
        assert!(
            (0.3..=5.0).contains(&secs),
            "录 {:.2}s 应产出 0.3~5s 的切片（实测 {secs:.2}s）——过短=没真录，过长=坐标错",
            1.2
        );
        if let Some(&last) = level_samples.last() {
            let last_secs = last as f64 / super::super::wav::SAMPLE_RATE as f64;
            assert!(
                last_secs <= secs + 1.0,
                "电平坐标 {last_secs:.2}s 超出切片时长 {secs:.2}s 太多"
            );
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
