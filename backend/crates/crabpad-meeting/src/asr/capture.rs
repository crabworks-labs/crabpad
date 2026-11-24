//! 会议实时录音（期二，设计 §4.2 W2 / §9.2）：WASAPI 共享模式 16k/mono/PCM16
//! 采集线程 + 15 秒硬切片。**双通道**（2026-10-24 微信式句级落地）：
//! ① 每个排空批次（~20-125ms）实时转发 worker（LivePcm → VAD 句级切分 →
//!    闭合即解码上屏，说完 ~1s 出字）；
//! ② 15s 硬切片照常落盘 chunk-NNN.wav（音频持久层：回放/合并/重试的源），
//!    经 chunkWritten 只做账目（不再逐片转写——上屏走句级通道）。
//!
//! WASAPI 链路移植自老架构 `release/webview2:src/meeting_audio.rs`（本仓已验证的
//! vtable 直调模式；windows-sys 不含 WASAPI 接口，IID/CLSID/槽位为 Windows SDK
//! mmdeviceapi.h / audioclient.h 的 OS 级稳定 ABI 常量）。差异点：老架构把 PCM 批次
//! 交给外部管线；本模块**切片与落盘就在采集线程内完成**（不碰 meeting.json——
//! 会话权威写权在 UI 线程，逐片经 `chunkWritten` 内部消息对账）。
//!
//! 切片口径与导入路径严格一致（wav.rs 的 15s 硬窗口）：实时流按 240,000 样本切，
//! 停止时把不足 15s 的余量作为最后一片落盘（短片重转/回放/合并语义全部复用）。
//! 暂停 = WASAPI stop（不产样本）；恢复 = 重启采集、余量缓冲跨暂停保留。

// 本文件全部为移植自老架构 meeting_audio.rs 的 FFI 泵代码（vtable 直调 + 原始指针），
// 已验证明确；edition 2024 要求 unsafe fn 体内逐行包 unsafe 块——此处按模块整体豁免
// 并保持函数边界不变（每个 unsafe fn 仍是唯一入口）。
#![allow(unsafe_op_in_unsafe_fn)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;

use windows_sys::Win32::Media::Audio::WAVEFORMATEX;
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows_sys::Win32::System::Threading::Sleep;

/* ---------- COM 常量（Windows ABI，mmdeviceapi.h / audioclient.h） ---------- */

pub(crate) type HRESULT = i32;
pub(crate) const S_OK: HRESULT = 0;
pub(crate) const S_FALSE: HRESULT = 1;

const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> windows_sys::core::GUID {
    windows_sys::core::GUID { data1: d1, data2: d2, data3: d3, data4: d4 }
}

pub(crate) const CLSID_MMDEVICE_ENUMERATOR: windows_sys::core::GUID =
    guid(0xBCDE0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E]);
pub(crate) const IID_IMMDEVICE_ENUMERATOR: windows_sys::core::GUID =
    guid(0xA95664D2, 0x9614, 0x4F35, [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6]);
pub(crate) const IID_IAUDIO_CLIENT: windows_sys::core::GUID =
    guid(0x1CB9AD4C, 0xDBFA, 0x4C32, [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2]);
const IID_IAUDIO_CAPTURE_CLIENT: windows_sys::core::GUID =
    guid(0xC8ADBD64, 0xE71E, 0x48A0, [0xA4, 0xDE, 0x18, 0x5C, 0x39, 0x5C, 0xD3, 0x17]);

/// AUDCLNT_SHAREMODE_SHARED
pub(crate) const SHARE_MODE_SHARED: u32 = 0;
/// AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM：共享模式接受任意格式（系统引擎自动转换）
pub(crate) const STREAM_FLAG_AUTO_CONVERT: u32 = 0x8000_0000;
/// AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY：重采样用默认质量
pub(crate) const STREAM_FLAG_SRC_DEFAULT: u32 = 0x0800_0000;
/// AUDCLNT_BUFFERFLAGS_SILENT：本包静音（数据未定义，按 0 计）
const BUFFER_FLAG_SILENT: u32 = 0x2;
/// EDataFlow::eCapture
const DATA_FLOW_CAPTURE: u32 = 1;
/// ERole::eCommunications（会议默认设备）与 eConsole 兜底
const ROLE_COMMUNICATIONS: u32 = 2;
pub(crate) const ROLE_CONSOLE: u32 = 0;
/// 采集缓冲 200ms（hns，100ns 单位）
const BUFFER_HNS: i64 = 2_000_000;

/* ---------- vtable 声明（槽位序 = 头文件方法序；IUnknown 占 0-2） ---------- */

/// IMMDeviceEnumerator：[3] EnumAudioEndpoints [4] GetDefaultAudioEndpoint
#[repr(C)]
pub(crate) struct ImmDeviceEnumeratorVtbl {
    _qi: usize,
    _add_ref: usize,
    pub(crate) release: unsafe extern "system" fn(*mut c_void) -> u32,
    _enum_audio_endpoints: usize,
    pub(crate) get_default_audio_endpoint:
        unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> HRESULT,
}
/// IMMDevice：[3] Activate
#[repr(C)]
pub(crate) struct ImmDeviceVtbl {
    _qi: usize,
    _add_ref: usize,
    pub(crate) release: unsafe extern "system" fn(*mut c_void) -> u32,
    pub(crate) activate: unsafe extern "system" fn(
        *mut c_void, *const windows_sys::core::GUID, u32, *mut c_void, *mut *mut c_void,
    ) -> HRESULT,
}
/// IAudioClient：[3] Initialize [4] GetBufferSize [5] GetStreamLatency [6] GetCurrentPadding
/// [7] IsFormatSupported [8] GetMixFormat [9] GetDevicePeriod [10] Start [11] Stop
#[repr(C)]
struct AudioClientVtbl {
    _qi: usize,
    _add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    initialize: unsafe extern "system" fn(
        *mut c_void, u32, u32, i64, i64, *const WAVEFORMATEX, *const windows_sys::core::GUID,
    ) -> HRESULT,
    _get_buffer_size: usize,
    _get_stream_latency: usize,
    _get_current_padding: usize,
    _is_format_supported: usize,
    _get_mix_format: usize,
    _get_device_period: usize,
    start: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    stop: unsafe extern "system" fn(*mut c_void) -> HRESULT,
}
/// IAudioCaptureClient：[3] GetBuffer [4] ReleaseBuffer [5] GetNextPacketSize
#[repr(C)]
struct AudioCaptureClientVtbl {
    _qi: usize,
    _add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_buffer: unsafe extern "system" fn(
        *mut c_void, *mut *mut u8, *mut u32, *mut u32, *mut i64, *mut i64,
    ) -> HRESULT,
    release_buffer: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    get_next_packet_size: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
}

/// COM 对象首字段即 vtable 指针（老架构 webhost/com.rs 同款读取）
#[inline]
pub(crate) unsafe fn vtbl<T>(obj: *mut c_void) -> *const T {
    *(obj as *const *const T)
}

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
        .spawn(move || unsafe {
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

unsafe fn capture_thread(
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
    // 每线程独立 COM 初始化（WASAPI 客户端要求；STA 足够）
    let cohr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
    if cohr != S_OK && cohr != S_FALSE {
        let error = format!("COM 初始化失败: 0x{cohr:08X}");
        let _ = startup.send(Err(error.clone()));
        emit(super::device_lost_msg(&meeting_id, capture_id, &error));
        return;
    }
    let result = run_capture(&meeting_id, &dir, start_seq, &package_id, use_itn, &language, start_sample, capture_id, next_seq, &emit, &worker_tx, &cmds, &startup);
    if let Err(e) = &result {
        let _ = startup.send(Err(e.clone()));
        emit(super::device_lost_msg(&meeting_id, capture_id, e));
    }
    // 终态消息（老架构 CaptureEvent::Ended 同语义）：成功/失败/停止一律发——
    // 采集线程「必有收口」，测试与 UI 据此可确定性判定线程结束
    emit(super::capture_ended_msg(&meeting_id, capture_id));
    CoUninitialize();
}

/// 装配 WASAPI 链路并进入「排包 → 切片 → 落盘 → 入队」循环；出口统一 Release（先内后外）
unsafe fn run_capture(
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
    let hr_map = |hr: HRESULT, what: &str| -> Result<(), String> {
        if hr < 0 {
            Err(format!("{what}（0x{:08X}）", hr as u32))
        } else {
            Ok(())
        }
    };

    let mut enumerator: *mut c_void = std::ptr::null_mut();
    hr_map(
        CoCreateInstance(
            &CLSID_MMDEVICE_ENUMERATOR,
            std::ptr::null_mut(),
            CLSCTX_ALL,
            &IID_IMMDEVICE_ENUMERATOR,
            &mut enumerator,
        ),
        "创建设备枚举器失败",
    )?;
    let vt_enum = vtbl::<ImmDeviceEnumeratorVtbl>(enumerator);

    // 会议默认设备（Communications）优先，缺省兜底 Console（普通录音设备）
    let mut device: *mut c_void = std::ptr::null_mut();
    let mut hr = ((*vt_enum).get_default_audio_endpoint)(
        enumerator, DATA_FLOW_CAPTURE, ROLE_COMMUNICATIONS, &mut device,
    );
    if hr < 0 {
        hr = ((*vt_enum).get_default_audio_endpoint)(
            enumerator, DATA_FLOW_CAPTURE, ROLE_CONSOLE, &mut device,
        );
    }
    hr_map(hr, "未找到录音设备（麦克风）")?;
    let vt_dev = vtbl::<ImmDeviceVtbl>(device);

    let mut client: *mut c_void = std::ptr::null_mut();
    hr_map(
        ((*vt_dev).activate)(device, &IID_IAUDIO_CLIENT, CLSCTX_ALL, std::ptr::null_mut(), &mut client),
        "激活音频客户端失败",
    )?;
    let vt_client = vtbl::<AudioClientVtbl>(client);

    // 目标格式 16k/16bit/mono：AUTOCONVERTPCM 让共享模式引擎自动转换混音格式
    let fmt = WAVEFORMATEX {
        wFormatTag: 1, // WAVE_FORMAT_PCM
        nChannels: 1,
        nSamplesPerSec: super::wav::SAMPLE_RATE,
        nAvgBytesPerSec: super::wav::SAMPLE_RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    hr_map(
        ((*vt_client).initialize)(
            client,
            SHARE_MODE_SHARED,
            STREAM_FLAG_AUTO_CONVERT | STREAM_FLAG_SRC_DEFAULT,
            BUFFER_HNS,
            0,
            &fmt,
            std::ptr::null(),
        ),
        "音频格式初始化失败",
    )?;

    let mut capture: *mut c_void = std::ptr::null_mut();
    hr_map(
        audio_client_get_service(client, &IID_IAUDIO_CAPTURE_CLIENT, &mut capture),
        "获取采集客户端失败",
    )?;
    let vt_cap = vtbl::<AudioCaptureClientVtbl>(capture);

    hr_map(((*vt_client).start)(client), "启动采集失败")?;
    startup.send(Ok(())).map_err(|_| "录音启动回执通道已断开".to_string())?;
    emit(super::capture_started_msg(meeting_id, capture_id));
    let outcome = pump_loop(meeting_id, dir, start_seq, package_id, use_itn, language, start_sample, capture_id, next_seq, emit, worker_tx, cmds, vt_client, client, vt_cap, capture);


    ((*vt_client).stop)(client);
    ((*vt_cap).release)(capture);
    ((*vt_client).release)(client);
    ((*vt_dev).release)(device);
    ((*vt_enum).release)(enumerator);
    outcome
}

/// 暂停中收到停止的收尾：重启采集流排净缓冲 → 停止 → flush 余量。
/// （暂停态 WASAPI 已 stop，缓冲里可能残留未取样本；重启后排空再停，口径与
/// 正常停止一致——不丢最后不足 15s 的尾巴。）
#[allow(clippy::too_many_arguments)]
unsafe fn flush_remainder_via_stop(
    meeting_id: &str,
    dir: &Path,
    seq: &mut u32,
    capture_id: u64,
    partial: &mut Vec<i16>,
    audio_cursor: &mut u64,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
    vt_client: *const AudioClientVtbl,
    client: *mut c_void,
    vt_cap: *const AudioCaptureClientVtbl,
    capture: *mut c_void,
) {
    ((*vt_client).start)(client);
    // 排净残留包进 partial（满片照常落盘；暂停中无实时转发——停止即将收口）
    loop {
        let mut packets: u32 = 0;
        if ((*vt_cap).get_next_packet_size)(capture, &mut packets) < 0 || packets == 0 {
            break;
        }
        let mut data: *mut u8 = std::ptr::null_mut();
        let mut frames: u32 = 0;
        let mut flags: u32 = 0;
        if ((*vt_cap).get_buffer)(capture, &mut data, &mut frames, &mut flags, std::ptr::null_mut(), std::ptr::null_mut()) < 0 {
            break;
        }
        if frames > 0 {
            if flags & BUFFER_FLAG_SILENT != 0 {
                partial.extend(std::iter::repeat_n(0i16, frames as usize));
                *audio_cursor += frames as u64;
            } else {
                let bytes = std::slice::from_raw_parts(data, frames as usize * 2);
                for ch in bytes.chunks_exact(2) {
                    partial.push(i16::from_le_bytes([ch[0], ch[1]]));
                }
                *audio_cursor += frames as u64;
            }
            ((*vt_cap).release_buffer)(capture, frames);
        }
        if partial.len() >= super::wav::CHUNK_SAMPLES as usize {
            let chunk: Vec<i16> = partial.drain(..super::wav::CHUNK_SAMPLES as usize).collect();
            write_chunk(meeting_id, dir, *seq, capture_id, &chunk, emit);
            *seq += 1;
        }
    }
    ((*vt_client).stop)(client);
    flush_remainder(meeting_id, dir, seq, capture_id, partial, emit);
}

/// 泵循环：命令轮询 + 包排空 + 15s 硬切片落盘 + 逐片入队转写。
/// 采集 API 任一负 HRESULT = 设备丢失 → Err（上层转 deviceLost 事件）。
#[allow(clippy::too_many_arguments)]
unsafe fn pump_loop(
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
    vt_client: *const AudioClientVtbl,
    client: *mut c_void,
    vt_cap: *const AudioCaptureClientVtbl,
    capture: *mut c_void,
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
                ((*vt_client).stop)(client);
                loop {
                    match cmds.recv() {
                        Ok(CaptureCmd::Resume) => {
                            let hr = ((*vt_client).start)(client);
                            if hr < 0 {
                                return Err(format!("恢复采集失败（0x{:08X}）", hr as u32));
                            }
                            break;
                        }
                        Ok(CaptureCmd::Pause) => {} // 幂等
                        Ok(CaptureCmd::Stop) => {
                            // 暂停中收到停止：重启采集流走正常收尾（余量 flush 语义一致）
                            ((*vt_client).start)(client);
                            flush_remainder_via_stop(meeting_id, dir, &mut seq, capture_id, &mut partial, &mut audio_cursor, emit, vt_client, client, vt_cap, capture);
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
        loop {
            let mut packets: u32 = 0;
            if ((*vt_cap).get_next_packet_size)(capture, &mut packets) < 0 {
                return Err("读取采集包失败（设备可能已移除）".to_string());
            }
            if packets == 0 {
                break;
            }
            let mut data: *mut u8 = std::ptr::null_mut();
            let mut frames: u32 = 0;
            let mut flags: u32 = 0;
            if ((*vt_cap).get_buffer)(
                capture, &mut data, &mut frames, &mut flags,
                std::ptr::null_mut(), std::ptr::null_mut(),
            ) < 0
            {
                return Err("获取音频缓冲失败（设备可能已移除）".to_string());
            }
            if frames > 0 {
                if flags & BUFFER_FLAG_SILENT != 0 {
                    partial.extend(std::iter::repeat(0i16).take(frames as usize));
                    relay.extend(std::iter::repeat(0i16).take(frames as usize));
                } else {
                    let bytes = std::slice::from_raw_parts(data, frames as usize * 2);
                    for ch in bytes.chunks_exact(2) {
                        let s16 = i16::from_le_bytes([ch[0], ch[1]]);
                        partial.push(s16);
                        relay.push(s16);
                    }
                }
                ((*vt_cap).release_buffer)(capture, frames);
            }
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
        if last_level.elapsed() >= std::time::Duration::from_millis(250) {
            let peak = relay.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
            emit(super::audio_level_msg(meeting_id, capture_id, peak as f32 / 32768.0, audio_cursor));
            last_level = std::time::Instant::now();
        }
        relay.clear();
        Sleep(20);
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

/// IAudioClient::GetService（槽 14）转发（vtbl 结构未内联该槽，按槽位序号直取）
unsafe fn audio_client_get_service(
    client: *mut c_void,
    iid: *const windows_sys::core::GUID,
    out: &mut *mut c_void,
) -> HRESULT {
    type GetServiceFn =
        unsafe extern "system" fn(*mut c_void, *const windows_sys::core::GUID, *mut *mut c_void) -> HRESULT;
    let vtbl_ptr: *const usize = *(client as *const *const usize);
    let get_service: GetServiceFn = std::mem::transmute(*vtbl_ptr.add(14));
    get_service(client, iid, out)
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
