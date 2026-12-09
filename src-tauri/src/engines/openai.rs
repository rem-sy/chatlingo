use super::{glossary_prompt_block, system_prompt, ChunkStream, TranslateParams};
use crate::config::ApiFormat;
use futures_util::StreamExt;
use reqwest::Client;
use serde_json::{json, Value};
use std::time::Duration;

pub struct OpenAiCompatEngine {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub api_format: ApiFormat,
    client: Client,
}

impl OpenAiCompatEngine {
    pub fn new(base_url: String, api_key: String, model: String, api_format: ApiFormat) -> Self {
        Self {
            base_url,
            api_key,
            model,
            api_format,
            client: Client::builder()
                .timeout(Duration::from_secs(120))
                .connect_timeout(Duration::from_secs(15))
                .build()
                .expect("reqwest client"),
        }
    }

    fn clone_shallow(&self) -> Self {
        Self {
            base_url: self.base_url.clone(),
            api_key: self.api_key.clone(),
            model: self.model.clone(),
            api_format: self.api_format,
            client: self.client.clone(),
        }
    }

    pub async fn quick_check(&self) -> Result<(), String> {
        match self.api_format {
            // Anthropic 无 OpenAI 兼容 /models；用 GET {base}/v1/models（官方支持）验连通与 Key
            ApiFormat::AnthropicMessages => {
                let url = format!("{}/v1/models", self.base_url.trim_end_matches('/'));
                let resp = self
                    .client
                    .get(&url)
                    .header("x-api-key", &self.api_key)
                    .header("anthropic-version", "2023-06-01")
                    .send()
                    .await
                    .map_err(|e| format!("网络错误: {e}"))?;
                let status = resp.status();
                if !status.is_success() {
                    let body = resp.text().await.unwrap_or_default();
                    return Err(format!("HTTP {status}: {}", truncate(&body, 200)));
                }
                Ok(())
            }
            // completions / responses 格式均有 GET /models
            _ => {
                let url = format!("{}/models", self.base_url.trim_end_matches('/'));
                let resp = self
                    .client
                    .get(&url)
                    .bearer_auth(&self.api_key)
                    .send()
                    .await
                    .map_err(|e| format!("网络错误: {e}"))?;
                let status = resp.status();
                if !status.is_success() {
                    let body = resp.text().await.unwrap_or_default();
                    return Err(format!("HTTP {status}: {}", truncate(&body, 200)));
                }
                Ok(())
            }
        }
    }

    /// 拉取模型 ID 列表（按字母序）；anthropic 格式不支持（UI 已禁用入口）
    pub async fn list_model_ids(&self) -> Result<Vec<String>, String> {
        if matches!(self.api_format, ApiFormat::AnthropicMessages) {
            return Err("anthropic-messages 格式不支持获取模型列表，请参考渠道文档手动填写".into());
        }
        let url = format!("{}/models", self.base_url.trim_end_matches('/'));
        let resp = self
            .client
            .get(&url)
            .bearer_auth(&self.api_key)
            .send()
            .await
            .map_err(|e| format!("网络错误: {e}"))?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!("HTTP {status}: {}", truncate(&body, 200)));
        }
        let v: serde_json::Value =
            serde_json::from_str(&body).map_err(|e| format!("响应解析失败: {e}"))?;
        let mut ids: Vec<String> = v
            .as_object()
            .and_then(|o| o.get("data"))
            .and_then(|d| d.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m.get("id").and_then(|i| i.as_str()))
                    .map(|s| s.to_string())
                    .collect()
            })
            .unwrap_or_default();
        ids.sort();
        Ok(ids)
    }

    /// 按格式构造（url, 请求体, 是否走 anthropic 头）
    fn build_request(&self, prompt: &str, text: &str) -> (String, Value, bool) {
        match self.api_format {
            ApiFormat::OpenaiCompletions => {
                let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
                let body = json!({
                    "model": self.model,
                    "stream": true,
                    "temperature": 0.2,
                    "messages": [
                        { "role": "system", "content": prompt },
                        { "role": "user", "content": text }
                    ]
                });
                (url, body, false)
            }
            ApiFormat::OpenaiResponses => {
                let url = format!("{}/responses", self.base_url.trim_end_matches('/'));
                let body = json!({
                    "model": self.model,
                    "stream": true,
                    "temperature": 0.2,
                    "instructions": prompt,
                    "input": [ { "role": "user", "content": text } ]
                });
                (url, body, false)
            }
            ApiFormat::AnthropicMessages => {
                // system prompt（含术语注入）走顶层 system 字段
                let url = format!("{}/v1/messages", self.base_url.trim_end_matches('/'));
                let body = json!({
                    "model": self.model,
                    "stream": true,
                    "max_tokens": 8192,
                    "temperature": 0.2,
                    "system": prompt,
                    "messages": [ { "role": "user", "content": text } ]
                });
                (url, body, true)
            }
        }
    }

    /// 按格式解析一条 SSE data JSON，返回 (delta, done, error)
    fn parse_delta(&self, v: &Value) -> (String, bool, Option<String>) {
        match self.api_format {
            ApiFormat::OpenaiCompletions => {
                let delta = v
                    .pointer("/choices/0/delta/content")
                    .and_then(|c| c.as_str())
                    .unwrap_or("");
                (delta.to_string(), false, None)
            }
            ApiFormat::OpenaiResponses => {
                match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                    "response.output_text.delta" => {
                        (v.get("delta").and_then(|d| d.as_str()).unwrap_or("").to_string(), false, None)
                    }
                    "response.completed" => (String::new(), true, None),
                    "response.failed" | "error" => {
                        let msg = v
                            .pointer("/response/error/message")
                            .or_else(|| v.get("message"))
                            .and_then(|m| m.as_str())
                            .unwrap_or("渠道返回错误");
                        (String::new(), true, Some(msg.to_string()))
                    }
                    _ => (String::new(), false, None),
                }
            }
            ApiFormat::AnthropicMessages => {
                match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                    "content_block_delta" => {
                        let delta = v
                            .pointer("/delta/text")
                            .and_then(|t| t.as_str())
                            .unwrap_or("");
                        (delta.to_string(), false, None)
                    }
                    "message_stop" => (String::new(), true, None),
                    "error" => {
                        let msg = v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or("渠道返回错误");
                        (String::new(), true, Some(msg.to_string()))
                    }
                    _ => (String::new(), false, None),
                }
            }
        }
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.len() > n {
        format!("{}…", &s[..n])
    } else {
        s.to_string()
    }
}

/// 从字节缓冲中取出所有以 \n 结尾的完整行（含换行前的最后一段），
/// 保留未完成的尾部（可能含跨分块的 UTF-8 多字节字符前半）。
/// UTF-8 续字节范围是 0x80-0xBF，不含 0x0A，因此在 \n 处切分不会截断多字节字符。
fn drain_complete_lines(buf: &mut Vec<u8>) -> Vec<String> {
    let mut out = Vec::new();
    while let Some(pos) = buf.iter().rposition(|&b| b == b'\n') {
        let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
        for line in String::from_utf8_lossy(&line_bytes).lines() {
            out.push(line.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{drain_complete_lines, OpenAiCompatEngine};
    use crate::config::ApiFormat;
    use crate::engines::{Direction, TranslateParams, TranslationEngine};
    use crate::markers;

    /// 占位符 ⟦⟧ 与中文被网络分块从字节中间切开时，解码结果必须无损。
    #[test]
    fn sse_lines_survive_utf8_split_across_chunks() {
        let payload = b"data: {\"choices\":[{\"delta\":{\"content\":\"\xe2\x9f\xa61\xe2\x9f\xa7\xef\xbc\x8c\xe6\x8a\x8a\xe2\x9f\xa62\xe2\x9f\xa7\"}}]}\n\n";
        for split in 1..payload.len() {
            let mut buf = Vec::new();
            buf.extend_from_slice(&payload[..split]);
            let mut lines = drain_complete_lines(&mut buf);
            buf.extend_from_slice(&payload[split..]);
            lines.extend(drain_complete_lines(&mut buf));
            let joined = lines.join("");
            assert!(joined.contains("\u{27E6}1\u{27E7}"), "split={split}: {joined:?}");
            assert!(joined.contains("\u{27E6}2\u{27E7}"), "split={split}: {joined:?}");
            assert!(joined.contains("把"), "split={split}: {joined:?}");
            assert!(!joined.contains('\u{FFFD}'), "split={split}: {joined:?}");
        }
    }

    /// 端到端（需要网络与本机已配置 API key）：多个 ⟦n⟧ 占位符经真实流式 SSE
    /// 全部无损还原。默认忽略，`cargo test -- --ignored` 手动运行。
    #[tokio::test]
    #[ignore]
    async fn e2e_real_engine_preserves_all_placeholders() {
        let mut paths = vec![
            std::path::PathBuf::from("D:/hobby/产物/chatlingo/v0.2.6/data/config.json"),
            dirs_home().join("AppData/Roaming/com.remsy.chatlingo/config.json"),
        ];
        paths.retain(|p| p.exists());
        let path = paths.first().expect("no local config found").clone();
        let cfg: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let engine_cfg = &cfg["engine"];
        let engine = OpenAiCompatEngine::new(
            engine_cfg["baseUrl"].as_str().unwrap().to_string(),
            engine_cfg["apiKey"].as_str().unwrap().to_string(),
            engine_cfg["model"].as_str().unwrap().to_string(),
            serde_json::from_value(engine_cfg["apiFormat"].clone()).unwrap_or(ApiFormat::OpenaiCompletions),
        );
        let (masked, marks) = markers::mask(
            "把[[智能体平台临时凭证]]按钮放到功能入口页的右上角，删掉右上角的[[上游赋能 · 案件分析平台]]，然后把[[退出分析平台]]按钮改成\u{201C}退出AI研判\u{201D}。",
        );
        assert_eq!(marks.len(), 3);
        let params = TranslateParams {
            text: masked,
            target_lang: "en".into(),
            direction: Direction::Input,
            glossary: vec![],
            glossary_id: None,
            source_lang: None,
        };
        let mut stream = engine.translate_stream(params);
        let mut full = String::new();
        let mut restorer = markers::Restorer::new(marks.clone());
        while let Some(item) = futures_util::StreamExt::next(&mut stream).await {
            match item {
                Ok(chunk) => full.push_str(&restorer.feed(&chunk)),
                Err(e) => panic!("engine error: {e}"),
            }
        }
        full.push_str(&restorer.finish());
        eprintln!("e2e translated: {full}");
        assert!(!full.contains('\u{FFFD}'), "broken utf8: {full:?}");
        assert!(!full.contains('\u{27E6}'), "unrestored placeholder: {full:?}");
        assert!(!full.contains('\u{27E7}'), "unrestored placeholder: {full:?}");
        for m in &marks {
            assert!(full.contains(m.as_str()), "missing restored mark {m:?}: {full:?}");
        }
    }

    fn dirs_home() -> std::path::PathBuf {
        std::env::var("USERPROFILE").map(std::path::PathBuf::from).unwrap_or_default()
    }
}

impl super::TranslationEngine for OpenAiCompatEngine {
    fn translate_stream(&self, params: TranslateParams) -> ChunkStream {
        let engine = self.clone_shallow();
        let prompt = system_prompt(params.direction, &params.target_lang);
        let prompt = format!("{prompt}{}", glossary_prompt_block(&params.glossary));
        Box::pin(async_stream::stream! {
            let (url, body, is_anthropic) = engine.build_request(&prompt, &params.text);
            let mut attempt = 0;
            let resp = loop {
                attempt += 1;
                let mut req = engine.client.post(&url);
                req = if is_anthropic {
                    req.header("x-api-key", &engine.api_key)
                        .header("anthropic-version", "2023-06-01")
                } else {
                    req.bearer_auth(&engine.api_key)
                };
                match req
                    .header("User-Agent", "ChatLingo/1.1")
                    .json(&body)
                    .send()
                    .await
                {
                    Ok(r) => {
                        // 网关偶发 401/5xx：自动重试一次
                        let s = r.status();
                        if attempt < 2 && (s.as_u16() == 401 || s.is_server_error()) {
                            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
                            continue;
                        }
                        break r;
                    }
                    Err(e) => {
                        if attempt < 2 {
                            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
                            continue;
                        }
                        yield Err(format!("网络错误: {e}"));
                        return;
                    }
                }
            };
            let status = resp.status();
            if !status.is_success() {
                let text = resp.text().await.unwrap_or_default();
                yield Err(format!("HTTP {status}: {}", truncate(&text, 300)));
                return;
            }
            let mut stream = resp.bytes_stream();
            // 字节缓冲：UTF-8 多字节字符（⟦⟧、中文等）可能被网络分块从字节中间切开，
            // 逐块 from_utf8_lossy 会产生 U+FFFD 乱码导致占位符还原失败。
            // 只在换行边界解码——UTF-8 续字节（0x80-0xBF）不含 0x0A，换行处切分绝对安全。
            let mut buf: Vec<u8> = Vec::new();
            loop {
                match stream.next().await {
                    Some(Ok(bytes)) => {
                        buf.extend_from_slice(&bytes);
                        for line in drain_complete_lines(&mut buf) {
                                let line = line.trim();
                                if !line.starts_with("data:") {
                                    continue;
                                }
                                let data = line["data:".len()..].trim();
                                if data == "[DONE]" {
                                    return;
                                }
                                let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
                                let (delta, done, err) = engine.parse_delta(&v);
                                if let Some(e) = err {
                                    yield Err(e);
                                    return;
                                }
                                if !delta.is_empty() {
                                    yield Ok(delta);
                                }
                                if done {
                                    return;
                                }
                        }
                    }
                    Some(Err(e)) => {
                        yield Err(format!("流中断: {e}"));
                        return;
                    }
                    None => return,
                }
            }
        })
    }
}
