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
        // drain(true) returns the final text and empties pending. Returning pending
        // would silently drop an ordinary number or incomplete marker at EOF.
        self.drain(true)
    }

    fn drain(&mut self, is_final: bool) -> String {
        let mut buf = std::mem::take(&mut self.pending);
        let mut out = String::new();
        // 先换掉所有完整占位符；再处理退化形态（模型偶尔吞掉 ⟦，只剩「数字 ⟧」）
        loop {
            // 找最早出现的 OPEN 或 CLOSE
            let open_pos = buf.find(OPEN).map(|i| (i, true));
            let close_pos = buf.find(CLOSE).map(|i| (i, false));
            let Some((i, is_open)) = (match (open_pos, close_pos) {
                (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
                (a, b) => a.or(b),
            }) else {
                break;
            };
            if is_open {
                // 完整占位符 ⟦n⟧
                let Some(rel) = buf[i..].find(CLOSE) else { break };
                let close_end = i + rel + CLOSE.len_utf8();
                let matched = buf[i..close_end].to_string();
                out.push_str(&buf[..i]);
                let digits = &buf[i + OPEN.len_utf8()..i + rel];
                let restored = self.lookup(digits).unwrap_or(matched);
                out.push_str(&restored);
                buf.drain(..close_end);
            } else {
                // 退化占位符：⟦ 被吞，残留「n ⟧」（数字与 ⟧ 之间允许空白）。
                // 要求 ⟧ 前面是纯数字串，且数字串之前不是字母/数字（避免吃掉正常文本）。
                let head = &buf[..i];
                let trimmed = head.trim_end_matches([' ', '\u{00a0}', '\t']);
                let digits_start = digit_run_start(trimmed);
                let Some(ds) = digits_start else { break };
                let digits = &trimmed[ds..];
                // 数字串前若是字母数字（如 "R2 ⟧"），不像占位符，不处理
                if trimmed[..ds].chars().rev().next().is_some_and(|c| c.is_alphanumeric()) {
                    break;
                }
                match self.lookup(digits) {
                    Some(restored) => {
                        out.push_str(&head[..ds]);
                        out.push_str(&restored);
                        buf.drain(..i + CLOSE.len_utf8());
                    }
                    None => break,
                }
            }
        }
        if is_final {
            out.push_str(&buf);
        } else {
            // 末尾可能是被 chunk 切断的占位符（⟦n 或退化数字+空白），扣住不发
            match hold_point(&buf) {
                Some(h) => {
                    let held = buf.split_off(h);
                    out.push_str(&buf);
                    self.pending = held;
                }
                None => out.push_str(&buf),
            }
        }
        out
    }

    /// 按占位符编号（1-based）取原文片段；编号非法时返回 None（原样保留）。
    fn lookup(&self, digits: &str) -> Option<String> {
        digits
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|idx| self.marks.get(idx))
            .cloned()
    }
}

/// 取末尾连续 ASCII 数字串的起始下标；没有则 None。
fn digit_run_start(s: &str) -> Option<usize> {
    s.char_indices()
        .rev()
        .take_while(|&(_, c)| c.is_ascii_digit())
        .map(|(k, _)| k)
        .last()
}

/// 流式扣留点：缓冲区末尾若是「⟦+数字」或「数字+空白」（可能是被切断的占位符前半），
/// 返回应扣留的起始下标。
fn hold_point(buf: &str) -> Option<usize> {
    if let Some(i) = buf.rfind(OPEN) {
        if buf[i..].chars().skip(1).all(|c| c.is_ascii_digit()) {
            return Some(i);
        }
        return None;
    }
    // 退化形态前半：末尾是「数字（至多 2 位，编号不会更长）+ 可选空白」
    let trimmed = buf.trim_end_matches([' ', '\u{00a0}', '\t']);
    let ds = digit_run_start(trimmed)?;
    if trimmed[..ds]
        .chars()
        .rev()
        .next()
        .is_some_and(|c| c.is_alphanumeric())
    {
        return None;
    }
    if trimmed.len() - ds > 2 {
        return None;
    }
    Some(ds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn final_numeric_tail_is_available_to_the_stream_renderer() {
        let mut restorer = Restorer::new(vec!["RAG".into()]);
        assert_eq!(restorer.feed("Version 2"), "Version ");
        assert_eq!(restorer.finish(), "2");
    }

    #[test]
    fn incomplete_marker_at_eof_is_not_lost() {
        let mut restorer = Restorer::new(vec!["RAG".into()]);
        assert_eq!(restorer.feed("literal \u{27E6}1"), "literal ");
        assert_eq!(restorer.finish(), "\u{27E6}1");
    }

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

    #[test]
    fn restorer_recovers_mangled_open_bracket() {
        // 模型吞掉了 ⟦，只剩「1 ⟧」
        let mut r = Restorer::new(vec!["RAG".into()]);
        let mut full = String::new();
        full.push_str(&r.feed("The term is 1 \u{27E7} indeed."));
        full.push_str(&r.finish());
        assert_eq!(full, "The term is RAG indeed.");
    }

    #[test]
    fn restorer_recovers_mangled_across_chunks() {
        // 数字与 ⟧ 分属不同 chunk：数字先被扣住，⟧ 到达后拼回
        let mut r = Restorer::new(vec!["RAG".into(), "DeepSeek".into()]);
        let mut full = String::new();
        full.push_str(&r.feed("Explain "));
        full.push_str(&r.feed("2"));
        full.push_str(&r.feed(" \u{27E7} please."));
        full.push_str(&r.finish());
        assert_eq!(full, "Explain DeepSeek please.");
    }

    #[test]
    fn restorer_keeps_normal_numbers() {
        // 普通数字后面没有 ⟧，不能被吃掉
        let mut r = Restorer::new(vec!["RAG".into()]);
        let mut full = String::new();
        full.push_str(&r.feed("It costs 42 dollars and 7 "));
        full.push_str(&r.feed("cents."));
        full.push_str(&r.finish());
        assert_eq!(full, "It costs 42 dollars and 7 cents.");
    }

    #[test]
    fn restorer_mangled_invalid_index_stays_literal() {
        // 编号越界时原样保留
        let mut r = Restorer::new(vec!["RAG".into()]);
        let mut full = String::new();
        full.push_str(&r.feed("weird 9 \u{27E7} case"));
        full.push_str(&r.finish());
        assert_eq!(full, "weird 9 \u{27E7} case");
    }
}
