//! `[[标记]]` 保护：标记内的内容不参与翻译，译后原样还原。
//!
//! 翻译前把 `[[...]]` 替换为占位符 `⟦n⟧` 发给引擎；
//! 引擎返回的流式译文里出现 `⟦n⟧` 时实时换回原文片段。

/// 掩码：把 text 中成对的 `[[...]]` 替换为 `⟦n⟧`，返回（掩码文本, 原文片段列表）。
/// 未闭合的 `[[` 按普通文本处理，不做替换。
pub fn mask(text: &str) -> (String, Vec<String>) {
    const OPEN: &str = "[[";
    const CLOSE: &str = "]]";
    let mut out = String::with_capacity(text.len());
    let mut marks: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(OPEN) {
        let inner_from = start + OPEN.len();
        match rest[inner_from..].find(CLOSE) {
            Some(rel) => {
                let inner_end = inner_from + rel;
                marks.push(rest[inner_from..inner_end].to_string());
                out.push_str(&rest[..start]);
                out.push_str(&format!("\u{27E6}{}\u{27E7}", marks.len()));
                rest = &rest[inner_end + CLOSE.len()..];
            }
            None => break,
        }
    }
    out.push_str(rest);
    (out, marks)
}

const OPEN: char = '\u{27E6}'; // ⟦
const CLOSE: char = '\u{27E7}'; // ⟧

/// 流式还原器：feed 逐块换回原文片段，finish 冲刷残留（含被扣住的半个占位符）。
pub struct Restorer {
    pending: String,
    marks: Vec<String>,
}

impl Restorer {
    pub fn new(marks: Vec<String>) -> Self {
        Restorer { pending: String::new(), marks }
    }

    pub fn feed(&mut self, chunk: &str) -> String {
        self.pending.push_str(chunk);
        self.drain(false)
    }

    pub fn finish(mut self) -> String {
        self.drain(true);
        std::mem::take(&mut self.pending)
    }

    fn drain(&mut self, is_final: bool) -> String {
        let mut buf = std::mem::take(&mut self.pending);
        let mut out = String::new();
        // 先换掉所有完整占位符
        while let Some(i) = buf.find(OPEN) {
            let Some(rel) = buf[i..].find(CLOSE) else { break };
            let close_end = i + rel + CLOSE.len_utf8();
            let matched = buf[i..close_end].to_string();
            out.push_str(&buf[..i]);
            let digits = &buf[i + OPEN.len_utf8()..i + rel];
            let restored = digits
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|idx| self.marks.get(idx))
                .cloned()
                .unwrap_or(matched);
            out.push_str(&restored);
            buf.drain(..close_end);
        }
        if is_final {
            out.push_str(&buf);
        } else if let Some(i) = buf.rfind(OPEN) {
            // 末尾若是「⟦+纯数字」可能是被 chunk 切断的占位符，扣住不发
            if buf[i..].chars().skip(1).all(|c| c.is_ascii_digit()) {
                let held = buf.split_off(i);
                out.push_str(&buf);
                self.pending = held;
            } else {
                out.push_str(&buf);
            }
        } else {
            out.push_str(&buf);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_replaces_pairs() {
        let (masked, marks) = mask("把[[RAG]]和[[DeepSeek]]讲清楚");
        assert_eq!(masked, "把\u{27E6}1\u{27E7}和\u{27E6}2\u{27E7}讲清楚");
        assert_eq!(marks, vec!["RAG", "DeepSeek"]);
    }

    #[test]
    fn mask_unclosed_is_literal() {
        let (masked, marks) = mask("hello [[world");
        assert_eq!(masked, "hello [[world");
        assert!(marks.is_empty());
    }

    #[test]
    fn restorer_across_chunks() {
        let mut r = Restorer::new(vec!["RAG".into(), "DeepSeek".into()]);
        let mut full = String::new();
        full.push_str(&r.feed("The \u{27E6}1\u{27E7}"));
        full.push_str(&r.feed(" and \u{27E6}"));
        full.push_str(&r.feed("2\u{27E7} works."));
        full.push_str(&r.finish());
        assert_eq!(full, "The RAG and DeepSeek works.");
    }
}
