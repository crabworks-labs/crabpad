//! 编辑内核黄金差分命令行编排（`crabpad-tools editor-golden [corpusDir]`）：
//! 语料扫描、读取、重放与报告；比较契约归 crabpad-editor::golden。

use crabpad_editor::golden::{diff_expect, Expect, Script};
use std::io::Write;
use std::path::PathBuf;

pub fn main<I: IntoIterator<Item = String>>(argv: I) -> i32 {
    run(argv, &mut std::io::stdout().lock())
}

pub fn run_cli(repo: &crate::Repo, args: &[String]) -> i32 {
    let dir = args
        .first()
        .map(PathBuf::from)
        .unwrap_or_else(|| repo.root.join("testdata/golden"));
    run([dir.to_string_lossy().into_owned()], &mut std::io::stdout().lock())
}

fn run<I: IntoIterator<Item = String>>(argv: I, output: &mut impl Write) -> i32 {
    let args: Vec<String> = argv.into_iter().collect();
    let dir = args.first().map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("testdata/golden"));
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("读目录失败 {dir:?}: {e}"))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json") && p.to_string_lossy().ends_with(".golden.json"))
        .collect();
    files.sort();
    if files.is_empty() {
        panic!("{dir:?} 下无 *.golden.json——corpus 已冻结（生成器随 WebView2 退役删除）");
    }

    let mut pass = 0usize;
    let mut fail = 0usize;
    for f in &files {
        let raw = std::fs::read_to_string(f).unwrap_or_else(|e| panic!("读 {f:?}: {e}"));
        let script: Script = serde_json::from_str(&raw).unwrap_or_else(|e| panic!("解析 {f:?}: {e}"));
        let expect = script.expect.clone().unwrap_or_default();
        let mut doc = crabpad_editor::RopeTxn::new(&script.initial);
        doc.run_ops(&script.ops);
        let (text, undo_depth) = doc.capture();
        let actual = Expect {
            text,
            selections: None,
            undo_depth,
            tokens: None,
        };
        let (diffs, notes) = diff_expect(&actual, &expect, &script.tolerance);
        if diffs.is_empty() {
            pass += 1;
            writeln!(output, "PASS  {}", script.name).unwrap();
        } else {
            fail += 1;
            writeln!(output, "FAIL  {}", script.name).unwrap();
            for d in diffs {
                writeln!(output, "      {d}").unwrap();
            }
        }
        for n in notes {
            writeln!(output, "      note(tolerated): {n}").unwrap();
        }
        if let Some(note) = &script.note {
            writeln!(output, "      note(script): {note}").unwrap();
        }
    }
    writeln!(output, "\n黄金差分：{pass} pass / {fail} fail").unwrap();
    if fail > 0 { 1 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Corpus(PathBuf);

    impl Corpus {
        fn new() -> Self {
            static SEQ: AtomicUsize = AtomicUsize::new(0);
            let root = crabpad_host::paths::target_dir().join("tmp");
            std::fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("editor-golden-report-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn write(&self, name: &str, source: &str) {
            std::fs::write(self.0.join(name), source).unwrap();
        }

        fn report(&self) -> (i32, String) {
            let mut output = Vec::new();
            let code = run([self.0.to_string_lossy().into_owned()], &mut output);
            (code, String::from_utf8(output).unwrap())
        }
    }

    impl Drop for Corpus {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn panic_text(value: Box<dyn std::any::Any + Send>) -> String {
        value.downcast_ref::<String>().cloned()
            .or_else(|| value.downcast_ref::<&str>().map(|s| s.to_string())).unwrap()
    }

    #[test]
    fn frozen_corpus_keeps_the_same_sorted_three_passes() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).unwrap().join("testdata/golden");
        let mut output = Vec::new();
        assert_eq!(run([path.to_string_lossy().into_owned()], &mut output), 0);
        let text = String::from_utf8(output).unwrap();
        let passes: Vec<_> = text.lines().filter(|line| line.starts_with("PASS  ")).collect();
        assert_eq!(passes, ["PASS  cursor-edit", "PASS  typing-basic", "PASS  undo-redo"]);
        assert!(text.ends_with("\n黄金差分：3 pass / 0 fail\n"), "{text}");
    }

    #[test]
    fn explicit_corpus_ignores_extra_arguments_and_non_golden_files() {
        let corpus = Corpus::new();
        corpus.write("z.golden.json", r#"{"name":"last","ops":[],"expect":{"text":""}}"#);
        corpus.write("a.golden.json", r#"{"name":"first","ops":[],"expect":{"text":""}}"#);
        corpus.write("ignored.ops.json", "not JSON");
        let mut output = Vec::new();
        assert_eq!(run([corpus.0.to_string_lossy().into_owned(), "ignored-extra".into()], &mut output), 0);
        assert_eq!(String::from_utf8(output).unwrap(), "PASS  first\nPASS  last\n\n黄金差分：2 pass / 0 fail\n");
    }

    #[test]
    fn mismatches_are_reported_and_return_one_instead_of_a_green_summary() {
        let corpus = Corpus::new();
        corpus.write("fail.golden.json", r#"{"name":"different","ops":[{"op":"type","text":"actual"}],"expect":{"text":"golden"}}"#);
        assert_eq!(corpus.report(), (1, "FAIL  different\n      text: golden \"golden\" vs actual \"actual\"\n\n黄金差分：0 pass / 1 fail\n".into()));
    }

    #[test]
    fn tolerance_and_script_notes_do_not_change_the_failure_count() {
        let corpus = Corpus::new();
        corpus.write("tolerated.golden.json", r#"{"name":"tolerated","ops":[{"op":"type","text":"actual"}],"expect":{"text":"golden"},"tolerance":["text"],"note":"fixture note"}"#);
        assert_eq!(corpus.report(), (0, "PASS  tolerated\n      note(tolerated): text: golden \"golden\" vs actual \"actual\"\n      note(script): fixture note\n\n黄金差分：1 pass / 0 fail\n".into()));
    }

    #[test]
    fn missing_and_empty_corpora_have_distinct_attributions_without_a_final_verdict() {
        let corpus = Corpus::new();
        for (path, expected) in [(corpus.0.join("missing"), "读目录失败"), (corpus.0.clone(), "下无 *.golden.json——corpus 已冻结")] {
            let mut output = Vec::new();
            let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
                run([path.to_string_lossy().into_owned()], &mut output))).unwrap_err();
            let message = panic_text(error);
            assert!(message.contains(expected), "{message}");
            assert!(output.is_empty());
        }
    }

    #[test]
    fn unreadable_and_malformed_scripts_cannot_print_a_final_pass_verdict() {
        for (directory, expected) in [(true, "读 "), (false, "解析 ")] {
            let corpus = Corpus::new();
            if directory {
                std::fs::create_dir(corpus.0.join("bad.golden.json")).unwrap();
            } else {
                corpus.write("bad.golden.json", "not JSON");
            }
            let mut output = Vec::new();
            let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
                run([corpus.0.to_string_lossy().into_owned()], &mut output))).unwrap_err();
            let message = panic_text(error);
            assert!(message.contains(expected), "{message}");
            assert!(output.is_empty());
        }
    }
}
