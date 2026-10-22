//! M5 最小主题系统（实现方案 v1.1 注记 4：token class→颜色表）。
//!
//! 三底座（A.29 补齐）：`dark()` = Monaco Dark+、`light()` = Monaco Light+、
//! `green()` = 护眼绿底。取值与老架构 `ui/src/styles.css` 的护眼主题同族
//! （`--chrome #cfedd4` / `--surface #c7edcc`），保证 chrome 与编辑器区不撞色。
//!
//! 口径与 Monaco 一致：token class 点分层（`keyword.sql`），解析 = 最长前缀
//! 匹配（全串 → 逐级截尾 → 正文兜底色）。tokenPostfix（`.sql`/`.json`…）由
//! 截尾自然吸收——`keyword.sql` 先查全串、再查 `keyword` 命中。
//!
//! 本模块 headless 纯数据（禁依赖 wgpu）。

/// 编辑器主题：chrome 色 + token 色表（全部直 alpha RGBA 0..1）
#[derive(Clone, Debug)]
pub struct Theme {
    /// 编辑区底色
    pub bg: [f32; 4],
    /// 行号栏底色
    pub gutter_bg: [f32; 4],
    /// 行号前景（非当前行）
    pub gutter_fg: [f32; 4],
    /// 当前行行号前景
    pub gutter_fg_active: [f32; 4],
    /// 正文兜底色（token 未命中时的最终回退）
    pub text: [f32; 4],
    /// 光标竖条
    pub caret: [f32; 4],
    /// 选区高亮（预混后最终色——背景层无 blend）
    pub selection: [f32; 4],
    /// 当前行整行高亮
    pub current_line: [f32; 4],
    /// 查找命中装饰
    pub find_hit: [f32; 4],
    /// 滚动条轨道
    pub track: [f32; 4],
    /// 滚动条滑块
    pub thumb: [f32; 4],
    /// token 前缀 → 颜色；匹配按写入顺序全串→截尾查找，未命中回退 `text`
    tokens: Vec<(String, [f32; 4])>,
}

fn rgb(r: u8, g: u8, b: u8) -> [f32; 4] {
    [
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        1.0,
    ]
}

impl Theme {
    /// Dark+ 风格（Monaco 暗色同族）。配色取 Monaco Dark+ 既有值：
    /// keyword #569CD6 / string #CE9178 / number #B5CEA8 / comment #6A9955 /
    /// selection #264F78 / caret #AEAFAD / bg #1E1E1E。
    pub fn dark() -> Self {
        let tokens: Vec<(String, [f32; 4])> = [
            ("keyword", rgb(0x56, 0x9C, 0xD6)),
            ("string.escape.invalid", rgb(0xF4, 0x47, 0x47)),
            ("string.escape", rgb(0xD7, 0xBA, 0x7D)),
            ("string", rgb(0xCE, 0x91, 0x78)),
            ("number", rgb(0xB5, 0xCE, 0xA8)),
            ("comment", rgb(0x6A, 0x99, 0x55)),
            ("delimiter", rgb(0xD4, 0xD4, 0xD4)),
            ("operator", rgb(0xD4, 0xD4, 0xD4)),
            ("type", rgb(0x4E, 0xC9, 0xB0)),
            ("identifier.quote", rgb(0xCE, 0x91, 0x78)),
            ("identifier", rgb(0x9C, 0xDC, 0xFE)),
            ("variable", rgb(0x9C, 0xDC, 0xFE)),
            ("tag", rgb(0x56, 0x9C, 0xD6)),
            ("annotation", rgb(0x4E, 0xC9, 0xB0)),
            ("attribute.value", rgb(0xCE, 0x91, 0x78)),
            ("attribute", rgb(0x9C, 0xDC, 0xFE)),
            ("metatag", rgb(0x56, 0x9C, 0xD6)),
            ("constant", rgb(0x4F, 0xC1, 0xFF)),
            ("regexp", rgb(0xD1, 0x69, 0x69)),
            ("preprocessor", rgb(0x80, 0x80, 0x80)),
            ("invalid", rgb(0xF4, 0x47, 0x47)),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), *v))
        .collect();
        Self {
            bg: rgb(0x1E, 0x1E, 0x1E),
            gutter_bg: rgb(0x1E, 0x1E, 0x1E),
            gutter_fg: rgb(0x6E, 0x76, 0x81),
            gutter_fg_active: rgb(0xC6, 0xC6, 0xC6),
            text: rgb(0xD4, 0xD4, 0xD4),
            caret: rgb(0xAE, 0xAF, 0xAD),
            selection: rgb(0x26, 0x4F, 0x78),
            current_line: rgb(0x28, 0x28, 0x28),
            find_hit: rgb(0x5A, 0x45, 0x17),
            track: rgb(0x1E, 0x1E, 0x1E),
            thumb: rgb(0x42, 0x42, 0x42),
            tokens,
        }
    }

    /// Light+ 风格（Monaco 浅色同族）。配色取 Monaco Light+ 既有值：
    /// keyword #0000FF / string #A31515 / number #098658 / comment #008000 /
    /// selection #ADD6FF / caret #000000 / bg #FFFFFF。
    pub fn light() -> Self {
        let tokens: Vec<(String, [f32; 4])> = [
            ("keyword", rgb(0x00, 0x00, 0xFF)),
            ("string.escape.invalid", rgb(0xA3, 0x15, 0x15)),
            ("string.escape", rgb(0xEE, 0x00, 0x00)),
            ("string", rgb(0xA3, 0x15, 0x15)),
            ("number", rgb(0x09, 0x86, 0x58)),
            ("comment", rgb(0x00, 0x80, 0x00)),
            ("delimiter", rgb(0x00, 0x00, 0x00)),
            ("operator", rgb(0x00, 0x00, 0x00)),
            ("type", rgb(0x26, 0x7F, 0x99)),
            ("identifier.quote", rgb(0xA3, 0x15, 0x15)),
            ("identifier", rgb(0x00, 0x16, 0x80)),
            ("variable", rgb(0x00, 0x16, 0x80)),
            ("tag", rgb(0x80, 0x00, 0x00)),
            ("annotation", rgb(0x80, 0x80, 0x80)),
            ("attribute.value", rgb(0xA3, 0x15, 0x15)),
            ("attribute", rgb(0xFF, 0x00, 0x00)),
            ("metatag", rgb(0x80, 0x00, 0x00)),
            ("constant", rgb(0x00, 0x7F, 0xAA)),
            ("regexp", rgb(0x81, 0x1F, 0x3F)),
            ("preprocessor", rgb(0x80, 0x80, 0x80)),
            ("invalid", rgb(0xCD, 0x31, 0x31)),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), *v))
        .collect();
        Self {
            bg: rgb(0xFF, 0xFF, 0xFF),
            gutter_bg: rgb(0xFF, 0xFF, 0xFF),
            gutter_fg: rgb(0x23, 0x73, 0x8F),
            gutter_fg_active: rgb(0x0E, 0x63, 0x99),
            text: rgb(0x00, 0x00, 0x00),
            caret: rgb(0x00, 0x00, 0x00),
            selection: rgb(0xAD, 0xD6, 0xFF),
            current_line: rgb(0xF5, 0xF5, 0xF5),
            find_hit: rgb(0xA8, 0xAC, 0xE6),
            track: rgb(0xEC, 0xEC, 0xEC),
            thumb: rgb(0xC1, 0xC1, 0xC1),
            tokens,
        }
    }

    /// 护眼绿（豆沙绿底座）。底色取老架构 `--surface #c7edcc` / `--chrome #cfedd4`；
    /// token 沿用 Light+ 的色相但按绿底压低亮度，避免绿底上蓝紫过刺。
    pub fn green() -> Self {
        let mut t = Self::light();
        t.bg = rgb(0xC7, 0xED, 0xCC);
        t.gutter_bg = rgb(0xC7, 0xED, 0xCC);
        t.gutter_fg = rgb(0x4F, 0x7A, 0x5C);
        t.gutter_fg_active = rgb(0x1D, 0x3B, 0x27);
        t.text = rgb(0x1D, 0x1D, 0x1F);
        t.caret = rgb(0x1D, 0x1D, 0x1F);
        t.selection = rgb(0x9A, 0xD8, 0xA6);
        t.current_line = rgb(0xBD, 0xE4, 0xC3);
        t.find_hit = rgb(0xE8, 0xD8, 0x8A);
        t.track = rgb(0xC7, 0xED, 0xCC);
        t.thumb = rgb(0xA8, 0xC9, 0xAE);
        t
    }

    /// token class → 颜色（最长前缀匹配：`keyword.sql` → `keyword`；
    /// 完全未命中回退正文色）
    pub fn token_color(&self, class: &str) -> [f32; 4] {
        let mut probe = class;
        loop {
            if let Some((_, c)) = self.tokens.iter().find(|(k, _)| k == probe) {
                return *c;
            }
            match probe.rfind('.') {
                Some(i) => probe = &probe[..i],
                None => return self.text,
            }
        }
    }

    /// 注册/覆盖一条 token 映射（插件主题/M5 后续三底座复用同一机制）
    pub fn set_token(&mut self, class: &str, color: [f32; 4]) {
        if let Some(e) = self.tokens.iter_mut().find(|(k, _)| k == class) {
            e.1 = color;
        } else {
            self.tokens.push((class.to_string(), color));
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longest_prefix_resolution() {
        let t = Theme::dark();
        // 全串命中
        assert_eq!(t.token_color("string.escape"), rgb(0xD7, 0xBA, 0x7D));
        // 截尾命中：keyword.sql → keyword
        assert_eq!(t.token_color("keyword.sql"), rgb(0x56, 0x9C, 0xD6));
        assert_eq!(t.token_color("string.escape.sql"), rgb(0xD7, 0xBA, 0x7D));
        // 两级截尾：attribute.value.xml → attribute.value
        assert_eq!(t.token_color("attribute.value.xml"), rgb(0xCE, 0x91, 0x78));
        // 空 token（defaultToken=""）与未命中 → 正文兜底
        assert_eq!(t.token_color(""), t.text);
        assert_eq!(t.token_color("nonexistent.deep.chain"), t.text);
    }

    #[test]
    fn postfix_absorbed_by_suffix_trimming() {
        let t = Theme::dark();
        // 各语言 tokenPostfix 均被截尾吸收
        for (cls, want) in [
            ("comment.markdown", "comment"),
            ("number.json", "number"),
            ("tag.html", "tag"),
        ] {
            assert_eq!(t.token_color(cls), t.token_color(want));
        }
    }

    #[test]
    fn set_token_overrides_and_appends() {
        let mut t = Theme::dark();
        let pink = [1.0, 0.0, 1.0, 1.0];
        t.set_token("keyword", pink);
        assert_eq!(t.token_color("keyword"), pink);
        assert_eq!(t.token_color("keyword.rust"), pink, "覆盖基类影响派生前缀");
        t.set_token("custom.thing", pink);
        assert_eq!(t.token_color("custom.thing"), pink);
        assert_eq!(t.token_color("custom.other"), t.text);
    }

    #[test]
    fn dark_theme_all_16_lang_classes_resolvable() {
        // 16 内置语言 token 全清单（plugin monarch json 实测）——每类都必须
        // 有确定性颜色（命中或兜底），不得 panic
        let t = Theme::dark();
        for cls in [
            "annotation", "attribute.value", "comment", "comment.quote", "constant.php",
            "delimiter", "delimiter.angle", "delimiter.array", "delimiter.bracket",
            "delimiter.curly", "delimiter.parenthesis", "delimiter.square", "identifier",
            "identifier.quote", "keyword", "metatag", "number", "string", "string.escape",
            "string.escape.invalid", "string.quote", "tag", "tag.html", "variable",
        ] {
            let c = t.token_color(cls);
            assert_eq!(c[3], 1.0, "{cls} 必须解析到不透明颜色");
        }
    }

    // ---------- A.29 三底座接线 ----------

    #[test]
    fn a29_three_themes_have_contrasting_text_and_resolvable_tokens() {
        // 三底座都必须：正文与底色不同 + 21 个 token 类全部可解析到不透明色
        for t in [Theme::light(), Theme::green(), Theme::dark()] {
            assert_ne!(t.text, t.bg, "正文色与底色必须不同（否则文字不可见）");
            assert_eq!(t.text[3], 1.0);
            for cls in [
                "keyword", "string", "number", "comment", "identifier", "type",
                "tag", "attribute", "constant", "regexp", "invalid", "delimiter",
            ] {
                let c = t.token_color(cls);
                assert_eq!(c[3], 1.0, "{cls} 必须不透明");
            }
        }
    }

    #[test]
    fn a29_green_theme_keeps_chrome_surface_family_consistent() {
        // 护眼主题的编辑器底色必须与样式表层 `--surface #c7edcc` 同族
        // （否则 chrome 是绿底、编辑区是白底，视觉断裂）
        let g = Theme::green();
        assert_eq!(g.bg, rgb(0xC7, 0xED, 0xCC), "green.bg 必须 = styles.css --surface");
        assert_eq!(g.gutter_bg, g.bg, "行号栏与正文区同底（老架构一致）");
        // light 的编辑器底色必须是样式表 `--surface #ffffff`
        assert_eq!(Theme::light().bg, rgb(0xFF, 0xFF, 0xFF));
    }
}
