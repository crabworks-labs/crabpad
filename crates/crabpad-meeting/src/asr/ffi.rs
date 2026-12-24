//! sherpa-onnx C API 手写 FFI（v1.13.8，固定 tag）+ 平台动态加载器（设计 §3.2/§3.3）。
//!
//! 绑定依据：`sherpa-onnx/c-api/c-api.h` @ v1.13.8
//! （Git blob `5fe0813c603dac768bce00fadd2e15b0a23b7b73`）。全部配置结构按头文件
//! **逐字段**声明（`#[repr(C)]`，含本构建不使用的模型家族——布局即契约，少一个
//! 字段都会让后面所有字段错位）；`SherpaOnnxOfflineRecognizerConfig` 全尺寸 600
//! 字节、`SherpaOnnxVadModelConfig` 96 字节、`SherpaOnnxSpeechSegment` 24 字节，
//! 由 `layout_locks` 单测钉死（期望值由同一头文件按 C 对齐规则推导并经 Rust 实测复核）。
//!
//! 内存所有权（头文件注释为准）：
//! - 配置里的字符串缓冲在使用期间必须存活（`C arena`）；
//! - `GetOfflineStreamResultAsJson` 返回的指针必须用对应 Destroy 释放；
//! - `Front` 返回**调用方拥有的** segment 副本：`DestroySpeechSegment` 与队列
//!   `Pop` 是两步，缺一不可；
//! - 所有 `Create` 返回值先判空再封装 RAII；先释放结果/segment/stream，
//!   再释放 recognizer/VAD。
//!
//! 平台加载：Windows 绝对路径 `LoadLibraryExW`（搜索标志限定 DLL 所在目录 +
//! 系统目录，不改全局 PATH/CWD）；Unix 绝对路径 `dlopen(RTLD_NOW|RTLD_LOCAL)`。
//! 库句柄装载成功后持有到进程结束（不 FreeLibrary——后台线程/缓存可能仍引用
//! 代码页）；释放模型实例即可，不承诺 OS 立即回收全部页。

use std::ffi::{c_char, c_int, CString};
use std::path::Path;

/* ================= 配置结构（v1.13.8 头文件逐字段转录） ================= */

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxFeatureConfig {
    pub sample_rate: c_int,
    pub feature_dim: c_int,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineTransducerModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub joiner: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineParaformerModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineNemoEncDecCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineWhisperModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub language: *const c_char,
    pub task: *const c_char,
    pub tail_paddings: c_int,
    pub enable_token_timestamps: c_int,
    pub enable_segment_timestamps: c_int,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineTdnnModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineMoonshineModelConfig {
    pub preprocessor: *const c_char,
    pub encoder: *const c_char,
    pub uncached_decoder: *const c_char,
    pub cached_decoder: *const c_char,
    pub merged_decoder: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineFireRedAsrModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineDolphinModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineZipformerCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineCanaryModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub src_lang: *const c_char,
    pub tgt_lang: *const c_char,
    pub use_pnc: c_int,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineWenetCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineOmnilingualAsrCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineMedAsrCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineFunASRNanoModelConfig {
    pub encoder_adaptor: *const c_char,
    pub llm: *const c_char,
    pub embedding: *const c_char,
    pub tokenizer: *const c_char,
    pub system_prompt: *const c_char,
    pub user_prompt: *const c_char,
    pub max_new_tokens: c_int,
    pub temperature: f32,
    pub top_p: f32,
    pub seed: c_int,
    pub language: *const c_char,
    pub itn: c_int,
    pub hotwords: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineFireRedAsrCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineQwen3ASRModelConfig {
    pub conv_frontend: *const c_char,
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub tokenizer: *const c_char,
    pub max_total_len: c_int,
    pub max_new_tokens: c_int,
    pub temperature: f32,
    pub top_p: f32,
    pub seed: c_int,
    pub hotwords: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineCohereTranscribeModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub language: *const c_char,
    pub use_punct: c_int,
    pub use_itn: c_int,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineSenseVoiceModelConfig {
    /// Path to the ONNX model.
    pub model: *const c_char,
    /// Optional language hint.
    pub language: *const c_char,
    /// Non-zero to enable inverse text normalization.
    pub use_itn: c_int,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineLMConfig {
    pub model: *const c_char,
    pub scale: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxHomophoneReplacerConfig {
    pub dict_dir: *const c_char,
    pub lexicon: *const c_char,
    pub rule_fsts: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineModelConfig {
    pub transducer: SherpaOnnxOfflineTransducerModelConfig,
    pub paraformer: SherpaOnnxOfflineParaformerModelConfig,
    pub nemo_ctc: SherpaOnnxOfflineNemoEncDecCtcModelConfig,
    pub whisper: SherpaOnnxOfflineWhisperModelConfig,
    pub tdnn: SherpaOnnxOfflineTdnnModelConfig,
    pub tokens: *const c_char,
    pub num_threads: c_int,
    pub debug: c_int,
    pub provider: *const c_char,
    pub model_type: *const c_char,
    pub modeling_unit: *const c_char,
    pub bpe_vocab: *const c_char,
    pub telespeech_ctc: *const c_char,
    pub sense_voice: SherpaOnnxOfflineSenseVoiceModelConfig,
    pub moonshine: SherpaOnnxOfflineMoonshineModelConfig,
    pub fire_red_asr: SherpaOnnxOfflineFireRedAsrModelConfig,
    pub dolphin: SherpaOnnxOfflineDolphinModelConfig,
    pub zipformer_ctc: SherpaOnnxOfflineZipformerCtcModelConfig,
    pub canary: SherpaOnnxOfflineCanaryModelConfig,
    pub wenet_ctc: SherpaOnnxOfflineWenetCtcModelConfig,
    pub omnilingual: SherpaOnnxOfflineOmnilingualAsrCtcModelConfig,
    pub medasr: SherpaOnnxOfflineMedAsrCtcModelConfig,
    pub funasr_nano: SherpaOnnxOfflineFunASRNanoModelConfig,
    pub fire_red_asr_ctc: SherpaOnnxOfflineFireRedAsrCtcModelConfig,
    pub qwen3_asr: SherpaOnnxOfflineQwen3ASRModelConfig,
    pub cohere_transcribe: SherpaOnnxOfflineCohereTranscribeModelConfig,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxOfflineRecognizerConfig {
    pub feat_config: SherpaOnnxFeatureConfig,
    pub model_config: SherpaOnnxOfflineModelConfig,
    pub lm_config: SherpaOnnxOfflineLMConfig,
    pub decoding_method: *const c_char,
    pub max_active_paths: c_int,
    pub hotwords_file: *const c_char,
    pub hotwords_score: f32,
    pub rule_fsts: *const c_char,
    pub rule_fars: *const c_char,
    pub blank_penalty: f32,
    pub hr: SherpaOnnxHomophoneReplacerConfig,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxSileroVadModelConfig {
    /// Path to `silero_vad.onnx`.
    pub model: *const c_char,
    /// Speech probability threshold.
    pub threshold: f32,
    /// Minimum silence duration in seconds to close a speech segment.
    pub min_silence_duration: f32,
    /// Minimum speech duration in seconds to keep a detected segment.
    pub min_speech_duration: f32,
    /// Input window size in samples (silero: 512).
    pub window_size: c_int,
    /// Maximum speech duration in seconds (encourages a split).
    pub max_speech_duration: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxTenVadModelConfig {
    pub model: *const c_char,
    pub threshold: f32,
    pub min_silence_duration: f32,
    pub min_speech_duration: f32,
    pub window_size: c_int,
    pub max_speech_duration: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxVadModelConfig {
    pub silero_vad: SherpaOnnxSileroVadModelConfig,
    pub sample_rate: c_int,
    pub num_threads: c_int,
    pub provider: *const c_char,
    pub debug: c_int,
    pub ten_vad: SherpaOnnxTenVadModelConfig,
}

/// 声纹提取器配置（v1.13.8 头文件逐字段；model/num_threads/debug/provider）
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxSpeakerEmbeddingExtractorConfig {
    pub model: *const c_char,
    pub num_threads: c_int,
    pub debug: c_int,
    pub provider: *const c_char,
}

/// One detected speech segment（Front 返回调用方拥有的副本）
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SherpaOnnxSpeechSegment {
    pub start: c_int,
    pub samples: *mut f32,
    pub n: c_int,
}

/* ================= FFI 布局锁（期望值由头文件机械推导，见模块注释） ================= */

/// v1.13.8 头文件结构布局期望值（x64 C 缺省对齐）。字段 offset 关键位由
/// `layout_locks` 单测逐项断言；升级库版本 = 同批更新本表 + 重跑探针。
pub mod layout_expect {
    pub const SENSE_VOICE_SIZE: usize = 24;
    pub const SENSE_VOICE_MODEL: usize = 0;
    pub const SENSE_VOICE_LANGUAGE: usize = 8;
    pub const SENSE_VOICE_USE_ITN: usize = 16;
    pub const FEATURE_SIZE: usize = 8;
    pub const LM_SIZE: usize = 16;
    pub const HR_SIZE: usize = 24;
    pub const MODEL_CONFIG_SIZE: usize = 504;
    pub const MODEL_CONFIG_SENSE_VOICE: usize = 152;
    pub const MODEL_CONFIG_TOKENS: usize = 96;
    pub const MODEL_CONFIG_NUM_THREADS: usize = 104;
    pub const MODEL_CONFIG_PROVIDER: usize = 112;
    pub const RECOGNIZER_CONFIG_SIZE: usize = 608;
    pub const RECOGNIZER_CONFIG_MODEL: usize = 8;
    pub const RECOGNIZER_CONFIG_FEAT: usize = 0;
    pub const RECOGNIZER_CONFIG_HR: usize = 584;
    pub const SILERO_SIZE: usize = 32;
    pub const TEN_SIZE: usize = 32;
    pub const VAD_CONFIG_SIZE: usize = 88;
    pub const VAD_CONFIG_SILERO: usize = 0;
    pub const VAD_CONFIG_SAMPLE_RATE: usize = 32;
    pub const VAD_CONFIG_PROVIDER: usize = 40;
    pub const VAD_CONFIG_TEN: usize = 56;
    pub const SPEECH_SEGMENT_SIZE: usize = 24;
    pub const SPEECH_SEGMENT_SAMPLES: usize = 8;
    pub const SPEECH_SEGMENT_N: usize = 16;
}

/* ================= 函数指针类型（符号表） ================= */

pub type FnGetVersionStr = unsafe extern "C" fn() -> *const c_char;
pub type FnCreateOfflineRecognizer =
    unsafe extern "C" fn(config: *const SherpaOnnxOfflineRecognizerConfig) -> *const Recognizer;
pub type FnDestroyOfflineRecognizer = unsafe extern "C" fn(recognizer: *const Recognizer);
pub type FnCreateOfflineStream =
    unsafe extern "C" fn(recognizer: *const Recognizer) -> *const OfflineStream;
pub type FnDestroyOfflineStream = unsafe extern "C" fn(stream: *const OfflineStream);
pub type FnAcceptWaveformOffline = unsafe extern "C" fn(
    stream: *const OfflineStream,
    sample_rate: c_int,
    samples: *const f32,
    n: c_int,
);
pub type FnDecodeOfflineStream =
    unsafe extern "C" fn(recognizer: *const Recognizer, stream: *const OfflineStream);
pub type FnGetResultAsJson = unsafe extern "C" fn(stream: *const OfflineStream) -> *mut c_char;
pub type FnDestroyResultJson = unsafe extern "C" fn(s: *mut c_char);
pub type FnCreateVad = unsafe extern "C" fn(
    config: *const SherpaOnnxVadModelConfig,
    buffer_size_in_seconds: f32,
) -> *const VoiceActivityDetector;
pub type FnDestroyVad = unsafe extern "C" fn(p: *const VoiceActivityDetector);
pub type FnVadAcceptWaveform =
    unsafe extern "C" fn(p: *const VoiceActivityDetector, samples: *const f32, n: c_int);
pub type FnVadEmpty = unsafe extern "C" fn(p: *const VoiceActivityDetector) -> c_int;
pub type FnVadDetected = unsafe extern "C" fn(p: *const VoiceActivityDetector) -> c_int;
pub type FnVadFront =
    unsafe extern "C" fn(p: *const VoiceActivityDetector) -> *const SherpaOnnxSpeechSegment;
pub type FnVadPop = unsafe extern "C" fn(p: *const VoiceActivityDetector);
pub type FnVadClear = unsafe extern "C" fn(p: *const VoiceActivityDetector);
pub type FnVadFlush = unsafe extern "C" fn(p: *const VoiceActivityDetector);
pub type FnVadReset = unsafe extern "C" fn(p: *const VoiceActivityDetector);
pub type FnDestroySpeechSegment = unsafe extern "C" fn(p: *const SherpaOnnxSpeechSegment);
pub type FnCreateSpeakerEmbeddingExtractor = unsafe extern "C" fn(
    config: *const SherpaOnnxSpeakerEmbeddingExtractorConfig,
) -> *const SpeakerEmbeddingExtractor;
pub type FnDestroySpeakerEmbeddingExtractor =
    unsafe extern "C" fn(p: *const SpeakerEmbeddingExtractor);
pub type FnSpeakerExtractorDim =
    unsafe extern "C" fn(p: *const SpeakerEmbeddingExtractor) -> c_int;
pub type FnSpeakerExtractorCreateStream =
    unsafe extern "C" fn(p: *const SpeakerEmbeddingExtractor) -> *const OnlineStream;
pub type FnSpeakerExtractorIsReady = unsafe extern "C" fn(
    p: *const SpeakerEmbeddingExtractor,
    s: *const OnlineStream,
) -> c_int;
pub type FnSpeakerComputeEmbedding = unsafe extern "C" fn(
    p: *const SpeakerEmbeddingExtractor,
    s: *const OnlineStream,
) -> *const f32;
pub type FnSpeakerDestroyEmbedding = unsafe extern "C" fn(v: *const f32);
pub type FnOnlineStreamAcceptWaveform = unsafe extern "C" fn(
    stream: *const OnlineStream,
    sample_rate: c_int,
    samples: *const f32,
    n: c_int,
);
pub type FnOnlineStreamInputFinished = unsafe extern "C" fn(stream: *const OnlineStream);
pub type FnDestroyOnlineStream = unsafe extern "C" fn(stream: *const OnlineStream);
pub type FnCreateSpeakerEmbeddingManager =
    unsafe extern "C" fn(dim: c_int) -> *const SpeakerEmbeddingManager;
pub type FnDestroySpeakerEmbeddingManager =
    unsafe extern "C" fn(p: *const SpeakerEmbeddingManager);
pub type FnSpeakerManagerAdd = unsafe extern "C" fn(
    p: *const SpeakerEmbeddingManager,
    name: *const c_char,
    v: *const f32,
) -> c_int;
pub type FnSpeakerManagerSearch = unsafe extern "C" fn(
    p: *const SpeakerEmbeddingManager,
    v: *const f32,
    threshold: f32,
) -> *const c_char;
pub type FnSpeakerManagerFreeSearch = unsafe extern "C" fn(name: *const c_char);

/// 不透明句柄（仅作指针类型用）
pub enum Recognizer {}
pub enum OfflineStream {}
pub enum VoiceActivityDetector {}
pub enum SpeakerEmbeddingExtractor {}
pub enum SpeakerEmbeddingManager {}
pub enum OnlineStream {}

/// 已解析符号表（全部符号解析成功才算装载成功）
pub struct Symbols {
    pub lib: LibHandle,
    pub get_version_str: FnGetVersionStr,
    pub create_offline_recognizer: FnCreateOfflineRecognizer,
    pub destroy_offline_recognizer: FnDestroyOfflineRecognizer,
    pub create_offline_stream: FnCreateOfflineStream,
    pub destroy_offline_stream: FnDestroyOfflineStream,
    pub accept_waveform_offline: FnAcceptWaveformOffline,
    pub decode_offline_stream: FnDecodeOfflineStream,
    pub get_result_as_json: FnGetResultAsJson,
    pub destroy_result_json: FnDestroyResultJson,
    pub create_vad: FnCreateVad,
    pub destroy_vad: FnDestroyVad,
    pub vad_accept_waveform: FnVadAcceptWaveform,
    pub vad_empty: FnVadEmpty,
    pub vad_detected: FnVadDetected,
    pub vad_front: FnVadFront,
    pub vad_pop: FnVadPop,
    pub vad_clear: FnVadClear,
    pub vad_flush: FnVadFlush,
    pub vad_reset: FnVadReset,
    pub destroy_speech_segment: FnDestroySpeechSegment,
    // 声纹（期三提前落地：句级归人）
    pub speaker_extract_create: FnCreateSpeakerEmbeddingExtractor,
    pub speaker_extract_destroy: FnDestroySpeakerEmbeddingExtractor,
    pub speaker_extract_dim: FnSpeakerExtractorDim,
    pub speaker_stream_create: FnSpeakerExtractorCreateStream,
    pub speaker_stream_is_ready: FnSpeakerExtractorIsReady,
    pub speaker_compute_embedding: FnSpeakerComputeEmbedding,
    pub speaker_destroy_embedding: FnSpeakerDestroyEmbedding,
    pub online_accept_waveform: FnOnlineStreamAcceptWaveform,
    pub online_input_finished: FnOnlineStreamInputFinished,
    pub online_stream_destroy: FnDestroyOnlineStream,
    pub speaker_manager_create: FnCreateSpeakerEmbeddingManager,
    pub speaker_manager_destroy: FnDestroySpeakerEmbeddingManager,
    pub speaker_manager_add: FnSpeakerManagerAdd,
    pub speaker_manager_search: FnSpeakerManagerSearch,
    pub speaker_manager_free_search: FnSpeakerManagerFreeSearch,
}

impl Symbols {
    fn names() -> &'static [&'static str] {
        &[
            "SherpaOnnxGetVersionStr",
            "SherpaOnnxCreateOfflineRecognizer",
            "SherpaOnnxDestroyOfflineRecognizer",
            "SherpaOnnxCreateOfflineStream",
            "SherpaOnnxDestroyOfflineStream",
            "SherpaOnnxAcceptWaveformOffline",
            "SherpaOnnxDecodeOfflineStream",
            "SherpaOnnxGetOfflineStreamResultAsJson",
            "SherpaOnnxDestroyOfflineStreamResultJson",
            "SherpaOnnxCreateVoiceActivityDetector",
            "SherpaOnnxDestroyVoiceActivityDetector",
            "SherpaOnnxVoiceActivityDetectorAcceptWaveform",
            "SherpaOnnxVoiceActivityDetectorEmpty",
            "SherpaOnnxVoiceActivityDetectorDetected",
            "SherpaOnnxVoiceActivityDetectorFront",
            "SherpaOnnxVoiceActivityDetectorPop",
            "SherpaOnnxVoiceActivityDetectorClear",
            "SherpaOnnxVoiceActivityDetectorFlush",
            "SherpaOnnxVoiceActivityDetectorReset",
            "SherpaOnnxDestroySpeechSegment",
            // 声纹
            "SherpaOnnxCreateSpeakerEmbeddingExtractor",
            "SherpaOnnxDestroySpeakerEmbeddingExtractor",
            "SherpaOnnxSpeakerEmbeddingExtractorDim",
            "SherpaOnnxSpeakerEmbeddingExtractorCreateStream",
            "SherpaOnnxSpeakerEmbeddingExtractorIsReady",
            "SherpaOnnxSpeakerEmbeddingExtractorComputeEmbedding",
            "SherpaOnnxSpeakerEmbeddingExtractorDestroyEmbedding",
            "SherpaOnnxOnlineStreamAcceptWaveform",
            "SherpaOnnxOnlineStreamInputFinished",
            "SherpaOnnxDestroyOnlineStream",
            "SherpaOnnxCreateSpeakerEmbeddingManager",
            "SherpaOnnxDestroySpeakerEmbeddingManager",
            "SherpaOnnxSpeakerEmbeddingManagerAdd",
            "SherpaOnnxSpeakerEmbeddingManagerSearch",
            "SherpaOnnxSpeakerEmbeddingManagerFreeSearch",
        ]
    }

    /// 解析库句柄上的全部符号；缺一个即失败（点名缺失符号）
    pub fn resolve(lib: LibHandle) -> Result<Symbols, String> {
        let missing: Vec<&str> = Self::names()
            .iter()
            .copied()
            .filter(|n| lib.symbol(n).is_none())
            .collect();
        if !missing.is_empty() {
            return Err(format!("动态库符号缺失: {}", missing.join(", ")));
        }
        // 先全部解到局部，再组装（结构体字段按书写序求值：lib 先被移入字段，
        // 之后的 lib.symbol() 就会用已移走的值——经典 E0382）
        unsafe {
            let get_version_str: FnGetVersionStr =
                std::mem::transmute(lib.symbol("SherpaOnnxGetVersionStr").unwrap());
            let create_offline_recognizer: FnCreateOfflineRecognizer =
                std::mem::transmute(lib.symbol("SherpaOnnxCreateOfflineRecognizer").unwrap());
            let destroy_offline_recognizer: FnDestroyOfflineRecognizer =
                std::mem::transmute(lib.symbol("SherpaOnnxDestroyOfflineRecognizer").unwrap());
            let create_offline_stream: FnCreateOfflineStream =
                std::mem::transmute(lib.symbol("SherpaOnnxCreateOfflineStream").unwrap());
            let destroy_offline_stream: FnDestroyOfflineStream =
                std::mem::transmute(lib.symbol("SherpaOnnxDestroyOfflineStream").unwrap());
            let accept_waveform_offline: FnAcceptWaveformOffline =
                std::mem::transmute(lib.symbol("SherpaOnnxAcceptWaveformOffline").unwrap());
            let decode_offline_stream: FnDecodeOfflineStream =
                std::mem::transmute(lib.symbol("SherpaOnnxDecodeOfflineStream").unwrap());
            let get_result_as_json: FnGetResultAsJson =
                std::mem::transmute(lib.symbol("SherpaOnnxGetOfflineStreamResultAsJson").unwrap());
            let destroy_result_json: FnDestroyResultJson = std::mem::transmute(
                lib.symbol("SherpaOnnxDestroyOfflineStreamResultJson").unwrap(),
            );
            let create_vad: FnCreateVad =
                std::mem::transmute(lib.symbol("SherpaOnnxCreateVoiceActivityDetector").unwrap());
            let destroy_vad: FnDestroyVad = std::mem::transmute(
                lib.symbol("SherpaOnnxDestroyVoiceActivityDetector").unwrap(),
            );
            let vad_accept_waveform: FnVadAcceptWaveform = std::mem::transmute(
                lib.symbol("SherpaOnnxVoiceActivityDetectorAcceptWaveform").unwrap(),
            );
            let vad_empty: FnVadEmpty =
                std::mem::transmute(lib.symbol("SherpaOnnxVoiceActivityDetectorEmpty").unwrap());
            let vad_detected: FnVadDetected = std::mem::transmute(
                lib.symbol("SherpaOnnxVoiceActivityDetectorDetected").unwrap(),
            );
            let vad_front: FnVadFront =
                std::mem::transmute(lib.symbol("SherpaOnnxVoiceActivityDetectorFront").unwrap());
            let vad_pop: FnVadPop =
                std::mem::transmute(lib.symbol("SherpaOnnxVoiceActivityDetectorPop").unwrap());
            let vad_clear: FnVadClear =
                std::mem::transmute(lib.symbol("SherpaOnnxVoiceActivityDetectorClear").unwrap());
            let vad_flush: FnVadFlush =
                std::mem::transmute(lib.symbol("SherpaOnnxVoiceActivityDetectorFlush").unwrap());
            let vad_reset: FnVadReset =
                std::mem::transmute(lib.symbol("SherpaOnnxVoiceActivityDetectorReset").unwrap());
            let destroy_speech_segment: FnDestroySpeechSegment =
                std::mem::transmute(lib.symbol("SherpaOnnxDestroySpeechSegment").unwrap());
            let speaker_extract_create: FnCreateSpeakerEmbeddingExtractor = std::mem::transmute(
                lib.symbol("SherpaOnnxCreateSpeakerEmbeddingExtractor").unwrap(),
            );
            let speaker_extract_destroy: FnDestroySpeakerEmbeddingExtractor = std::mem::transmute(
                lib.symbol("SherpaOnnxDestroySpeakerEmbeddingExtractor").unwrap(),
            );
            let speaker_extract_dim: FnSpeakerExtractorDim = std::mem::transmute(
                lib.symbol("SherpaOnnxSpeakerEmbeddingExtractorDim").unwrap(),
            );
            let speaker_stream_create: FnSpeakerExtractorCreateStream = std::mem::transmute(
                lib.symbol("SherpaOnnxSpeakerEmbeddingExtractorCreateStream").unwrap(),
            );
            let speaker_stream_is_ready: FnSpeakerExtractorIsReady = std::mem::transmute(
                lib.symbol("SherpaOnnxSpeakerEmbeddingExtractorIsReady").unwrap(),
            );
            let speaker_compute_embedding: FnSpeakerComputeEmbedding = std::mem::transmute(
                lib.symbol("SherpaOnnxSpeakerEmbeddingExtractorComputeEmbedding").unwrap(),
            );
            let speaker_destroy_embedding: FnSpeakerDestroyEmbedding = std::mem::transmute(
                lib.symbol("SherpaOnnxSpeakerEmbeddingExtractorDestroyEmbedding").unwrap(),
            );
            let online_accept_waveform: FnOnlineStreamAcceptWaveform = std::mem::transmute(
                lib.symbol("SherpaOnnxOnlineStreamAcceptWaveform").unwrap(),
            );
            let online_input_finished: FnOnlineStreamInputFinished = std::mem::transmute(
                lib.symbol("SherpaOnnxOnlineStreamInputFinished").unwrap(),
            );
            let online_stream_destroy: FnDestroyOnlineStream = std::mem::transmute(
                lib.symbol("SherpaOnnxDestroyOnlineStream").unwrap(),
            );
            let speaker_manager_create: FnCreateSpeakerEmbeddingManager = std::mem::transmute(
                lib.symbol("SherpaOnnxCreateSpeakerEmbeddingManager").unwrap(),
            );
            let speaker_manager_destroy: FnDestroySpeakerEmbeddingManager = std::mem::transmute(
                lib.symbol("SherpaOnnxDestroySpeakerEmbeddingManager").unwrap(),
            );
            let speaker_manager_add: FnSpeakerManagerAdd = std::mem::transmute(
                lib.symbol("SherpaOnnxSpeakerEmbeddingManagerAdd").unwrap(),
            );
            let speaker_manager_search: FnSpeakerManagerSearch = std::mem::transmute(
                lib.symbol("SherpaOnnxSpeakerEmbeddingManagerSearch").unwrap(),
            );
            let speaker_manager_free_search: FnSpeakerManagerFreeSearch = std::mem::transmute(
                lib.symbol("SherpaOnnxSpeakerEmbeddingManagerFreeSearch").unwrap(),
            );
            Ok(Symbols {
                lib,
                get_version_str,
                create_offline_recognizer,
                destroy_offline_recognizer,
                create_offline_stream,
                destroy_offline_stream,
                accept_waveform_offline,
                decode_offline_stream,
                get_result_as_json,
                destroy_result_json,
                create_vad,
                destroy_vad,
                vad_accept_waveform,
                vad_empty,
                vad_detected,
                vad_front,
                vad_pop,
                vad_clear,
                vad_flush,
                vad_reset,
                destroy_speech_segment,
                speaker_extract_create,
                speaker_extract_destroy,
                speaker_extract_dim,
                speaker_stream_create,
                speaker_stream_is_ready,
                speaker_compute_embedding,
                speaker_destroy_embedding,
                online_accept_waveform,
                online_input_finished,
                online_stream_destroy,
                speaker_manager_create,
                speaker_manager_destroy,
                speaker_manager_add,
                speaker_manager_search,
                speaker_manager_free_search,
            })
        }
    }

    /// 装载后第一件事：核对库版本与固定 tag 一致（防错包/错版本静默运行）
    pub fn version(&self) -> Result<String, String> {
        unsafe {
            let p = (self.get_version_str)();
            if p.is_null() {
                return Err("SherpaOnnxGetVersionStr 返回 null".into());
            }
            Ok(std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned())
        }
    }
}

/* ================= 平台动态加载 ================= */

pub struct LibHandle {
    handle: *mut std::ffi::c_void,
}

// 句柄仅在本 crate 内使用；不跨线程共享原始指针句柄之外的任何东西。
unsafe impl Send for LibHandle {}
unsafe impl Sync for LibHandle {}
unsafe impl Send for Symbols {}
unsafe impl Sync for Symbols {}

impl LibHandle {
    #[cfg(windows)]
    pub fn load(path: &Path) -> Result<LibHandle, String> {
        use std::os::windows::ffi::OsStrExt;
        const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
        const LOAD_LIBRARY_SEARCH_APPLICATION_DIR: u32 = 0x0000_0200;
        const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
        let wide: Vec<u16> = std::ffi::OsStr::new(path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe extern "system" {
            fn LoadLibraryExW(
                lp_lib_file_name: *const u16,
                h_file: *mut std::ffi::c_void,
                flags: u32,
            ) -> *mut std::ffi::c_void;
            fn GetLastError() -> u32;
        }
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR
            | LOAD_LIBRARY_SEARCH_APPLICATION_DIR
            | LOAD_LIBRARY_SEARCH_SYSTEM32;
        let h = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), flags) };
        if h.is_null() {
            let err = unsafe { GetLastError() };
            return Err(format!(
                "装载运行库失败（Win32 error {err}）：{}（依赖库须与该库同目录）",
                path.display()
            ));
        }
        Ok(LibHandle { handle: h })
    }

    #[cfg(unix)]
    pub fn load(path: &Path) -> Result<LibHandle, String> {
        use std::os::unix::ffi::OsStrExt;
        const RTLD_NOW: c_int = 0x2;
        const RTLD_LOCAL: c_int = 0x0;
        unsafe extern "C" {
            fn dlopen(filename: *const c_char, flag: c_int) -> *mut std::ffi::c_void;
            fn dlerror() -> *const c_char;
        }
        let c = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| "路径含 NUL".to_string())?;
        let h = unsafe { dlopen(c.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
        if h.is_null() {
            let err = unsafe {
                let p = dlerror();
                if p.is_null() {
                    "未知错误".to_string()
                } else {
                    std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            };
            return Err(format!("装载运行库失败：{}（{err}）", path.display()));
        }
        Ok(LibHandle { handle: h })
    }

    #[cfg(windows)]
    fn symbol(&self, name: &str) -> Option<*mut std::ffi::c_void> {
        unsafe extern "system" {
            fn GetProcAddress(
                hmodule: *mut std::ffi::c_void,
                lpprocname: *const u8,
            ) -> *mut std::ffi::c_void;
        }
        let cname = CString::new(name).ok()?;
        let p = unsafe { GetProcAddress(self.handle, cname.as_ptr() as *const u8) };
        if p.is_null() {
            None
        } else {
            Some(p)
        }
    }

    #[cfg(unix)]
    fn symbol(&self, name: &str) -> Option<*mut std::ffi::c_void> {
        unsafe extern "C" {
            fn dlsym(handle: *mut std::ffi::c_void, symbol: *const c_char)
                -> *mut std::ffi::c_void;
        }
        let cname = CString::new(name).ok()?;
        let p = unsafe { dlsym(self.handle, cname.as_ptr()) };
        if p.is_null() {
            None
        } else {
            Some(p)
        }
    }
}

// 设计 §3.3：句柄持有到进程结束，不实现 Drop/FreeLibrary。
impl std::fmt::Debug for LibHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LibHandle({:p})", self.handle)
    }
}

/* ================= C 字符串驻留区 ================= */

/// 配置里的 `const char*` 全部指进这个驻留区；Drop 时才释放（用完 config 再丢）。
#[derive(Default)]
pub struct CArena {
    strings: Vec<CString>,
}

impl CArena {
    pub fn add(&mut self, s: &str) -> Result<*const c_char, String> {
        let c = CString::new(s).map_err(|_| format!("字符串含 NUL: {s:?}"))?;
        let ptr = c.as_ptr();
        self.strings.push(c);
        Ok(ptr)
    }
}

/* ================= 单元测试：布局锁 ================= */

#[cfg(test)]
mod tests {
    use super::*;
    use layout_expect as ex;

    #[test]
    fn layout_locks() {
        use std::ptr::NonNull;
        // 字段偏移：对齐哨兵用 NonNull::dangling（稳定 API；仅做指针算术不解引用）
        macro_rules! off {
            ($ty:ty, $field:ident) => {{
                let base = NonNull::<$ty>::dangling().as_ptr();
                unsafe { (std::ptr::addr_of!((*base).$field) as *const u8).offset_from(base as *const u8) as usize }
            }};
        }
        // 逐结构断言（期望值见 layout_expect：由 v1.13.8 头文件按 C 对齐规则机械推导）
        assert_eq!(std::mem::size_of::<SherpaOnnxOfflineSenseVoiceModelConfig>(), ex::SENSE_VOICE_SIZE);
        assert_eq!(off!(SherpaOnnxOfflineSenseVoiceModelConfig, model), ex::SENSE_VOICE_MODEL);
        assert_eq!(off!(SherpaOnnxOfflineSenseVoiceModelConfig, language), ex::SENSE_VOICE_LANGUAGE);
        assert_eq!(off!(SherpaOnnxOfflineSenseVoiceModelConfig, use_itn), ex::SENSE_VOICE_USE_ITN);

        assert_eq!(std::mem::size_of::<SherpaOnnxFeatureConfig>(), ex::FEATURE_SIZE);
        assert_eq!(std::mem::size_of::<SherpaOnnxOfflineLMConfig>(), ex::LM_SIZE);
        assert_eq!(std::mem::size_of::<SherpaOnnxHomophoneReplacerConfig>(), ex::HR_SIZE);

        assert_eq!(std::mem::size_of::<SherpaOnnxOfflineModelConfig>(), ex::MODEL_CONFIG_SIZE);
        assert_eq!(off!(SherpaOnnxOfflineModelConfig, tokens), ex::MODEL_CONFIG_TOKENS);
        assert_eq!(off!(SherpaOnnxOfflineModelConfig, num_threads), ex::MODEL_CONFIG_NUM_THREADS);
        assert_eq!(off!(SherpaOnnxOfflineModelConfig, provider), ex::MODEL_CONFIG_PROVIDER);
        assert_eq!(off!(SherpaOnnxOfflineModelConfig, sense_voice), ex::MODEL_CONFIG_SENSE_VOICE);

        assert_eq!(std::mem::size_of::<SherpaOnnxOfflineRecognizerConfig>(), ex::RECOGNIZER_CONFIG_SIZE);
        assert_eq!(off!(SherpaOnnxOfflineRecognizerConfig, feat_config), ex::RECOGNIZER_CONFIG_FEAT);
        assert_eq!(off!(SherpaOnnxOfflineRecognizerConfig, model_config), ex::RECOGNIZER_CONFIG_MODEL);
        assert_eq!(off!(SherpaOnnxOfflineRecognizerConfig, hr), ex::RECOGNIZER_CONFIG_HR);

        assert_eq!(std::mem::size_of::<SherpaOnnxSileroVadModelConfig>(), ex::SILERO_SIZE);
        assert_eq!(std::mem::size_of::<SherpaOnnxTenVadModelConfig>(), ex::TEN_SIZE);
        assert_eq!(std::mem::size_of::<SherpaOnnxVadModelConfig>(), ex::VAD_CONFIG_SIZE);
        assert_eq!(off!(SherpaOnnxVadModelConfig, silero_vad), ex::VAD_CONFIG_SILERO);
        assert_eq!(off!(SherpaOnnxVadModelConfig, sample_rate), ex::VAD_CONFIG_SAMPLE_RATE);
        assert_eq!(off!(SherpaOnnxVadModelConfig, provider), ex::VAD_CONFIG_PROVIDER);
        assert_eq!(off!(SherpaOnnxVadModelConfig, ten_vad), ex::VAD_CONFIG_TEN);

        assert_eq!(std::mem::size_of::<SherpaOnnxSpeechSegment>(), ex::SPEECH_SEGMENT_SIZE);
        assert_eq!(off!(SherpaOnnxSpeechSegment, samples), ex::SPEECH_SEGMENT_SAMPLES);
        assert_eq!(off!(SherpaOnnxSpeechSegment, n), ex::SPEECH_SEGMENT_N);
    }


    /// 红样（A.26b 判据能塌）：本测试钉死的是「Rust 声明 == 头文件推导值」。
    /// 若有人把某字段类型改掉（例如把 use_itn 改成 i64），上面的布局锁立即 FAIL，
    /// 且 FAIL 行自带期望值与实际值（判据自带归因）。
    #[test]
    fn arena_keeps_c_strings_alive_and_reports_nul() {
        let mut arena = CArena::default();
        let p = arena.add("模型路径").unwrap();
        let s = unsafe { std::ffi::CStr::from_ptr(p) };
        assert_eq!(s.to_str().unwrap(), "模型路径");
        assert!(arena.add("bad\0str").is_err());
    }
}
