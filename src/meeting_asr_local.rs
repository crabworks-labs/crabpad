//! sherpa-onnx 本地转写引擎（设计规格 docs/superpowers/specs/
//! 2026-09-13-local-asr-sherpa-onnx-engine-design.md §4，M-A）。
//!
//! 接入形态：sherpa-onnx 无 C++ HTTP server（Windows 发行包不含 WebSocket
//! server），按切片 spawn `sherpa-onnx-offline.exe`（每片一次），stdout 每
//! 行一个 JSON 结果（`AsJsonString()`），配置 dump/RTF 走 stderr。
//! 本模块只放纯函数（参数组装 + stdout 解析），进程编排留在 main.rs 与
//! 其他 spawn 点同源；模型首期 SenseVoice（简体直出），FireRed-ASR2 留参数
//! 组后扩展。

/// SenseVoice 转写结果（stdout JSON 解析产物）
#[derive(Debug, PartialEq, Clone)]
pub struct SherpaAsrResult {
    pub text: String,
    /// 语种标签（SenseVoice 自动检测，如 zh/en/ja/ko/yue；旧版缺省空）
    pub lang: String,
}

/// 组装 sherpa-onnx-offline 命令行参数（SenseVoice 模型组）。
/// tokens 为空 = 与模型同目录 tokens.txt 由调用方解析后传入（这里不做 IO）。
/// use_itn： inverse text normalization（数字/日期转文字书写），开会口语建议开。
/// **旗标必须 --x=y 连写单 argv**：sherpa-onnx ParseOptions 不收「旗标+值」
/// 两个 argv（真机冒烟实证：Invalid option --sense-voice-model (option format
/// is --x=y)，CLI 退 -1）；itn 旗标名以 v1.13.8 usage 为准（--sense-voice-use-itn）。
pub fn sherpa_args(
    model: &str,
    tokens: &str,
    wav_path: &str,
    use_itn: bool,
) -> Vec<String> {
    let mut args = vec![
        format!("--sense-voice-model={model}"),
        format!("--tokens={tokens}"),
    ];
    if use_itn {
        args.push("--sense-voice-use-itn=1".to_string());
    }
    args.push(wav_path.to_string());
    args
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

    #[test]
    fn sherpa_args_sense_voice_order() {
        let args = sherpa_args("m.int8.onnx", "tokens.txt", "chunk-001.wav", true);
        assert_eq!(
            args,
            vec![
                "--sense-voice-model=m.int8.onnx",
                "--tokens=tokens.txt",
                "--sense-voice-use-itn=1",
                "chunk-001.wav",
            ]
        );
        // 不开 ITN 时无该开关，WAV 仍是最后一个位置参数
        let args = sherpa_args("m.int8.onnx", "tokens.txt", "a.wav", false);
        assert_eq!(args.last().map(String::as_str), Some("a.wav"));
        assert!(!args.iter().any(|a| a.starts_with("--sense-voice-use-itn")));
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
