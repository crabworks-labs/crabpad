//! 会议录音回放（期二补丁，用户报告「录音无法再次播放」根因：前端沿用 WebView2
//! 时代的 `app.local/meeting-audio` 虚拟通道，原生宿主从未实现——设计 §2.2 明示
//! 回放内核属后续工作，本模块补上）。WASAPI 共享模式渲染线程：16k/mono/PCM16
//! 直喂（AUTOCONVERTPCM 由系统引擎转混音格式），文件播完自动 drain 并上报。
//!
//! WASAPI 链路与 capture.rs 同款 vtable 直调模式（IID/CLSID 为 Windows SDK
//! mmdeviceapi.h / audioclient.h 的 OS 级稳定 ABI 常量）。一次只有一个回放
//! （宿主 AppShell 持句柄，新播先停旧）。

#![allow(unsafe_op_in_unsafe_fn)] // 移植自老架构 meeting_audio.rs 的 FFI 泵代码，同 capture.rs 口径

use std::ffi::c_void;
use std::io::{Read, Seek};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};

use windows_sys::Win32::Media::Audio::WAVEFORMATEX;
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows_sys::Win32::System::Threading::Sleep;

use super::capture::{
    vtbl, IID_IAUDIO_CLIENT, ROLE_CONSOLE, SHARE_MODE_SHARED, S_FALSE, S_OK, STREAM_FLAG_AUTO_CONVERT,
    STREAM_FLAG_SRC_DEFAULT,
};

/// EDataFlow::eRender
const DATA_FLOW_RENDER: u32 = 0;
const IID_IAUDIO_RENDER_CLIENT: windows_sys::core::GUID = windows_sys::core::GUID {
    data1: 0xF294ACFC,
    data2: 0x3146,
    data3: 0x4483,
    data4: [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2],
};

/// IAudioClient：[6] GetCurrentPadding（渲染侧要用它算可写余量）
#[repr(C)]
struct AudioClientVtbl {
    _qi: usize,
    _add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    initialize: unsafe extern "system" fn(
        *mut c_void, u32, u32, i64, i64, *const WAVEFORMATEX, *const windows_sys::core::GUID,
    ) -> HRESULT,
    get_buffer_size: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    _get_stream_latency: usize,
    get_current_padding: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    _is_format_supported: usize,
    _get_mix_format: usize,
    _get_device_period: usize,
    start: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    stop: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    reset: unsafe extern "system" fn(*mut c_void) -> HRESULT,
}
/// IAudioRenderClient：[3] GetBuffer [4] ReleaseBuffer
#[repr(C)]
struct AudioRenderClientVtbl {
    _qi: usize,
    _add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_buffer: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> HRESULT,
    release_buffer: unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT,
}

type HRESULT = i32;

fn audio_result(hr: HRESULT, what: &str) -> Result<(), String> {
    if hr < 0 {
        Err(format!("{what}（0x{:08X}）", hr as u32))
    } else {
        Ok(())
    }
}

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
        let mut pcm = vec![0u8; info.data_len as usize];
        f.read_exact(&mut pcm).map_err(|e| format!("读取音频载荷失败: {e}"))?;
        (pcm, info.total_samples())
    };
    // 起播位置按样本预置（点文跳转/续播）：不要让设备先放出开头几十毫秒再跳
    let start_sample = initial_sample.min(total_samples);
    let position = Arc::new(AtomicU64::new(start_sample));
    let position_shared = position.clone();
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
    let join = std::thread::Builder::new()
        .name("meeting-playback".into())
        .spawn(move || unsafe {
            playback_thread(meeting_id, name, pcm, position, emit, cmd_rx, id, start_sample);
        })
        .map_err(|e| format!("启动回放线程失败: {e}"))?;
    Ok(Player { cmd_tx, join: Some(join), position_samples: position_shared, total_samples, meeting_start_sample, id })
}

unsafe fn playback_thread(
    meeting_id: String,
    name: String,
    pcm: Vec<u8>,
    position: Arc<AtomicU64>,
    emit: Arc<dyn Fn(String) + Send + Sync>,
    cmds: Receiver<PlaybackCmd>,
    id: u64,
    start_sample: u64,
) {
    let cohr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
    if cohr != S_OK && cohr != S_FALSE {
        emit(super::playback_finished_msg(&meeting_id, &name, id, Some("回放 COM 初始化失败")));
        return;
    }
    let result = run_playback(&meeting_id, &name, &pcm, &position, &emit, &cmds, id, start_sample);
    emit(super::playback_finished_msg(&meeting_id, &name, id, result.err().as_deref()));
    CoUninitialize();
}

unsafe fn run_playback(
    meeting_id: &str,
    name: &str,
    pcm: &[u8],
    position: &Arc<AtomicU64>,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
    cmds: &Receiver<PlaybackCmd>,
    id: u64,
    start_sample: u64,
) -> Result<(), String> {
    let audio_result = audio_result;
    let mut enumerator: *mut c_void = std::ptr::null_mut();
    audio_result(
        CoCreateInstance(
            &super::capture::CLSID_MMDEVICE_ENUMERATOR,
            std::ptr::null_mut(),
            CLSCTX_ALL,
            &super::capture::IID_IMMDEVICE_ENUMERATOR,
            &mut enumerator,
        ),
        "创建设备枚举器失败",
    )?;
    let vt_enum = vtbl::<super::capture::ImmDeviceEnumeratorVtbl>(enumerator);
    let mut device: *mut c_void = std::ptr::null_mut();
    let hr = ((*vt_enum).get_default_audio_endpoint)(enumerator, DATA_FLOW_RENDER, ROLE_CONSOLE, &mut device);
    audio_result(hr, "未找到播放设备（扬声器）")?;
    let vt_dev = vtbl::<super::capture::ImmDeviceVtbl>(device);

    let mut client: *mut c_void = std::ptr::null_mut();
    audio_result(
        ((*vt_dev).activate)(device, &IID_IAUDIO_CLIENT, CLSCTX_ALL, std::ptr::null_mut(), &mut client),
        "激活音频客户端失败",
    )?;
    let vt_client = vtbl::<AudioClientVtbl>(client);

    let fmt = WAVEFORMATEX {
        wFormatTag: 1,
        nChannels: 1,
        nSamplesPerSec: super::wav::SAMPLE_RATE,
        nAvgBytesPerSec: super::wav::SAMPLE_RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    audio_result(
        ((*vt_client).initialize)(
            client,
            SHARE_MODE_SHARED,
            STREAM_FLAG_AUTO_CONVERT | STREAM_FLAG_SRC_DEFAULT,
            2_000_000, // 200ms
            0,
            &fmt,
            std::ptr::null(),
        ),
        "音频格式初始化失败",
    )?;

    let mut render: *mut c_void = std::ptr::null_mut();
    audio_result(
        audio_client_get_service(client, &IID_IAUDIO_RENDER_CLIENT, &mut render),
        "获取渲染客户端失败",
    )?;
    let vt_render = vtbl::<AudioRenderClientVtbl>(render);

    let mut buffer_frames: u32 = 0;
    audio_result(((*vt_client).get_buffer_size)(client, &mut buffer_frames), "查询缓冲长度失败")?;
    audio_result(((*vt_client).start)(client), "启动回放失败")?;

    let outcome = feed_loop(pcm, position, cmds, vt_client, client, vt_render, render, buffer_frames, meeting_id, name, emit, id, start_sample);

    ((*vt_client).stop)(client);
    ((*vt_render).release)(render);
    ((*vt_client).release)(client);
    ((*vt_dev).release)(device);
    ((*vt_enum).release)(enumerator);
    let _ = (meeting_id, name, emit);
    outcome
}

/// 喂数据循环：填满缓冲可写余量 → 文件耗尽后等缓冲排空 → 返回（上层报 finished）。
/// Stop 命令即时退出（设备侧已写出的 ≤200ms 余量自然播完，属可接受停止延迟）。
unsafe fn feed_loop(
    pcm: &[u8],
    position: &Arc<AtomicU64>,
    cmds: &Receiver<PlaybackCmd>,
    vt_client: *const AudioClientVtbl,
    client: *mut c_void,
    vt_render: *const AudioRenderClientVtbl,
    render: *mut c_void,
    buffer_frames: u32,
    meeting_id: &str,
    name: &str,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
    id: u64,
    start_sample: u64,
) -> Result<(), String> {
    let mut fed: usize = (start_sample as usize).min(pcm.len() / 2) * 2; // 字节游标（2 字节/帧）
    let mut last_report = std::time::Instant::now();
    loop {
        if last_report.elapsed() >= std::time::Duration::from_millis(100) {
            let mut padding: u32 = 0;
            if ((*vt_client).get_current_padding)(client, &mut padding) >= 0 {
                let played = (fed / 2).saturating_sub(padding as usize) as u64;
                position.store(played, Ordering::Relaxed);
                emit(super::playback_position_msg(meeting_id, name, id, played, pcm.len() as u64 / 2));
            }
            last_report = std::time::Instant::now();
        }
        match cmds.try_recv() {
            Ok(PlaybackCmd::Seek(sample)) => {
                // 跳转必须清设备侧旧缓冲（只改游标会让旧音频继续响几十到几百毫秒）
                audio_result(((*vt_client).stop)(client), "停止旧音频缓冲失败")?;
                audio_result(((*vt_client).reset)(client), "清除旧音频缓冲失败")?;
                fed = (sample as usize).min(pcm.len() / 2) * 2;
                position.store((fed / 2) as u64, Ordering::Relaxed);
                audio_result(((*vt_client).start)(client), "跳转后恢复播放失败")?;
                emit(super::playback_position_msg(meeting_id, name, id, (fed / 2) as u64, pcm.len() as u64 / 2));
            }
            Ok(PlaybackCmd::Stop) | Err(std::sync::mpsc::TryRecvError::Disconnected) => return Ok(()),
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        if fed >= pcm.len() {
            // 文件写完（或拖到末尾）：等缓冲排空（padding→0）即真正播完
            loop {
                match cmds.try_recv() {
                    Ok(PlaybackCmd::Seek(sample)) => {
                        audio_result(((*vt_client).stop)(client), "停止旧音频缓冲失败")?;
                        audio_result(((*vt_client).reset)(client), "清除旧音频缓冲失败")?;
                        fed = (sample as usize).min(pcm.len() / 2) * 2;
                        position.store((fed / 2) as u64, Ordering::Relaxed);
                        audio_result(((*vt_client).start)(client), "跳转后恢复播放失败")?;
                        break;
                    }
                    Ok(PlaybackCmd::Stop) | Err(std::sync::mpsc::TryRecvError::Disconnected) => return Ok(()),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
                let mut padding: u32 = 0;
                if ((*vt_client).get_current_padding)(client, &mut padding) < 0 {
                    return Err("查询缓冲余量失败（设备可能已移除）".to_string());
                }
                if padding == 0 {
                    position.store(pcm.len() as u64 / 2, Ordering::Relaxed);
                    return Ok(());
                }
                Sleep(20);
            }
            continue;
        }
        let mut padding: u32 = 0;
        if ((*vt_client).get_current_padding)(client, &mut padding) < 0 {
            return Err("查询缓冲余量失败（设备可能已移除）".to_string());
        }
        let available = buffer_frames.saturating_sub(padding) as usize;
        if available == 0 {
            Sleep(20);
            continue;
        }
        let remain_bytes = pcm.len() - fed;
        let want_frames = ((remain_bytes / 2).min(available)) as u32;
        if want_frames == 0 {
            // 文件剩 1 字节（畸形）——按耗尽处理
            fed = pcm.len();
            continue;
        }
        let mut data: *mut u8 = std::ptr::null_mut();
        if ((*vt_render).get_buffer)(render, want_frames, &mut data) < 0 {
            return Err("获取渲染缓冲失败（设备可能已移除）".to_string());
        }
        let take = want_frames as usize * 2;
        let src = &pcm[fed..fed + take];
        std::ptr::copy_nonoverlapping(src.as_ptr(), data, take);
        ((*vt_render).release_buffer)(render, want_frames, 0);
        fed += take;
        position.store((fed / 2) as u64, Ordering::Relaxed);
        Sleep(5);
    }
}

/// IAudioClient::GetService（槽 14）转发（同 capture.rs）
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

use std::sync::Arc;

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
