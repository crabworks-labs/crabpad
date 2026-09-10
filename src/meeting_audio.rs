//! 会议录音采集线程（P7-M2，设计规格 §3.1）：WASAPI 共享模式 16kHz/16bit/单声道。
//! windows-sys 0.60 不含 WASAPI 接口（已核实）——按 webhost/com.rs 手写 FFI 模式
//! 声明 vtable；IID/CLSID/槽位为 Windows ABI 常量（权威：Windows SDK 头文件
//! mmdeviceapi.h / audioclient.h，系 OS 级稳定接口，与 assets/webhost/HostApi.h 无关）。
//!
//! 架构：本模块只做「麦克风 → 16k/16bit/mono PCM 流 + 暂停/恢复/停止命令」，
//! 切片与 ASR 在 main.rs 管线（meeting.rs 纯函数）。设备丢失/初始化失败经
//! CaptureEvent::DeviceLost 上报（设计 §7：状态机进 paused，事件提示，手动继续）。

use std::ffi::c_void;
use std::sync::mpsc::{Receiver, Sender};

use windows_sys::Win32::Media::Audio::WAVEFORMATEX;
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows_sys::Win32::System::Threading::Sleep;

/* ---------- COM 常量（Windows ABI，mmdeviceapi.h / audioclient.h） ---------- */

type HRESULT = i32;
const S_OK: HRESULT = 0;
const S_FALSE: HRESULT = 1;

const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> windows_sys::core::GUID {
    windows_sys::core::GUID { data1: d1, data2: d2, data3: d3, data4: d4 }
}

const CLSID_MMDEVICE_ENUMERATOR: windows_sys::core::GUID =
    guid(0xBCDE0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E]);
const IID_IMMDEVICE_ENUMERATOR: windows_sys::core::GUID =
    guid(0xA95664D2, 0x9614, 0x4F35, [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6]);
const IID_IAUDIO_CLIENT: windows_sys::core::GUID =
    guid(0x1CB9AD4C, 0xDBFA, 0x4C32, [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2]);
const IID_IAUDIO_CAPTURE_CLIENT: windows_sys::core::GUID =
    guid(0xC8ADBD64, 0xE71E, 0x48A0, [0xA4, 0xDE, 0x18, 0x5C, 0x39, 0x5C, 0xD3, 0x17]);

/// AUDCLNT_SHAREMODE_SHARED
const SHARE_MODE_SHARED: u32 = 0;
/// AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM：共享模式接受任意格式（系统引擎自动转换）
const STREAM_FLAG_AUTO_CONVERT: u32 = 0x8000_0000;
/// AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY：重采样用默认质量
const STREAM_FLAG_SRC_DEFAULT: u32 = 0x0800_0000;
/// AUDCLNT_BUFFERFLAGS_SILENT：本包静音（数据未定义，按 0 计）
const BUFFER_FLAG_SILENT: u32 = 0x2;
/// EDataFlow::eCapture
const DATA_FLOW_CAPTURE: u32 = 1;
/// ERole::eCommunications（会议默认设备）与 eConsole 兜底
const ROLE_COMMUNICATIONS: u32 = 2;
const ROLE_CONSOLE: u32 = 0;
/// 采集缓冲 200ms（hns，100ns 单位）
const BUFFER_HNS: i64 = 2_000_000;

/* ---------- vtable 声明（槽位序 = 头文件方法序；IUnknown 占 0-2） ---------- */

/// IMMDeviceEnumerator：[3] EnumAudioEndpoints [4] GetDefaultAudioEndpoint
#[repr(C)]
struct ImmDeviceEnumeratorVtbl {
    _qi: usize,
    _add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    _enum_audio_endpoints: usize,
    get_default_audio_endpoint:
        unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> HRESULT,
}
/// IMMDevice：[3] Activate
#[repr(C)]
struct ImmDeviceVtbl {
    _qi: usize,
    _add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    activate: unsafe extern "system" fn(
        *mut c_void, *const windows_sys::core::GUID, u32, *mut c_void, *mut *mut c_void,
    ) -> HRESULT,
}
/// IAudioClient：[3] Initialize [4] GetBufferSize [5] GetStreamLatency [6] GetCurrentPadding
/// [7] IsFormatSupported [8] GetMixFormat [9] GetDevicePeriod [10] Start [11] Stop
/// [14] GetService（独立转发声明，见 audio_client_call_slot14）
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

/// COM 对象首字段即 vtable 指针（webhost/com.rs 同款读取）
#[inline]
unsafe fn vtbl<T>(obj: *mut c_void) -> *const T {
    *(obj as *const *const T)
}

/* ---------- 对外接口 ---------- */

pub(crate) enum CaptureEvent {
    /// 16k/16bit/mono 采样批次（meeting::SAMPLE_RATE）
    Pcm(Vec<i16>),
    /// 设备丢失/初始化失败（消息可直显；设计 §7 → 会议转 paused，手动继续）
    DeviceLost(String),
    /// 采集线程退出（stop 或异常终止后必发一次）
    Ended,
}

enum CaptureCmd {
    Pause,
    Resume,
    Stop,
}

/// 采集句柄：命令通道 + 线程 Join；不隐式停止（stop 显式收尾）
pub(crate) struct CaptureHandle {
    cmd_tx: Sender<CaptureCmd>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl CaptureHandle {
    pub(crate) fn pause(&self) {
        let _ = self.cmd_tx.send(CaptureCmd::Pause);
    }
    pub(crate) fn resume(&self) {
        let _ = self.cmd_tx.send(CaptureCmd::Resume);
    }
    /// 停止采集并等线程收尾（停止前余量以 Pcm 批次发出，先于本函数返回到达管线）
    pub(crate) fn stop(mut self) {
        let _ = self.cmd_tx.send(CaptureCmd::Stop);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

/// 启动采集线程（事件推管线；setup 失败/设备丢失走 DeviceLost 事件，不 panic）
pub(crate) fn start_capture(events: Sender<CaptureEvent>) -> Result<CaptureHandle, String> {
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
    let join = std::thread::Builder::new()
        .name("meeting-capture".into())
        .spawn(move || unsafe { capture_thread(events, cmd_rx) })
        .map_err(|e| format!("启动采集线程失败: {e}"))?;
    Ok(CaptureHandle { cmd_tx, join: Some(join) })
}

unsafe fn capture_thread(events: Sender<CaptureEvent>, cmds: Receiver<CaptureCmd>) {
    // 每线程独立 COM 初始化（WASAPI 客户端要求；STA 足够）
    let cohr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
    if cohr != S_OK && cohr != S_FALSE {
        let _ = events.send(CaptureEvent::DeviceLost(format!("COM 初始化失败: 0x{cohr:08X}")));
        return;
    }
    if let Err(e) = run_capture(&events, &cmds) {
        let _ = events.send(CaptureEvent::DeviceLost(e));
    }
    let _ = events.send(CaptureEvent::Ended);
    CoUninitialize();
}

/// 装配 WASAPI 链路（枚举器→设备→客户端→采集客户端）并进入泵循环；
/// 出口统一 Release（先内后外）
unsafe fn run_capture(
    events: &Sender<CaptureEvent>,
    cmds: &Receiver<CaptureCmd>,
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
        nSamplesPerSec: crate::meeting::SAMPLE_RATE,
        nAvgBytesPerSec: crate::meeting::SAMPLE_RATE * 2,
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
    let outcome = pump_loop(events, cmds, vt_client, client, vt_cap, capture);

    ((*vt_client).stop)(client);
    ((*vt_cap).release)(capture);
    ((*vt_client).release)(client);
    ((*vt_dev).release)(device);
    ((*vt_enum).release)(enumerator);
    outcome
}

/// 泵循环：命令轮询 + 包排空 + 批量推 PCM。采集 API 任一负 HRESULT = 设备丢失 → Err
unsafe fn pump_loop(
    events: &Sender<CaptureEvent>,
    cmds: &Receiver<CaptureCmd>,
    vt_client: *const AudioClientVtbl,
    client: *mut c_void,
    vt_cap: *const AudioCaptureClientVtbl,
    capture: *mut c_void,
) -> Result<(), String> {
    let mut paused = false;
    let mut batch: Vec<i16> = Vec::with_capacity(8_000);
    loop {
        match cmds.try_recv() {
            Ok(CaptureCmd::Pause) => {
                ((*vt_client).stop)(client);
                paused = true;
            }
            Ok(CaptureCmd::Resume) => {
                ((*vt_client).start)(client);
                paused = false;
            }
            Ok(CaptureCmd::Stop) | Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        if paused {
            Sleep(30);
            continue;
        }
        // 排空当前可读包（每次 GetNextPacketSize>0 即有包）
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
                    batch.extend(std::iter::repeat(0i16).take(frames as usize));
                } else {
                    let bytes = std::slice::from_raw_parts(data, frames as usize * 2);
                    for ch in bytes.chunks_exact(2) {
                        batch.push(i16::from_le_bytes([ch[0], ch[1]]));
                    }
                }
                ((*vt_cap).release_buffer)(capture, frames);
            }
        }
        // ~125ms 一批（2000 样本），控制通道消息粒度
        if batch.len() >= 2_000 {
            if events.send(CaptureEvent::Pcm(std::mem::take(&mut batch))).is_err() {
                return Err("管线已关闭".to_string());
            }
        }
        Sleep(20);
    }
    // 停止：把不足一批的余量发出（短录音也有切片机会）
    if !batch.is_empty() {
        let _ = events.send(CaptureEvent::Pcm(batch));
    }
    Ok(())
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
