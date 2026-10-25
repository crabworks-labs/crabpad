//! ASR worker（单线程）：懒装载 / 导入事务 / 转写调度 / 取消 / 闲置释放（设计 §3.4、§4.1、§4.2）。
//!
//! 线程纪律：本线程独占引擎实例与全部原始句柄；取消只在片/段边界检查——
//! **正在执行的单次 C 调用返回后才能释放句柄**（不 TerminateThread、不提前
//! Destroy、不卸载忙库，设计 §3.5）。产出经 `emit`（appshell::post_to_ui）
//! 同序投递 UI 线程；本模块不写 meeting.json（只读）——会话权威写权在 UI 线程。

use super::assets::{self, ValidatedAssets};
use super::ffi::{Symbols, CArena};
use super::{seg_msg, state_msg, AsrJobMeta, AudioSource, Request, StatusShared};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// worker 空闲多少秒后释放模型实例（设计 §3.4：转写间隙复用，编辑器常态不占内存）
const IDLE_RELEASE_SECS: u64 = 60;
/// VAD 单窗口样本数（silero 惯例 512）
const VAD_WINDOW: usize = 512;
/// VAD 环形缓冲容量（秒；须 ≥ 2×15s 切片）
const VAD_BUFFER_SECS: f32 = 30.0;
/// 暂存目录名（会话目录内）
pub const STAGING_DIR: &str = ".asr-staging";

/* ---------- 引擎实例 ---------- */

pub(crate) struct Engine {
    pub(crate) sym: Symbols,
    pub(crate) recognizer: *const super::ffi::Recognizer,
    pub(crate) vad: *const super::ffi::VoiceActivityDetector,
    pub(crate) package_id: String,
    use_itn: bool,
    language: String,
    /// 声纹栈（可选：提取器 + 说话人管理器；缺失 ⇒ 段落无说话人标签）
    speaker: Option<SpeakerStack>,
}

/// 声纹组件（句级归人：CAM++ 嵌入 + Rust 质心最近邻，余弦阈值 0.55）。
/// 质心 = 同说话人历史嵌入的运行均值——短句噪声被平均掉，越说越准
/// （v1 用 C Manager 只存首条嵌入，短句把同一人拆成 2/3 号，2026-10-24 修）。
struct SpeakerStack {
    extractor: *const super::ffi::SpeakerEmbeddingExtractor,
    dim: i32,
    centroids: Vec<SpeakerCentroid>,
}

struct SpeakerCentroid {
    name: String,
    centroid: Vec<f32>,
    count: u32,
}

// 句柄仅在本 worker 线程创建/使用/销毁；Engine 随 worker 单线程移动。
unsafe impl Send for Engine {}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Engine(package={})", self.package_id)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // 释放序（设计 §3.2）：声纹栈 → VAD → recognizer；句柄非空才释放
        unsafe {
            if let Some(sp) = self.speaker.take() {
                (self.sym.speaker_extract_destroy)(sp.extractor);
            }
            if !self.vad.is_null() {
                (self.sym.destroy_vad)(self.vad);
                self.vad = std::ptr::null();
            }
            if !self.recognizer.is_null() {
                (self.sym.destroy_offline_recognizer)(self.recognizer);
                self.recognizer = std::ptr::null();
            }
        }
    }
}

fn infer_threads() -> i32 {
    std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 2) as i32)
        .unwrap_or(1)
}

fn load_engine(package_id: &str, use_itn: bool, language: &str) -> Result<Engine, String> {
    let root = assets::resolve_root()?;
    load_engine_at(&root, package_id, use_itn, language)
}

/// 指定资产根装载（smoke 探针注入 --asr-root 用；产品路径走 `load_engine`）
pub(crate) fn load_engine_at(
    root: &Path,
    package_id: &str,
    use_itn: bool,
    language: &str,
) -> Result<Engine, String> {
    let v: ValidatedAssets = assets::validate_for_load(root, package_id)?;
    let lib_path = assets::c_api_lib_path(&root);
    let lib = super::ffi::LibHandle::load(&lib_path)?;
    let sym = Symbols::resolve(lib)?;
    let ver = sym.version()?;
    if ver != assets::SHERPA_VERSION {
        return Err(format!(
            "运行库版本不符（装载 {ver}，随包契约 v{}）——绑定与布局按固定 tag 对账",
            assets::SHERPA_VERSION
        ));
    }
    let model_path = v.package_dir.join(&v.package.model);
    let tokens_path = v.package_dir.join(&v.package.tokens);
    let vad_model_path = v.vad_dir.join(&v.vad.model);
    for p in [&model_path, &tokens_path, &vad_model_path] {
        if !p.is_file() {
            return Err(format!("模型文件缺失：{}", p.display()));
        }
    }
    let mut arena = CArena::default();
    let mut c = |s: &str| arena.add(s);
    let empty = "";
    // 识别器配置（v1.13.8 全结构；未用家族全空串占位——布局即契约）
    let cfg = super::ffi::SherpaOnnxOfflineRecognizerConfig {
        feat_config: super::ffi::SherpaOnnxFeatureConfig {
            sample_rate: super::wav::SAMPLE_RATE as i32,
            feature_dim: 80,
        },
        model_config: super::ffi::SherpaOnnxOfflineModelConfig {
            transducer: super::ffi::SherpaOnnxOfflineTransducerModelConfig {
                encoder: c(empty)?,
                decoder: c(empty)?,
                joiner: c(empty)?,
            },
            paraformer: super::ffi::SherpaOnnxOfflineParaformerModelConfig { model: c(empty)? },
            nemo_ctc: super::ffi::SherpaOnnxOfflineNemoEncDecCtcModelConfig { model: c(empty)? },
            whisper: super::ffi::SherpaOnnxOfflineWhisperModelConfig {
                encoder: c(empty)?,
                decoder: c(empty)?,
                language: c(empty)?,
                task: c(empty)?,
                tail_paddings: 0,
                enable_token_timestamps: 0,
                enable_segment_timestamps: 0,
            },
            tdnn: super::ffi::SherpaOnnxOfflineTdnnModelConfig { model: c(empty)? },
            tokens: c(&tokens_path.to_string_lossy())?,
            num_threads: infer_threads(),
            debug: 0,
            provider: c("cpu")?,
            model_type: c(empty)?,
            modeling_unit: c(empty)?,
            bpe_vocab: c(empty)?,
            telespeech_ctc: c(empty)?,
            sense_voice: super::ffi::SherpaOnnxOfflineSenseVoiceModelConfig {
                model: c(&model_path.to_string_lossy())?,
                language: c(if language.is_empty() { "auto" } else { language })?,
                use_itn: if use_itn { 1 } else { 0 },
            },
            moonshine: super::ffi::SherpaOnnxOfflineMoonshineModelConfig {
                preprocessor: c(empty)?,
                encoder: c(empty)?,
                uncached_decoder: c(empty)?,
                cached_decoder: c(empty)?,
                merged_decoder: c(empty)?,
            },
            fire_red_asr: super::ffi::SherpaOnnxOfflineFireRedAsrModelConfig {
                encoder: c(empty)?,
                decoder: c(empty)?,
            },
            dolphin: super::ffi::SherpaOnnxOfflineDolphinModelConfig { model: c(empty)? },
            zipformer_ctc: super::ffi::SherpaOnnxOfflineZipformerCtcModelConfig { model: c(empty)? },
            canary: super::ffi::SherpaOnnxOfflineCanaryModelConfig {
                encoder: c(empty)?,
                decoder: c(empty)?,
                src_lang: c(empty)?,
                tgt_lang: c(empty)?,
                use_pnc: 0,
            },
            wenet_ctc: super::ffi::SherpaOnnxOfflineWenetCtcModelConfig { model: c(empty)? },
            omnilingual: super::ffi::SherpaOnnxOfflineOmnilingualAsrCtcModelConfig {
                model: c(empty)?,
            },
            medasr: super::ffi::SherpaOnnxOfflineMedAsrCtcModelConfig { model: c(empty)? },
            funasr_nano: super::ffi::SherpaOnnxOfflineFunASRNanoModelConfig {
                encoder_adaptor: c(empty)?,
                llm: c(empty)?,
                embedding: c(empty)?,
                tokenizer: c(empty)?,
                system_prompt: c(empty)?,
                user_prompt: c(empty)?,
                max_new_tokens: 0,
                temperature: 0.0,
                top_p: 0.0,
                seed: 0,
                language: c(empty)?,
                itn: 0,
                hotwords: c(empty)?,
            },
            fire_red_asr_ctc: super::ffi::SherpaOnnxOfflineFireRedAsrCtcModelConfig {
                model: c(empty)?,
            },
            qwen3_asr: super::ffi::SherpaOnnxOfflineQwen3ASRModelConfig {
                conv_frontend: c(empty)?,
                encoder: c(empty)?,
                decoder: c(empty)?,
                tokenizer: c(empty)?,
                max_total_len: 0,
                max_new_tokens: 0,
                temperature: 0.0,
                top_p: 0.0,
                seed: 0,
                hotwords: c(empty)?,
            },
            cohere_transcribe: super::ffi::SherpaOnnxOfflineCohereTranscribeModelConfig {
                encoder: c(empty)?,
                decoder: c(empty)?,
                language: c(empty)?,
                use_punct: 0,
                use_itn: 0,
            },
        },
        lm_config: super::ffi::SherpaOnnxOfflineLMConfig { model: c(empty)?, scale: 0.0 },
        decoding_method: c("greedy_search")?,
        max_active_paths: 4,
        hotwords_file: c(empty)?,
        hotwords_score: 0.0,
        rule_fsts: c(empty)?,
        rule_fars: c(empty)?,
        blank_penalty: 0.0,
        hr: super::ffi::SherpaOnnxHomophoneReplacerConfig {
            dict_dir: c(empty)?,
            lexicon: c(empty)?,
            rule_fsts: c(empty)?,
        },
    };
    let recognizer = unsafe { (sym.create_offline_recognizer)(&cfg) };
    if recognizer.is_null() {
        return Err("识别器创建失败（模型/词表不可读或运行库与模型不兼容）".into());
    }
    let vad_cfg = super::ffi::SherpaOnnxVadModelConfig {
        silero_vad: super::ffi::SherpaOnnxSileroVadModelConfig {
            model: c(&vad_model_path.to_string_lossy())?,
            threshold: 0.5,
            min_silence_duration: 0.4,
            min_speech_duration: 0.2,
            window_size: VAD_WINDOW as i32,
            // 只是促使切分的配置；硬边界由宿主 15s 窗口保障（设计 §4.1）
            max_speech_duration: 14.0,
        },
        sample_rate: super::wav::SAMPLE_RATE as i32,
        num_threads: 1,
        provider: c("cpu")?,
        debug: 0,
        ten_vad: super::ffi::SherpaOnnxTenVadModelConfig {
            model: c(empty)?,
            threshold: 0.0,
            min_silence_duration: 0.0,
            min_speech_duration: 0.0,
            window_size: 0,
            max_speech_duration: 0.0,
        },
    };
    let vad = unsafe { (sym.create_vad)(&vad_cfg, VAD_BUFFER_SECS) };
    if vad.is_null() {
        unsafe { (sym.destroy_offline_recognizer)(recognizer) };
        return Err("VAD 创建失败（silero 模型不可读）".into());
    }
    // 声纹栈（可选组件）：包缺失/创建失败 ⇒ None，转写照常（段落无说话人标签）
    let speaker = load_speaker(&root, &sym);
    Ok(Engine { sym, recognizer, vad, package_id: package_id.to_string(), use_itn, language: language.to_string(), speaker })
}

/// 声纹栈装载（campplus 包在场才启用；任何失败静默降级为无标签——可选项不挡主链路）
fn load_speaker(
    root: &Path,
    sym: &Symbols,
) -> Option<SpeakerStack> {
    let dir = assets::speaker_dir(root);
    let pkg = assets::validate_package(&dir, "speaker").ok()?;
    let model = dir.join(&pkg.model);
    if !model.is_file() {
        return None;
    }
    unsafe {
        let mut arena = CArena::default();
        let cfg = super::ffi::SherpaOnnxSpeakerEmbeddingExtractorConfig {
            model: arena.add(&model.to_string_lossy()).ok()?,
            num_threads: 1,
            debug: 0,
            provider: arena.add("cpu").ok()?,
        };
        let extractor = (sym.speaker_extract_create)(&cfg);
        if extractor.is_null() {
            return None;
        }
        let dim = (sym.speaker_extract_dim)(extractor);
        if dim <= 0 {
            (sym.speaker_extract_destroy)(extractor);
            return None;
        }
        Some(SpeakerStack { extractor, dim, centroids: Vec::new() })
    }
}

impl Engine {
    pub(crate) fn matches(&self, package_id: &str, use_itn: bool, language: &str) -> bool {
        self.package_id == package_id && self.use_itn == use_itn && self.language == language
    }

    /// 一个 15s 切片 → VAD 语音段（start 为切片内相对样本位置）
    pub(crate) fn vad_segments(
        &self,
        samples: &[f32],
        cancel: &AtomicBool,
    ) -> Result<Vec<(u64, Vec<f32>)>, String> {
        let sym = &self.sym;
        let vad = self.vad;
        unsafe {
            (sym.vad_clear)(vad);
        }
        let mut fed = 0usize;
        while fed < samples.len() {
            let n = VAD_WINDOW.min(samples.len() - fed);
            unsafe {
                (sym.vad_accept_waveform)(vad, samples[fed..].as_ptr(), n as i32);
            }
            fed += n;
        }
        unsafe {
            (sym.vad_flush)(vad);
        }
        let mut out = Vec::new();
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Ok(out);
            }
            if unsafe { (sym.vad_empty)(vad) } != 0 {
                break;
            }
            let seg = unsafe { (sym.vad_front)(vad) };
            if seg.is_null() {
                break;
            }
            let (start, n) = unsafe { ((*seg).start as u64, (*seg).n as usize) };
            let mut copy = Vec::with_capacity(n);
            let ptr = unsafe { (*seg).samples };
            if n > 0 && !ptr.is_null() {
                copy.extend_from_slice(unsafe { std::slice::from_raw_parts(ptr, n) });
            }
            unsafe {
                // Front 返回调用方拥有的副本：Destroy 与 Pop 是两步，缺一不可
                (sym.destroy_speech_segment)(seg);
                (sym.vad_pop)(vad);
            }
            out.push((start, copy));
        }
        Ok(out)
    }

    /// 句级声纹归人（质心版）：提嵌入 → 与各质心算余弦 → 最佳 ≥0.55 命中并
    /// 更新质心（运行均值）；未命中注册「说话人N」。无声纹栈/<1s/未就绪 ⇒ None
    /// （调用方按无标签处理；短句由「继承前段」兜底——见 emit_utterances）。
    pub(crate) fn speaker_label(&mut self, samples: &[f32]) -> Option<String> {
        let sp = self.speaker.as_mut()?;
        if samples.len() < 16_000 {
            return None;
        }
        let sym = &self.sym;
        unsafe {
            let stream = (sym.speaker_stream_create)(sp.extractor);
            if stream.is_null() {
                return None;
            }
            (sym.online_accept_waveform)(
                stream,
                super::wav::SAMPLE_RATE as i32,
                samples.as_ptr(),
                samples.len() as i32,
            );
            (sym.online_input_finished)(stream);
            let out = if (sym.speaker_stream_is_ready)(sp.extractor, stream) != 0 {
                let v = (sym.speaker_compute_embedding)(sp.extractor, stream);
                if v.is_null() {
                    None
                } else {
                    let vec: Vec<f32> =
                        std::slice::from_raw_parts(v, sp.dim as usize).to_vec();
                    (sym.speaker_destroy_embedding)(v);
                    Some(Self::classify(sp, vec))
                }
            } else {
                None
            };
            (sym.online_stream_destroy)(stream);
            out
        }
    }

    /// 质心最近邻 + 运行均值更新（CAM++ 嵌入已 L2 归一 ⇒ 点积即余弦）
    fn classify(sp: &mut SpeakerStack, v: Vec<f32>) -> String {
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm <= 0.0 {
            return String::new();
        }
        let mut best: Option<(usize, f32)> = None;
        for (i, c) in sp.centroids.iter().enumerate() {
            let cnorm = c.centroid.iter().map(|x| x * x).sum::<f32>().sqrt();
            if cnorm <= 0.0 {
                continue;
            }
            let dot: f32 = v.iter().zip(&c.centroid).map(|(a, b)| a * b).sum();
            let sim = dot / (norm * cnorm);
            if best.map(|(_, s)| sim > s).unwrap_or(true) {
                best = Some((i, sim));
            }
        }
        match best {
            Some((i, sim)) if sim >= 0.55 => {
                let c = &mut sp.centroids[i];
                for (x, nv) in c.centroid.iter_mut().zip(&v) {
                    *x = (*x * c.count as f32 + nv) / (c.count as f32 + 1.0);
                }
                c.count += 1;
                c.name.clone()
            }
            _ => {
                let name = format!("说话人{}", sp.centroids.len() + 1);
                sp.centroids.push(SpeakerCentroid { name: name.clone(), centroid: v, count: 1 });
                name
            }
        }
    }

    /// 声纹栈是否在场（测试诊断用；不跑推理）
    #[cfg(test)]
    pub(crate) fn speaker_probe(&self) -> bool {
        self.speaker.is_some()
    }

    /* ---------- 实时（句级）VAD：增量喂入 + 完成段即取 ---------- */

    /// 增量喂入实时 PCM（不 clear 不 flush——会话级 VAD 状态跨批次保留）。
    /// 供 worker 实时循环按 ~125ms 批次调用；完成段经 [`vad_drain`] 取走。
    pub(crate) fn vad_feed(&self, samples: &[f32]) -> Result<(), String> {
        let sym = &self.sym;
        let mut fed = 0usize;
        while fed < samples.len() {
            let n = VAD_WINDOW.min(samples.len() - fed);
            unsafe {
                (sym.vad_accept_waveform)(self.vad, samples[fed..].as_ptr(), n as i32);
            }
            fed += n;
        }
        Ok(())
    }

    /// 强制收口（会议停止/15s 硬切分）：flush 后取走全部完成段
    pub(crate) fn vad_flush_drain(&self) -> Result<Vec<(u64, Vec<f32>)>, String> {
        unsafe {
            (self.sym.vad_flush)(self.vad);
        }
        self.vad_drain()
    }

    /// 取走已完成的语音段（静音闭合的整句）；无完成段返回空
    pub(crate) fn vad_drain(&self) -> Result<Vec<(u64, Vec<f32>)>, String> {
        let sym = &self.sym;
        let mut out = Vec::new();
        loop {
            if unsafe { (sym.vad_empty)(self.vad) } != 0 {
                break;
            }
            let seg = unsafe { (sym.vad_front)(self.vad) };
            if seg.is_null() {
                break;
            }
            let n = unsafe { (*seg).n as usize };
            let start = unsafe { (*seg).start as u64 };
            let mut copy = Vec::with_capacity(n);
            let ptr = unsafe { (*seg).samples };
            if n > 0 && !ptr.is_null() {
                copy.extend_from_slice(unsafe { std::slice::from_raw_parts(ptr, n) });
            }
            unsafe {
                (sym.destroy_speech_segment)(seg);
                (sym.vad_pop)(self.vad);
            }
            out.push((start, copy));
        }
        Ok(out)
    }

    /// 当前是否处于语音中（决定 15s 硬切分时机与「说话中」状态）
    pub(crate) fn vad_in_speech(&self) -> bool {
        unsafe { (self.sym.vad_detected)(self.vad) != 0 }
    }

    /// 解码一段语音 → (text, lang, emotion, event)
    pub(crate) fn decode(&self, samples: &[f32]) -> Result<Decoded, String> {
        // 低电平输入先做峰值归一：WASAPI 共享模式采集到的会议录音实测峰值可低到
        // 0.02~0.13（远低于模型训练分布），直接解码会把中文听成英文/零碎词。
        // 只放大已通过 VAD 判为语音的段，且增益封顶，避免把底噪吹成语音。
        let normalized;
        let samples = match normalize_for_decode(samples) {
            Some(v) => {
                normalized = v;
                normalized.as_slice()
            }
            None => samples,
        };
        let sym = &self.sym;
        let stream = unsafe { (sym.create_offline_stream)(self.recognizer) };
        if stream.is_null() {
            return Err("创建识别流失败".into());
        }
        let raw: Result<String, String>;
        unsafe {
            // 每个 offline stream 只 AcceptWaveform 一次（头文件契约：整句一次喂入）
            (sym.accept_waveform_offline)(
                stream,
                super::wav::SAMPLE_RATE as i32,
                samples.as_ptr(),
                samples.len() as i32,
            );
            (sym.decode_offline_stream)(self.recognizer, stream);
            let json_ptr = (sym.get_result_as_json)(stream);
            if json_ptr.is_null() {
                raw = Err("识别结果为空".into());
            } else {
                let text = std::ffi::CStr::from_ptr(json_ptr).to_string_lossy().into_owned();
                (sym.destroy_result_json)(json_ptr);
                raw = Ok(text);
            }
            (sym.destroy_offline_stream)(stream);
        }
        parse_result_json(&raw?)
    }
}


/// 解码前峰值归一（增益封顶 20×，目标峰值 0.7）：只处理「有语音但录得小」的
/// 段——不改变采样结构，也不影响 VAD 判定（VAD 在原始信号上已完成）。
fn normalize_for_decode(samples: &[f32]) -> Option<Vec<f32>> {
    let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs()));
    if peak <= 0.0 || peak >= 0.3 {
        return None;
    }
    let gain = (0.7 / peak).min(20.0);
    Some(samples.iter().map(|s| (s * gain).clamp(-1.0, 1.0)).collect())
}

pub(crate) struct Decoded {
    pub(crate) text: String,
    #[allow(dead_code)]
    pub(crate) lang: String,
    #[allow(dead_code)]
    pub(crate) emotion: String,
    #[allow(dead_code)]
    pub(crate) event: String,
}

/// 结果 JSON 解析 + 富文本标签防御剥离（自训包若残留 `<|...|>` 前缀标签，
/// 剥到首个正文 token；正常官方模型 text 已干净）
fn parse_result_json(raw: &str) -> Result<Decoded, String> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("识别结果 JSON 解析失败: {e}"))?;
    let mut text = v.get("text").and_then(Value::as_str).unwrap_or("").to_string();
    while text.starts_with("<|") {
        match text.find("|>") {
            Some(end) => text = text[end + 2..].to_string(),
            None => break,
        }
    }
    Ok(Decoded {
        text: text.trim().to_string(),
        lang: v.get("lang").and_then(Value::as_str).unwrap_or("").to_string(),
        emotion: v.get("emotion").and_then(Value::as_str).unwrap_or("").to_string(),
        event: v.get("event").and_then(Value::as_str).unwrap_or("").to_string(),
    })
}

/// 拼接同切片多段文本：英文边界补空格，CJK 直接连（无虚构内容）
fn join_segments(parts: &[String]) -> String {
    let mut out = String::new();
    for p in parts {
        if p.is_empty() {
            continue;
        }
        if let Some(last) = out.chars().last() {
            if last.is_ascii_alphanumeric()
                && p.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
            {
                out.push(' ');
            }
        }
        out.push_str(p);
    }
    out
}

/* ---------- worker 主循环 ---------- */

pub(crate) fn run(
    rx: mpsc::Receiver<Request>,
    emit: Arc<dyn Fn(String) + Send + Sync>,
    lease: Arc<Mutex<Option<super::JobLease>>>,
    status: Arc<Mutex<StatusShared>>,
) {
    let mut engine: Option<Engine> = None;
    let mut live: Option<LiveSession> = None;
    loop {
        match rx.recv_timeout(Duration::from_secs(IDLE_RELEASE_SECS)) {
            Ok(Request::Shutdown) => {
                if let Some(mut l) = live.take() {
                    // 退出前收口实时会话（尽力而为；随后的引擎释放按序）
                    let _ = live_flush(&mut engine, &mut l, &emit);
                }
                drop(engine); // Drop 释放实例；库句柄按设计持到进程结束
                break;
            }
            Ok(Request::Cancel { .. }) => {} // 取消位在 lease 上，worker 于边界检查
            Ok(Request::Import(job)) => run_import(&mut engine, job, &lease, &emit, &status),
            Ok(Request::Retry(job)) => run_retry(&mut engine, job, &lease, &emit, &status),
            Ok(Request::Live(pcm)) => handle_live(&mut engine, &mut live, pcm, &emit, &status),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // 闲置释放：编辑器普通使用不长期占用模型内存（设计 §3.4）
                if engine.is_some() {
                    engine = None;
                    put_status(&status, false, Some("idle".into()), None);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn put_status(
    status: &Arc<Mutex<StatusShared>>,
    running: bool,
    stage: Option<String>,
    package_id: Option<String>,
) {
    if let Ok(mut g) = status.lock() {
        g.running = running;
        g.stage = stage;
        g.package_id = package_id;
    }
}

/// 当前作业的取消位（worker 侧只读；置位入口在控制器）
fn cancel_of(lease: &Arc<Mutex<Option<super::JobLease>>>) -> Arc<AtomicBool> {
    lease
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|l| l.cancel.clone()))
        .unwrap_or_else(|| Arc::new(AtomicBool::new(false)))
}

/// 确保引擎就绪（懒装载；同包复用，换包先释放旧实例——设计 §3.4 不双驻留）
fn ensure_engine<'a>(
    engine: &'a mut Option<Engine>,
    package_id: &str,
    use_itn: bool,
    language: &str,
) -> Result<&'a mut Engine, String> {
    let matched = engine.as_ref().map(|e| e.matches(package_id, use_itn, language)).unwrap_or(false);
    if !matched {
        *engine = None; // 换包：先释放旧实例再建新
        let e = load_engine(package_id, use_itn, language)?;
        Ok(engine.insert(e))
    } else {
        Ok(engine.as_mut().expect("matched ⇒ Some"))
    }
}

/* ---------- 导入 + 转写 ---------- */

#[derive(Default, Clone, Copy)]
struct Counts {
    processed: u32,
    succeeded: u32,
    failed: u32,
    no_speech: u32,
}

impl Counts {
    fn tuple(self, total: u32) -> (u32, u32, u32, u32, u32) {
        (self.processed, total, self.succeeded, self.failed, self.no_speech)
    }
}

struct ImportOutcome {
    counts: Counts,
    total: u32,
    cancelled: bool,
    error: Option<String>,
}

fn run_import(
    engine: &mut Option<Engine>,
    job: super::ImportJob,
    lease: &Arc<Mutex<Option<super::JobLease>>>,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
    status: &Arc<Mutex<StatusShared>>,
) {
    let job_id = job.job_id.clone();
    let package_id = job.package_id.clone();
    put_status(status, true, Some("importing".into()), Some(package_id.clone()));
    let cancel = cancel_of(lease);
    emit(state_msg(&job.meeting_id, &job_id, 1, "importing", (0, 0, 0, 0, 0), None, &package_id, json!({})));
    let outcome = import_and_transcribe(engine, &job, &cancel, emit, status);
    // —— 收口终态（设计 §4.4 不变量 processed = succeeded+failed+noSpeech）——
    let (stage, err) = if outcome.cancelled {
        ("cancelled", None)
    } else if let Some(e) = &outcome.error {
        ("failed", Some(e.clone()))
    } else if outcome.counts.failed > 0 {
        ("partialFailure", Some(format!("{} 片识别失败，可在转写列表逐片重试", outcome.counts.failed)))
    } else if outcome.counts.succeeded == 0 && outcome.counts.no_speech > 0 {
        ("noSpeech", None)
    } else {
        ("done", None)
    };
    emit(state_msg(
        &job.meeting_id,
        &job_id,
        1,
        stage,
        outcome.counts.tuple(outcome.total),
        err.as_deref(),
        &package_id,
        json!({ "kind": "import" }),
    ));
    put_status(status, true, Some(stage.into()), Some(package_id));
}

fn import_and_transcribe(
    engine: &mut Option<Engine>,
    job: &super::ImportJob,
    cancel: &Arc<AtomicBool>,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
    status: &Arc<Mutex<StatusShared>>,
) -> ImportOutcome {
    let job_id = job.job_id.clone();
    let package_id = job.package_id.clone();
    let mut counts = Counts::default();
    let staging = job.dir.join(STAGING_DIR).join(&job_id);

    // —— 阶段 1：来源音频 → 暂存（新作业）或按暂存/权威补齐（恢复）——
    let src: AudioSource = if job.resume {
        // 恢复：权威 audioSource 优先（已提交过），其次暂存清单（发布未提交）
        let from_meta = read_session_json(&job.dir)
            .and_then(|v| v.get("audioSource").cloned())
            .filter(|v| !v.is_null())
            .and_then(|v| AudioSource::from_json(&v));
        match from_meta {
            Some(a) => a,
            None => {
                let manifest_path = staging.join("import.json");
                let Ok(text) = std::fs::read_to_string(&manifest_path) else {
                    return ImportOutcome {
                        counts, total: 0, cancelled: false,
                        error: Some("无可恢复的导入（会话无 audioSource 且暂存清单缺失）".into()),
                    };
                };
                match serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|m| m.get("audioSource").cloned())
                    .and_then(|v| AudioSource::from_json(&v))
                {
                    Some(a) => a,
                    None => {
                        return ImportOutcome {
                            counts, total: 0, cancelled: false,
                            error: Some("暂存清单 audioSource 解析失败".into()),
                        }
                    }
                }
            }
        }
    } else {
        if job.dir.join(crate::meeting::FULL_RECORDING_NAME).is_file()
            || crate::meeting::recordings(&job.dir).first().is_some()
        {
            return ImportOutcome {
                counts, total: 0, cancelled: false,
                error: Some("会话已有录音，拒绝覆盖导入（请另建会议）".into()),
            };
        }
        if std::fs::create_dir_all(&staging).is_err() {
            return ImportOutcome {
                counts, total: 0, cancelled: false,
                error: Some("创建暂存目录失败".into()),
            };
        }
        let opened = std::fs::File::open(&job.src_path)
            .map_err(|e| format!("打开来源文件失败: {e}"));
        let mut reader = match opened {
            Ok(f) => std::io::BufReader::new(f),
            Err(e) => { let _ = std::fs::remove_dir_all(&staging); return ImportOutcome { counts, total: 0, cancelled: false, error: Some(e) }; }
        };
        let info = match super::wav::parse(&mut reader) {
            Ok(v) => v,
            Err(e) => { let _ = std::fs::remove_dir_all(&staging); return ImportOutcome { counts, total: 0, cancelled: false, error: Some(e) }; }
        };
        emit(state_msg(&job.meeting_id, &job_id, 1, "validating", (0, 0, 0, 0, 0), None, &package_id, json!({})));
        let report = match super::wav::stream_copy_chunks(&mut reader, &info, &staging) {
            Ok(v) => v,
            Err(e) => { let _ = std::fs::remove_dir_all(&staging); return ImportOutcome { counts, total: 0, cancelled: false, error: Some(e) }; }
        };
        let src = AudioSource {
            format: "wav-pcm16-16k-mono".into(),
            sample_rate: super::wav::SAMPLE_RATE,
            total_samples: report.total_samples,
            sha256: report.source_sha256,
            chunk_seconds: super::wav::CHUNK_SECONDS as u32,
            chunk_count: report.chunks.len() as u32,
            chunks: report.chunks.iter().map(|c| (c.seq, c.start_sample, c.samples)).collect(),
        };
        // 暂存清单（发布与恢复的依据；不持久化用户外部路径）
        let manifest = json!({
            "jobId": job_id, "audioSource": src.to_json(),
            "chunks": report.chunks.iter().map(|c| json!({
                "seq": c.seq, "startSample": c.start_sample,
                "samples": c.samples, "sha256": c.sha256,
            })).collect::<Vec<_>>(),
        });
        if let Err(e) = std::fs::write(staging.join("import.json"), manifest.to_string()) {
            let _ = std::fs::remove_dir_all(&staging);
            return ImportOutcome { counts, total: 0, cancelled: false, error: Some(format!("写导入清单失败: {e}")) };
        }
        if let Err(e) = publish_staging(&job.dir, &staging, &report.chunks) {
            rollback_published(&job.dir, &report.chunks);
            let _ = std::fs::remove_dir_all(&staging);
            return ImportOutcome { counts, total: 0, cancelled: false, error: Some(e) };
        }
        src
    };
    let total: u32 = src.chunk_count;
    // —— 阶段 2：元数据提交信号（UI 线程收到 imported 后写 meeting.json；
    // audioSource 随包携带——worker 不写会话权威）——
    emit(state_msg(
        &job.meeting_id, &job_id, 1, "imported", (counts.processed, total, 0, 0, 0),
        None, &package_id, json!({ "audioSource": src.to_json() }),
    ));

    // —— 阶段 3：转写（恢复时跳过已成功/人工确认段）——
    let done_seqs: Vec<u32> = if job.resume {
        read_session_json(&job.dir)
            .and_then(|v| v.get("transcripts").and_then(Value::as_array).cloned())
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| {
                        let ok = p.get("ok").and_then(Value::as_bool).unwrap_or(false);
                        let seq = p.get("seq").and_then(Value::as_u64)? as u32;
                        ok.then_some(seq)
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    put_status(status, true, Some("loading".into()), Some(package_id.clone()));
    emit(state_msg(&job.meeting_id, &job_id, 1, "loading", counts.tuple(total), None, &package_id, json!({})));
    let mut next_seq = read_session_json(&job.dir)
        .and_then(|v| v.get("transcripts").and_then(Value::as_array).cloned())
        .map(|items| items.iter().filter_map(|p| p.get("seq").and_then(Value::as_u64)).max().unwrap_or(0) + 1)
        .unwrap_or(1) as u32;
    for (seq, start, _n) in &src.chunks {
        if done_seqs.contains(seq) {
            continue;
        }
        if cancel.load(Ordering::SeqCst) {
            return ImportOutcome { counts, total, cancelled: true, error: None };
        }
        put_status(status, true, Some("transcribing".into()), Some(package_id.clone()));
        let chunk_path = job.dir.join(crate::meeting::chunk_name(*seq));
        let samples = match read_chunk_samples(&chunk_path) {
            Ok(v) => v,
            Err(e) => {
                counts.failed += 1;
                counts.processed += 1;
                emit(state_msg(&job.meeting_id, &job_id, 1, "transcribing", counts.tuple(total), Some(&e), &package_id, json!({})));
                continue;
            }
        };
        let segs = match ensure_engine(engine, &package_id, job.use_itn, &job.language)
            .and_then(|e| e.vad_segments(&samples, cancel))
        {
            Ok(v) => v,
            Err(e) => {
                // 引擎级失败（装载/识别栈）：整单失败（与单片识别失败区分）
                return ImportOutcome { counts, total, cancelled: false, error: Some(e) };
            }
        };
        if cancel.load(Ordering::SeqCst) {
            return ImportOutcome { counts, total, cancelled: true, error: None };
        }
        let mut texts = Vec::new();
        let mut chunk_failed = 0u32;
        let mut had_text = false;
        for (local_start, seg) in &segs {
            if seg.is_empty() {
                continue;
            }
            match ensure_engine(engine, &package_id, job.use_itn, &job.language)
                .and_then(|e| e.decode(seg))
            {
                Ok(d) => {
                    if d.text.is_empty() { continue; }
                    had_text = true;
                    let st = *start + local_start;
                    let en = st + seg.len() as u64;
                    let t0 = (st / super::wav::SAMPLE_RATE as u64) as i64;
                    let t1 = ((en + super::wav::SAMPLE_RATE as u64 - 1) / super::wav::SAMPLE_RATE as u64) as i64;
                    let speaker = engine.as_mut().and_then(|e| e.speaker_label(seg)).unwrap_or_default();
                    texts.push(d.text.clone());
                    emit(seg_msg(&job.meeting_id, &job_id, 1, next_seq, &speaker, &speaker, &d.text, t0, t1, st, en, true, &d.lang, &job.language));
                    next_seq += 1;
                },
                Err(_) => chunk_failed += 1,
            }
        }
        let t0 = (*start / super::wav::SAMPLE_RATE as u64) as i64;
        let end = start + samples.len() as u64;
        let t1 = ((end + super::wav::SAMPLE_RATE as u64 - 1) / super::wav::SAMPLE_RATE as u64) as i64;
        let text = join_segments(&texts);
        if chunk_failed > 0 {
            counts.failed += 1;
            emit(seg_msg(&job.meeting_id, &job_id, 1, *seq, "", "", &text, t0, t1, *start, end, false, "", &job.language));
        } else if !had_text {
            counts.no_speech += 1;
            emit(seg_msg(&job.meeting_id, &job_id, 1, *seq, "", "", "", t0, t1, *start, end, true, "", &job.language));
        } else {
            counts.succeeded += 1;
        }
        counts.processed += 1;
        emit(state_msg(&job.meeting_id, &job_id, 1, "transcribing", counts.tuple(total), None, &package_id, json!({})));
    }
    ImportOutcome { counts, total, cancelled: false, error: None }
}

/// 发布暂存切片/完整录音到会话目录（rename 原子；任一目标已存在即失败——不覆盖）
fn publish_staging(
    dir: &Path,
    staging: &Path,
    chunks: &[super::wav::ChunkRecord],
) -> Result<(), String> {
    let mut published: Vec<PathBuf> = Vec::new();
    for c in chunks {
        let name = crate::meeting::chunk_name(c.seq);
        let dst = dir.join(&name);
        if dst.exists() {
            // 半套发布回滚（设计 §4.2：不留下半截会议目录状态）
            for p in published.drain(..) {
                let fname = p.file_name().unwrap_or_default().to_owned();
                let _ = std::fs::rename(&p, staging.join(fname));
            }
            return Err(format!("切片已存在，拒绝覆盖: {}", dst.display()));
        }
        match std::fs::rename(staging.join(&name), &dst) {
            Ok(()) => published.push(dst),
            Err(e) => {
                for p in published.drain(..) {
                    let name = p.file_name().unwrap_or_default().to_owned();
                    let _ = std::fs::rename(&p, staging.join(name));
                }
                return Err(format!("发布切片 {} 失败: {e}", c.seq));
            }
        }
    }
    let src = staging.join(crate::meeting::FULL_RECORDING_NAME);
    if src.is_file() {
        let dst = dir.join(crate::meeting::FULL_RECORDING_NAME);
        if dst.exists() {
            for p in published.drain(..) {
                let fname = p.file_name().unwrap_or_default().to_owned();
                let _ = std::fs::rename(&p, staging.join(fname));
            }
            return Err(format!("完整录音已存在，拒绝覆盖: {}", dst.display()));
        }
        match std::fs::rename(&src, &dst) {
            Ok(()) => published.push(dst),
            Err(e) => {
                for p in published.drain(..) {
                    let name = p.file_name().unwrap_or_default().to_owned();
                    let _ = std::fs::rename(&p, staging.join(name));
                }
                return Err(format!("发布完整录音失败: {e}"));
            }
        }
    }
    Ok(())
}

/// 发布失败回滚：把本批已发布文件放回暂存（源目录一个不添）
fn rollback_published(dir: &Path, chunks: &[super::wav::ChunkRecord]) {
    for c in chunks {
        let dst = dir.join(crate::meeting::chunk_name(c.seq));
        if dst.is_file() {
            let _ = std::fs::remove_file(&dst);
        }
    }
    let full = dir.join(crate::meeting::FULL_RECORDING_NAME);
    if full.is_file() {
        let _ = std::fs::remove_file(&full);
    }
}

fn read_session_json(dir: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(dir.join("meeting.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// 读一个已发布切片 → f32 样本（自家规范产物仍走严格解析，防篡改/防错位）
fn read_chunk_samples(path: &Path) -> Result<Vec<f32>, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("打开切片失败 {}: {e}", path.display()))?;
    let info = super::wav::parse(&mut f)?;
    super::wav::read_samples_f32(&mut f, &info, 0, info.total_samples())
}

/* ---------- 实时句级转写（微信式：说完 ~1s 出字） ---------- */

/// 一次实时会话的状态（会议开始 → 停止之间）
struct LiveSession {
    meeting_id: String,
    package_id: String,
    use_itn: bool,
    language: String,
    capture_id: u64,
    /// 当前 VAD 周期在会议音频中的起点；强制 flush 后推进。
    timeline_origin: u64,
    /// 当前 VAD 周期接收的样本数（与识别耗时无关）。
    samples_seen: u64,
    /// 当前连续语音的近似起点（None = 不在语音中；用于 15s 硬切分）
    speech_mark: Option<u64>,
    /// utterance 段序号（会议内递增；与 15s 切片号独立，回放经 startSample 映射）
    next_seq: u32,
    /// 上一段说话人（短句继承前段——修「两个字的短句被拆成新说话人」）
    last_speaker: String,
    /// 上一段终点样本（继承判定：间隔 ≤2s 才继承）
    last_end: Option<u64>,
}

/// 实时批次处理：喂 VAD → 取走已闭合整句 → 即时解码上屏；
/// 连续说话 ≥15s 强制切分；flush 收口余量。句级事件带会议样本坐标
/// （startSample/endSample），前端回放按坐标映射所属切片。
fn handle_live(
    engine: &mut Option<Engine>,
    live: &mut Option<LiveSession>,
    pcm: super::LivePcm,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
    status: &Arc<Mutex<StatusShared>>,
) {
    // 会话切换（新会议的第一批）→ 重置实时态
    if let Some(l) = live.as_ref() {
        if l.meeting_id != pcm.meeting_id {
            let mut old = live.take().expect("live exists");
            let _ = live_flush(engine, &mut old, emit);
        } else if l.capture_id != pcm.capture_id {
            // 同会议重新开录：先收掉旧 VAD 余量，再从已有段号/样本位置续接。
            let mut old = live.take().expect("live exists");
            let _ = live_flush(engine, &mut old, emit);
        }
    }
    if live.is_none() && !pcm.flush {
        *live = Some(LiveSession {
            meeting_id: pcm.meeting_id.clone(),
            package_id: pcm.package_id.clone(),
            use_itn: pcm.use_itn,
            language: pcm.language.clone(),
            capture_id: pcm.capture_id,
            timeline_origin: pcm.start_sample,
            samples_seen: 0,
            speech_mark: None,
            next_seq: pcm.next_seq,
            last_speaker: String::new(),
            last_end: None,
        });
    }
    let Some(l) = live.as_mut() else { return };
    if pcm.flush {
        let mut l2 = live.take().unwrap_or_else(|| LiveSession {
            meeting_id: pcm.meeting_id.clone(),
            package_id: String::new(),
            use_itn: true,
            language: "zh".into(),
            capture_id: 0,
            timeline_origin: pcm.start_sample,
            samples_seen: 0,
            speech_mark: None,
            next_seq: pcm.next_seq,
            last_speaker: String::new(),
            last_end: None,
        });
        let _ = live_flush(engine, &mut l2, emit);
        return;
    }
    put_status(status, true, Some("transcribing".into()), Some(l.package_id.clone()));
    let samples_f32: Vec<f32> = pcm.samples.iter().map(|&s| s as f32 / 32768.0).collect();
    let batch_start = l.timeline_origin + l.samples_seen;
    let batch_len = samples_f32.len() as u64;
    // 模型装载期间保留待喂输入；冷启动不再静默丢开场语音。
    let eng = match ensure_engine(engine, &l.package_id, l.use_itn, &l.language) {
        Ok(e) => e,
        Err(e) => {
            emit(super::state_msg(
                &l.meeting_id, "live", 1, "failed", (0, 0, 0, 0, 0), Some(&e), &l.package_id,
                json!({ "kind": "live" }),
            ));
            *live = None;
            return;
        }
    };
    if eng.vad_feed(&samples_f32).is_err() {
        return;
    }
    l.samples_seen += batch_len;
    debug_assert_eq!(batch_start + batch_len, l.timeline_origin + l.samples_seen);
    // 已闭合整句 → 使用 VAD 自己的段起点，不用识别完成时的游标估算。
    if let Ok(segs) = eng.vad_drain() {
        if !segs.is_empty() {
            emit_utterances(eng, l, &segs, emit);
            l.speech_mark = None;
        }
    }
    if eng.vad_in_speech() {
        if l.speech_mark.is_none() {
            l.speech_mark = Some(l.samples_seen);
        }
        let mark = l.speech_mark.unwrap_or(l.samples_seen);
        if l.samples_seen.saturating_sub(mark) >= super::wav::CHUNK_SAMPLES {
            if let Ok(segs) = eng.vad_flush_drain() {
                emit_utterances(eng, l, &segs, emit);
                l.timeline_origin += l.samples_seen;
                l.samples_seen = 0;
            }
            l.speech_mark = None;
        }
    } else {
        l.speech_mark = None;
    }
}

/// flush 收口（会议停止/退出）：解码余量段并结束实时态
fn live_flush(
    engine: &mut Option<Engine>,
    live: &mut LiveSession,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
) -> Result<(), String> {
    if live.package_id.is_empty() {
        return Ok(());
    }
    let eng = ensure_engine(engine, &live.package_id, live.use_itn, &live.language)?;
    let segs = eng.vad_flush_drain()?;
    emit_utterances(eng, live, &segs, emit);
    live.timeline_origin += live.samples_seen;
    live.samples_seen = 0;
    Ok(())
}

/// 解码并上屏一批闭合整句（空文本段跳过——不虚构、不留空卡）
fn emit_utterances(
    eng: &mut Engine,
    l: &mut LiveSession,
    segs: &[(u64, Vec<f32>)],
    emit: &Arc<dyn Fn(String) + Send + Sync>,
) {
    for (local_start, seg) in segs {
        if seg.is_empty() {
            continue;
        }
        let Ok(d) = eng.decode(seg) else { continue };
        if d.text.is_empty() {
            continue;
        }
        let len = seg.len() as u64;
        let start = l.timeline_origin + local_start;
        let end = start + len;
        // 句级声纹归人：短句（<2s）且紧接前段（间隔 ≤2s）→ 直接继承前段说话人
        // （短句嵌入噪声大，是同一人被拆成 2/3 号的头号来源）；否则提嵌入归类
        let speaker = if len < 2 * super::wav::SAMPLE_RATE as u64
            && !l.last_speaker.is_empty()
            && l.last_end
                .map(|le| start.saturating_sub(le) <= 2 * super::wav::SAMPLE_RATE as u64)
                .unwrap_or(false)
        {
            l.last_speaker.clone()
        } else {
            eng.speaker_label(seg).unwrap_or_default()
        };
        let t0 = (start / super::wav::SAMPLE_RATE as u64) as i64;
        let t1 = ((end + super::wav::SAMPLE_RATE as u64 - 1) / super::wav::SAMPLE_RATE as u64) as i64;
        emit(super::seg_msg(
            &l.meeting_id, "live", 1, l.next_seq, &speaker, &speaker, &d.text, t0, t1, start, end, true,
            &d.lang, &l.language,
        ));
        l.last_speaker = speaker;
        l.last_end = Some(end);
        l.next_seq += 1;
    }
}

/* ---------- 单片重转 ---------- */

fn run_retry(
    engine: &mut Option<Engine>,
    job: super::RetryJob,
    lease: &Arc<Mutex<Option<super::JobLease>>>,
    emit: &Arc<dyn Fn(String) + Send + Sync>,
    status: &Arc<Mutex<StatusShared>>,
) {
    let package_id = job.package_id.clone();
    put_status(status, true, Some("transcribing".into()), Some(package_id.clone()));
    // attempt = 既有作业代次 + 1（retry 语义：同段第 N 次尝试）
    let attempt = read_session_json(&job.dir)
        .and_then(|v| v.get("asr").cloned())
        .and_then(|v| AsrJobMeta::from_json(&v))
        .map(|m| m.attempt + 1)
        .unwrap_or(1);
    let out = (|| -> Result<String, String> {
        // 两种重转口径（2026-10-24 实时句级落地后统一到此）：
        // ① 样本区间在场（句级段）：按 [start,end) 从切片（可能跨两片）拼取样本，
        //    直接整段解码（不再过 VAD——边界即原句边界），按原 seq/区间回写；
        // ② 旧模型（无区间）：整片 VAD → 各句解码合并（导入期 15s 片语义）。
        if let (Some(rs), Some(re)) = (job.start_sample, job.end_sample) {
            if re <= rs {
                return Err("重转区间无效".into());
            }
            let mut samples: Vec<f32> = Vec::with_capacity((re - rs) as usize);
            let mut cursor = rs;
            while cursor < re {
                let chunk_idx = (cursor / super::wav::CHUNK_SAMPLES) as u32 + 1;
                let chunk_start = (chunk_idx as u64 - 1) * super::wav::CHUNK_SAMPLES;
                let chunk_path = job.dir.join(crate::meeting::chunk_name(chunk_idx));
                let chunk = read_chunk_samples(&chunk_path)
                    .map_err(|_| "音频切片不存在，无法重转".to_string())?;
                let take = ((re - cursor) as usize).min(chunk.len() - (cursor - chunk_start) as usize);
                let off = (cursor - chunk_start) as usize;
                samples.extend_from_slice(&chunk[off..off + take]);
                cursor += take as u64;
            }
            let d = ensure_engine(engine, &package_id, job.use_itn, &job.language)
                .and_then(|e| e.decode(&samples))?;
            let t0 = (rs / super::wav::SAMPLE_RATE as u64) as i64;
            let t1 = ((re + super::wav::SAMPLE_RATE as u64 - 1) / super::wav::SAMPLE_RATE as u64) as i64;
            if d.text.is_empty() {
                return Err("重转结果为空（该段可能无语音）".into());
            }
            return Ok(seg_msg(
                &job.meeting_id, &job.job_id, attempt, job.seq, "", "", &d.text,
                t0, t1, rs, re, true, &d.lang, &job.language,
            ));
        }
        let chunk_path = job.dir.join(crate::meeting::chunk_name(job.seq));
        if !chunk_path.is_file() {
            return Err("音频切片不存在，无法重转".into());
        }
        let samples = read_chunk_samples(&chunk_path)?;
        let cancel = cancel_of(lease);
        let segs = ensure_engine(engine, &package_id, job.use_itn, &job.language)
            .and_then(|e| e.vad_segments(&samples, &cancel))?;
        let mut texts = Vec::new();
        let mut failed = 0u32;
        for (_, seg) in &segs {
            if seg.is_empty() {
                continue;
            }
            match ensure_engine(engine, &package_id, job.use_itn, &job.language).and_then(|e| e.decode(seg)) {
                Ok(d) => texts.push(d.text),
                Err(_) => failed += 1,
            }
        }
        if failed > 0 && texts.is_empty() {
            return Err(format!("重转失败（{failed} 段识别错误）"));
        }
        let start = (job.seq as u64 - 1) * super::wav::CHUNK_SAMPLES;
        let end = start + samples.len() as u64;
        let t0 = (start / super::wav::SAMPLE_RATE as u64) as i64;
        let t1 = ((end + super::wav::SAMPLE_RATE as u64 - 1) / super::wav::SAMPLE_RATE as u64) as i64;
        Ok(seg_msg(
            &job.meeting_id, &job.job_id, attempt, job.seq, "", "", &join_segments(&texts),
            t0, t1, start, end, true, "", &job.language,
        ))
    })();
    match out {
        Ok(seg) => {
            emit(seg);
            emit(state_msg(
                &job.meeting_id, &job.job_id, attempt, "done", (1, 1, 1, 0, 0), None, &package_id,
                json!({ "kind": "retry" }),
            ));
        }
        Err(e) => {
            emit(state_msg(
                &job.meeting_id, &job.job_id, attempt, "failed", (0, 1, 0, 1, 0), Some(&e), &package_id,
                json!({ "kind": "retry" }),
            ));
        }
    }
    put_status(status, true, Some("idle".into()), Some(package_id));
}

/* ---------- 行为探针（crabpad-tools check-asr 用；产品路径不经此函数） ---------- */

/// 真加载库 + 真推理一帧合成音频（正弦 1s）。覆盖缺件/平台错包/符号缺失/FFI
/// 布局漂移四类故障；正弦非语音——CER 级内容验收必须用真人语料另行执行。
pub fn smoke(
    root: Option<&Path>,
    package_id: &str,
    wav: Option<&Path>,
    language: &str,
) -> Result<String, String> {
    let root = match root {
        Some(p) => p.to_path_buf(),
        None => assets::resolve_root()?,
    };
    // 语种是产品路径的设置项（缺省 zh）；探针必须能按同一入口复现真机行为，
    // 固定 "auto" 会让「中文被识别成英文」在探针里不可见。
    let engine = load_engine_at(&root, package_id, true, language)?;
    let ver = engine.sym.version()?;
    let never = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let Some(wav_path) = wav {
        // 内容级实证：真语音文件 → 严格解析 → VAD → 逐段解码 → 拼接文本
        let mut f = std::fs::File::open(wav_path)
            .map_err(|e| format!("打开 {wav_path:?} 失败: {e}"))?;
        let info = super::wav::parse(&mut f)?;
        let samples = super::wav::read_samples_f32(&mut f, &info, 0, info.total_samples())?;
        let started = std::time::Instant::now();
        let segs = engine.vad_segments(&samples, &never)?;
        let mut texts: Vec<String> = Vec::new();
        for (_, seg) in &segs {
            if seg.is_empty() {
                continue;
            }
            texts.push(engine.decode(seg)?.text);
        }
        let elapsed = started.elapsed().as_secs_f64();
        let text = join_segments(&texts);
        let secs = info.total_samples() as f64 / super::wav::SAMPLE_RATE as f64;
        // 输入电平：识别质量差先排除「录进来的就是近乎无声」——这是采集侧
        // 问题，再强的模型也救不了；把它打进同一条结论里，免得误判成模型不准。
        let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs()));
        let rms = if samples.is_empty() {
            0.0
        } else {
            (samples.iter().map(|s| (s * s) as f64).sum::<f64>() / samples.len() as f64).sqrt()
        };
        let level_note = if peak < 0.02 {
            "（电平极低：麦克风增益/设备选择可疑，先修采集）"
        } else {
            ""
        };
        return Ok(format!(
            "lib=v{ver} package={package_id} lang={language} wav={} ({secs:.1}s) segments={} rtf={:.3}
level: peak={peak:.3} rms={rms:.4}{level_note}
text: {}",
            wav_path.display(),
            segs.len(),
            if secs > 0.0 { elapsed / secs } else { 0.0 },
            if text.is_empty() { "（空——VAD 未检出语音）" } else { &text },
        ));
    }
    // 440Hz 正弦 1 秒（16k）：非语音样本，VAD 检出与否都不判失败——
    // 探针的判据是「链路通、结果形状合法」，不是识别内容
    let samples: Vec<f32> = (0..super::wav::SAMPLE_RATE as usize)
        .map(|i| {
            (std::f64::consts::TAU * 440.0 * i as f64 / super::wav::SAMPLE_RATE as f64)
                .sin() as f32
                * 0.6
        })
        .collect();
    let segs = engine.vad_segments(&samples, &never)?;
    let mut decoded = 0usize;
    let mut text_len = 0usize;
    for (_, seg) in &segs {
        if seg.is_empty() {
            continue;
        }
        let d = engine.decode(seg)?;
        decoded += 1;
        text_len += d.text.chars().count();
    }
    let note = if segs.is_empty() {
        "VAD 未检出语音段（正弦样本属预期，非失败）"
    } else {
        "VAD 检出语音段并完成解码"
    };
    Ok(format!(
        "lib=v{ver} package={package_id} segments={} decoded={} textChars={text_len} threads={} — {note}",
        segs.len(),
        decoded,
        infer_threads(),
    ))
}

/// 真语音验收语料路径：首选入库的 assets/asr/fixtures（`build-all` ⓪ 步会清空
/// target/，只有入库副本在「从零构建」后仍可用），回退旧的 target/ 副本。
#[cfg(test)]
fn zh_fixture_wav() -> Option<std::path::PathBuf> {
    for p in [
        "assets/asr/fixtures/zh-verify-16k.wav",
        "target/asr-verify-16k.wav",
    ] {
        let path = std::path::PathBuf::from(p);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    /// 多个用例都要 `LoadLibraryExW` 同一份 sherpa DLL 并各自 create recognizer。
    /// 并行跑会让「同一 DLL 的第二次装载/销毁」与其它用例的实例竞争（实测偶发
    /// 装载失败）。模型是进程级独占资源——按 IMG_GLOBAL_LOCK 先例串行化，
    /// 不是放宽判据。
    use super::zh_fixture_wav;

    static ASR_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn asr_test_guard() -> std::sync::MutexGuard<'static, ()> {
        ASR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 声纹归人 e2e（真引擎 + 真声纹模型 + 单说话人真语音）：所有句段的
    /// speaker 标签一致且非空（首句注册「说话人1」，后续同声命中）。模型缺 SKIP。
    #[test]
    fn speaker_labeling_single_voice_e2e() {
        let _serial = asr_test_guard();
        let root = match super::assets::resolve_root() {
            Ok(r) => r,
            Err(_) => {
                eprintln!("SKIP: ASR 资产缺失");
                return;
            }
        };
        if !super::assets::speaker_dir(&root).join("campplus.onnx").is_file() {
            eprintln!("SKIP: 声纹模型缺失（campplus.onnx）");
            return;
        }
        // 语料在构建目录（build-all ⓪ 步会清空）——缺了要明确 SKIP，不能 panic
        // 也不能假装通过：这条测的是真语音声纹，没有语料就没有结论。
        let Some(wav) = zh_fixture_wav() else {
            eprintln!("SKIP: 真语音语料缺失（assets/asr/fixtures/zh-verify-16k.wav），声纹 e2e 未执行");
            return;
        };
        let bytes = std::fs::read(&wav).unwrap();
        let samples: Vec<i16> = bytes[44..]
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        // 直接用 Engine API 验证（管线 e2e 已另有测试；此处聚焦声纹）
        let mut engine =
            super::load_engine_at(&root, super::assets::DEFAULT_PACKAGE_ID, true, "auto").unwrap();
        assert!(engine.speaker_probe(), "声纹栈应装载成功");
        let first = &samples[..6 * 16000];
        let f32s: Vec<f32> = first.iter().map(|&s| s as f32 / 32768.0).collect();
        let l1 = speaker_of(&mut engine, &f32s);
        let later = &samples[8 * 16000..14 * 16000];
        let f32b: Vec<f32> = later.iter().map(|&s| s as f32 / 32768.0).collect();
        let l2 = speaker_of(&mut engine, &f32b);
        assert!(l1.is_some(), "首段应注册说话人（实际 {l1:?}）");
        assert_eq!(l1, l2, "同说话人不同句应同标签：{l1:?} vs {l2:?}");
    }

    fn speaker_of(e: &mut super::Engine, s: &[f32]) -> Option<String> {
        e.speaker_label(s)
    }

    /// VAD 增量行为探针：喂 6s 语音 → drain（预期 0）；再喂 1s 零 → drain（预期 ≥1）
    #[test]
    fn vad_incremental_probe() {
        let _serial = asr_test_guard();
        let root = match super::assets::resolve_root() {
            Ok(r) => r,
            Err(_) => {
                eprintln!("SKIP: ASR 资产缺失");
                return;
            }
        };
        let Some(wav) = zh_fixture_wav() else {
            eprintln!("SKIP: 真语音语料缺失（assets/asr/fixtures/zh-verify-16k.wav），VAD 探针未执行");
            return;
        };
        let bytes = std::fs::read(&wav).unwrap();
        let pcm = &bytes[44..];
        let all: Vec<f32> = pcm
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
            .collect();
        let engine = super::load_engine_at(&root, super::assets::DEFAULT_PACKAGE_ID, true, "auto").unwrap();
        let speech = &all[..6 * 16000];
        let _ = engine.vad_feed(speech);
        let closed = engine.vad_drain().unwrap();
        eprintln!("PROBE after-speech closed={}", closed.len());
        let _ = engine.vad_feed(&[0f32; 16000]);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let closed2 = engine.vad_drain().unwrap();
        eprintln!("PROBE after-silence closed={} in_speech={}", closed2.len(), engine.vad_in_speech());
        assert!(!closed2.is_empty(), "1s 零静音后必须有闭合段（实际 {}）", closed2.len());
    }

    /// 句级实时管线端到端（真引擎 + 真语音）：真语音分批喂 LivePcm →
    /// 补 1s 真静音（确定性驱动闭合）→ 断言 **flush 前**已有整句上屏（微信式）
    /// → flush 收口 → 总段数 ≥2、seq 递增、文本含真语音内容。资产缺失 SKIP。
    #[test]
    fn live_pipeline_end_to_end_with_real_speech() {
        let _serial = asr_test_guard();
        if super::assets::resolve_root().is_err() {
            eprintln!("SKIP: ASR 资产缺失，实时管线 e2e 未执行");
            return;
        }
        let Some(wav_path) = zh_fixture_wav() else {
            eprintln!("SKIP: 真语音语料缺失（assets/asr/fixtures/zh-verify-16k.wav）");
            return;
        };
        let bytes = std::fs::read(&wav_path).unwrap();
        let samples: Vec<i16> = bytes[44..]
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        let (tx_seg, rx_seg) = std::sync::mpsc::channel::<String>();
        let emit: std::sync::Arc<dyn Fn(String) + Send + Sync> =
            std::sync::Arc::new(move |m: String| {
                if m.contains("\"t\":\"meetingTranscriptSeg\"") {
                    let _ = tx_seg.send(m);
                }
            });
        let (tx, rx) = std::sync::mpsc::channel::<super::Request>();
        let lease = std::sync::Arc::new(std::sync::Mutex::new(None));
        let status = std::sync::Arc::new(std::sync::Mutex::new(super::StatusShared::default()));
        let handle = std::thread::spawn(move || super::run(rx, emit, lease, status));

        let send_live = |samples: &[i16], flush: bool| {
            tx.send(super::Request::Live(crate::meeting::asr::LivePcm {
                meeting_id: "live-e2e".into(),
                package_id: super::assets::DEFAULT_PACKAGE_ID.into(),
                use_itn: true,
                language: "zh".into(),
                start_sample: 0,
                capture_id: 1,
                next_seq: 1,
                samples: samples.to_vec(),
                flush,
            }))
            .unwrap();
        };
        // 阶段 A：首批触发冷装载（~2-4s）
        send_live(&samples[..2000], false);
        std::thread::sleep(std::time::Duration::from_millis(5000));
        // 阶段 B：其余批次 50ms 节拍（贴近实时到达；期间中途整句可上屏）
        let mut midstream: Vec<String> = Vec::new();
        for batch in samples[2000..].chunks(2000) {
            send_live(batch, false);
            std::thread::sleep(std::time::Duration::from_millis(50));
            while let Ok(m) = rx_seg.try_recv() {
                midstream.push(m);
            }
        }
        // 阶段 C：1s 真静音（>0.4s 闭合阈值）→ 确定性驱动全部语音段闭合
        send_live(&[0i16; 16_000], false);
        std::thread::sleep(std::time::Duration::from_millis(600));
        while let Ok(m) = rx_seg.try_recv() {
            midstream.push(m);
        }
        // 微信式核心断言：不结束会议就有整句上屏
        assert!(
            !midstream.is_empty(),
            "微信式验收：flush 前必须有整句上屏（中途闭合）"
        );
        // 阶段 D：flush 收口 + 关停
        send_live(&[], true);
        tx.send(super::Request::Shutdown).unwrap();
        handle.join().unwrap();
        let mut all = midstream;
        while let Ok(m) = rx_seg.recv_timeout(std::time::Duration::from_millis(1500)) {
            all.push(m);
        }
        let segs: Vec<serde_json::Value> = all
            .iter()
            .filter_map(|m| serde_json::from_str::<serde_json::Value>(m).ok())
            .filter(|v| v["ok"] == serde_json::json!(true) && !v["text"].as_str().unwrap_or("").is_empty())
            .collect();
        assert!(segs.len() >= 2, "三句真语音应至少 2 段，实际 {}", segs.len());
        let seqs: Vec<u64> = segs.iter().map(|v| v["seq"].as_u64().unwrap()).collect();
        let mut sorted = seqs.clone();
        sorted.sort();
        assert_eq!(seqs, sorted, "utterance seq 必须递增：{seqs:?}");
        let text: String = segs.iter().map(|v| v["text"].as_str().unwrap_or("")).collect();
        assert!(
            text.contains("会议") || text.contains("汇报"),
            "文本应含真语音内容：{text}"
        );
    }


}
