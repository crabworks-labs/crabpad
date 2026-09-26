//! sherpa-onnx 本地转写引擎（设计规格 docs/superpowers/specs/
//! 2026-09-13-local-asr-sherpa-onnx-engine-design.md §4，M-A；M-A+ 多模型分派）。
//!
//! 接入形态：sherpa-onnx 无 C++ HTTP server（Windows 发行包不含 WebSocket
//! server），按切片 spawn `sherpa-onnx-offline.exe`（每片一次），stdout 每
//! 行一个 JSON 结果（`AsJsonString()`），配置 dump/RTF 走 stderr。
//! 本模块只放纯函数（模型旗标组装 + stdout 解析），进程编排留在 main.rs 与
//! 其他 spawn 点同源。
//!
//! 模型档位（local.modelType）：
//! - sense-voice：SenseVoice-small int8（缺省，轻量快，简体直出）
//! - fire-red-ctc：FireRed-ASR2 CTC int8（中文精度横评第一档，CTC 快）
//! - qwen3-asr：Qwen3-ASR-0.6B int8（SOTA 级 + 22 方言 + 热词，LLM 解码较慢）

/// sherpa-onnx 识别模型档位（local.modelType；缺省/非法 = sense-voice）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SherpaModelKind {
    #[default]
    SenseVoice,
    FireRedCtc,
    Qwen3Asr,
}

impl SherpaModelKind {
    pub fn from_setting(value: &str) -> Self {
        match value {
            "fire-red-ctc" => SherpaModelKind::FireRedCtc,
            "qwen3-asr" => SherpaModelKind::Qwen3Asr,
            _ => SherpaModelKind::SenseVoice,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            SherpaModelKind::SenseVoice => "sense-voice",
            SherpaModelKind::FireRedCtc => "fire-red-ctc",
            SherpaModelKind::Qwen3Asr => "qwen3-asr",
        }
    }
}

/// 解析后的模型文件组（路径均已 ASCII 安全化由调用方保证）；
/// 各档位用到的字段不同（未用字段留空串）
#[derive(Debug, Clone, Default)]
pub struct SherpaModelPaths {
    pub kind: SherpaModelKind,
    /// SenseVoice/FireRed：onnx 路径；Qwen3 未用
    pub model: String,
    /// SenseVoice/FireRed：tokens.txt；Qwen3：tokenizer 目录
    pub tokens: String,
    /// Qwen3：encoder.int8.onnx
    pub encoder: String,
    /// Qwen3：decoder.int8.onnx
    pub decoder: String,
    /// Qwen3：conv_frontend.onnx
    pub conv_frontend: String,
}

/// 组装模型旗标（不含 WAV 与暂态旗标）。**旗标必须 `--x=y` 连写单 argv**：
/// sherpa-onnx ParseOptions 不收「旗标+值」两个 argv（真机冒烟实证：
/// Invalid option --sense-voice-model (option format is --x=y)，CLI 退 -1）；
/// itn 旗标实名 --sense-voice-use-itn（v1.13.8 usage 实测）。
pub fn sherpa_model_flags(p: &SherpaModelPaths, use_itn: bool) -> Vec<String> {
    let mut flags = match p.kind {
        SherpaModelKind::SenseVoice => vec![
            format!("--sense-voice-model={}", p.model),
            format!("--tokens={}", p.tokens),
        ],
        SherpaModelKind::FireRedCtc => vec![
            format!("--fire-red-asr-ctc={}", p.model),
            format!("--tokens={}", p.tokens),
        ],
        SherpaModelKind::Qwen3Asr => vec![
            format!("--qwen3-asr-encoder={}", p.encoder),
            format!("--qwen3-asr-decoder={}", p.decoder),
            format!("--qwen3-asr-conv-frontend={}", p.conv_frontend),
            format!("--qwen3-asr-tokenizer={}", p.tokens),
        ],
    };
    if use_itn && p.kind == SherpaModelKind::SenseVoice {
        flags.push("--sense-voice-use-itn=1".to_string());
    }
    flags
}

/// 组装完整命令行参数（模型旗标 + WAV 位置参数 + 可选热词）。
/// hotwords 仅 Qwen3 支持（逗号分隔，UTF-8；空串忽略）——领域术语纠正，
/// 会议政务名词直接进热词表可显著提升专名准确率；
/// use_itn 仅 SenseVoice 生效（local.itn 设置，缺省开）
pub fn sherpa_args(p: &SherpaModelPaths, wav_path: &str, hotwords: &str, use_itn: bool) -> Vec<String> {
    let mut args = sherpa_model_flags(p, use_itn);
    let hw = hotwords.trim();
    if !hw.is_empty() && p.kind == SherpaModelKind::Qwen3Asr {
        args.push(format!("--qwen3-asr-hotwords={hw}"));
    }
    args.push(wav_path.to_string());
    args
}

/// SenseVoice 转写结果（stdout JSON 解析产物）
#[derive(Debug, PartialEq, Clone)]
pub struct SherpaAsrResult {
    pub text: String,
    /// 语种标签（SenseVoice 自动检测，如 zh/en/ja/ko/yue；旧版缺省空）
    pub lang: String,
}

/// 解析 sherpa-onnx-offline stdout：取最后一行可解析为 JSON 且含 "text"
/// 字段者（多文件批量时按序一行一个，单片调用只应有一行；stderr 混入/
/// 空行/进度行跳过）。text 恒存在（AsJsonString 契约），lang 缺省空串。
pub fn parse_sherpa_stdout(stdout: &str) -> Option<SherpaAsrResult> {
    stdout
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if !line.starts_with('{') {
                return None;
            }
            serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .filter(|v| v.get("text").and_then(|t| t.as_str()).is_some())
        })
        .last()
        .map(|v| SherpaAsrResult {
            text: v["text"].as_str().unwrap_or_default().to_string(),
            lang: v
                .get("lang")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sv_paths() -> SherpaModelPaths {
        SherpaModelPaths {
            kind: SherpaModelKind::SenseVoice,
            model: "m.int8.onnx".into(),
            tokens: "tokens.txt".into(),
            ..Default::default()
        }
    }

    #[test]
    fn sherpa_args_sense_voice_order() {
        let args = sherpa_args(&sv_paths(), "chunk-001.wav", "", true);
        assert_eq!(
            args,
            vec![
                "--sense-voice-model=m.int8.onnx",
                "--tokens=tokens.txt",
                "--sense-voice-use-itn=1",
                "chunk-001.wav",
            ]
        );
    }

    #[test]
    fn sherpa_args_fire_red_ctc() {
        let p = SherpaModelPaths {
            kind: SherpaModelKind::FireRedCtc,
            model: "fire/model.int8.onnx".into(),
            tokens: "fire/tokens.txt".into(),
            ..Default::default()
        };
        let args = sherpa_args(&p, "a.wav", "", true);
        assert_eq!(
            args,
            vec![
                "--fire-red-asr-ctc=fire/model.int8.onnx",
                "--tokens=fire/tokens.txt",
                "a.wav",
            ]
        );
        // CTC 档无 ITN 旗标
        assert!(!args.iter().any(|a| a.contains("itn")));
    }

    #[test]
    fn sherpa_args_qwen3_asr_with_hotwords() {
        let p = SherpaModelPaths {
            kind: SherpaModelKind::Qwen3Asr,
            model: String::new(),
            tokens: "qwen/tokenizer".into(),
            encoder: "qwen/encoder.int8.onnx".into(),
            decoder: "qwen/decoder.int8.onnx".into(),
            conv_frontend: "qwen/conv_frontend.onnx".into(),
        };
        let args = sherpa_args(&p, "a.wav", "乡村振兴,组长选拔", true);
        assert_eq!(
            args,
            vec![
                "--qwen3-asr-encoder=qwen/encoder.int8.onnx",
                "--qwen3-asr-decoder=qwen/decoder.int8.onnx",
                "--qwen3-asr-conv-frontend=qwen/conv_frontend.onnx",
                "--qwen3-asr-tokenizer=qwen/tokenizer",
                "--qwen3-asr-hotwords=乡村振兴,组长选拔",
                "a.wav",
            ]
        );
        // 非热词档位传入热词不生效
        let args = sherpa_args(&sv_paths(), "a.wav", "乡村振兴", true);
        assert!(!args.iter().any(|a| a.contains("hotwords")));
    }

    #[test]
    fn sherpa_args_itn_switch() {
        // local.itn 设置贯通：关 = 无 ITN 旗标（仅 SenseVoice 生效），开 = 显式旗标
        let off = sherpa_args(&sv_paths(), "a.wav", "", false);
        assert!(!off.iter().any(|a| a.contains("itn")));
        let on = sherpa_args(&sv_paths(), "a.wav", "", true);
        assert!(on.iter().any(|a| a.contains("--sense-voice-use-itn=1")));
    }

    #[test]
    fn sherpa_model_kind_parse() {
        assert_eq!(SherpaModelKind::from_setting(""), SherpaModelKind::SenseVoice);
        assert_eq!(SherpaModelKind::from_setting("bogus"), SherpaModelKind::SenseVoice);
        assert_eq!(SherpaModelKind::from_setting("fire-red-ctc"), SherpaModelKind::FireRedCtc);
        assert_eq!(SherpaModelKind::from_setting("qwen3-asr"), SherpaModelKind::Qwen3Asr);
        assert_eq!(SherpaModelKind::FireRedCtc.as_str(), "fire-red-ctc");
    }

    #[test]
    fn parse_sherpa_stdout_picks_last_json_line() {
        // stderr 不会进 stdout，但容忍前缀杂行 + CRLF；多行取最后一条
        let out = "Real time factor (RTF): 0.1\r\n\
                   {\"text\":\"今天天气不错\",\"lang\":\"zh\",\"emotion\":\"<|HAPPY|>\"}\r\n\
                   {\"text\":\"第二段转写\",\"lang\":\"zh\"}\r\n";
        let r = parse_sherpa_stdout(out).expect("should parse");
        assert_eq!(r.text, "第二段转写");
        assert_eq!(r.lang, "zh");
    }

    #[test]
    fn parse_sherpa_stdout_skips_non_result_lines() {
        assert_eq!(parse_sherpa_stdout(""), None);
        assert_eq!(parse_sherpa_stdout("some log line\nanother\n"), None);
        // JSON 但无 text 字段（契约外形状）不采纳
        assert_eq!(parse_sherpa_stdout("{\"timestamps\":[1,2]}\n"), None);
    }

    #[test]
    fn parse_sherpa_stdout_lang_optional() {
        let r = parse_sherpa_stdout("{\"text\":\"hello world\"}").expect("parse");
        assert_eq!(r.text, "hello world");
        assert_eq!(r.lang, "");
    }
}
