use crate::config::Config;
#[cfg(test)]
use crate::models::response::Review;
use serde_json::json;
use std::time::Duration;
pub const NO_KEY: &str = "DeepSeek API Key 未配置，请在 .env 中填写后重新测试 AI 分析。";

#[derive(Debug)]
pub enum Failure {
    Configuration(String),
    Temporary(String),
    Output(String),
}
impl Failure {
    pub fn message(&self) -> &str {
        match self {
            Self::Configuration(s) | Self::Temporary(s) | Self::Output(s) => s,
        }
    }
}
impl From<&str> for Failure {
    fn from(s: &str) -> Self {
        Self::Configuration(s.into())
    }
}
pub async fn request(
    config: &Config,
    prompt: &str,
    input: &serde_json::Value,
) -> Result<serde_json::Value, Failure> {
    let key = config.api_key.as_ref().ok_or(NO_KEY)?;
    let url = reqwest::Url::parse(&format!(
        "{}/chat/completions",
        config.base_url.trim_end_matches('/')
    ))
    .map_err(|_| "DEEPSEEK_BASE_URL 格式错误")?;
    if url.scheme() != "https" && !matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "::1"))
    {
        return Err("DeepSeek 地址必须使用 HTTPS（本机测试除外）".into());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "HTTP 客户端初始化失败")?;
    let mut response = client
        .post(url)
        .bearer_auth(key)
        .json(&json!({
            "model": config.model,
            "messages": [
                {"role":"system","content":prompt},
                {"role":"user","content":input.to_string()}
            ],
            "response_format":{"type":"json_object"}, "thinking":{"type":"disabled"},
            "max_tokens":4096, "stream":false
        }))
        .send()
        .await
        .map_err(|e| {
            Failure::Temporary(
                (if e.is_timeout() {
                    "DeepSeek 请求超时"
                } else {
                    "DeepSeek 连接失败"
                })
                .into(),
            )
        })?;
    let status = response.status();
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| Failure::Temporary("读取 DeepSeek 响应失败或超时".into()))?
    {
        if body.len() + chunk.len() > 512 * 1024 {
            return Err(Failure::Output("DeepSeek 响应过长".into()));
        }
        body.extend_from_slice(&chunk);
    }
    if !status.is_success() {
        let message = api_error(status.as_u16(), &body, key);
        return Err(
            if status.is_server_error() || matches!(status.as_u16(), 408 | 429) {
                Failure::Temporary(message)
            } else if matches!(status.as_u16(), 400 | 413 | 422) {
                Failure::Output(message)
            } else {
                Failure::Configuration(message)
            },
        );
    }
    decode(&body).map_err(Failure::Output)
}

// Never expose a server-reflected credential in the API response, report, or logs.
fn redact(value: &str, key: &str) -> String {
    let safe = if key.is_empty() {
        value.to_owned()
    } else {
        value.replace(key, "[REDACTED]")
    };
    // Providers can return a masked key suffix instead of the full credential.
    let safe = match regex::Regex::new(r"(?i)(api[_ -]?key\s*[:=]\s*|bearer\s+)[^\s,;]+") {
        Ok(pattern) => pattern.replace_all(&safe, "${1}[REDACTED]").into_owned(),
        Err(_) => "[错误详情已隐藏]".into(),
    };
    safe.chars().filter(|c| !c.is_control()).take(500).collect()
}

fn api_error(status: u16, body: &[u8], key: &str) -> String {
    let hint = match status {
        401 | 403 => "认证失败，请检查 API Key 和权限",
        402 => "余额不足",
        429 => "请求过于频繁，请稍后重试",
        _ => "请检查模型配置或稍后重试",
    };
    let envelope: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let detail = envelope["error"]["message"]
        .as_str()
        .map(|s| redact(s, key));
    match detail {
        Some(detail) => format!("DeepSeek HTTP {status}：{hint}；{detail}"),
        None => format!("DeepSeek HTTP {status}：{hint}（未返回结构化错误信息）"),
    }
}
#[cfg(test)]
pub fn parse_response(body: &[u8], source_files: &[(String, usize)]) -> Result<Review, String> {
    let review: Review = serde_json::from_value(decode(body)?).map_err(|_| "评分格式无效")?;
    review.validate(source_files)?;
    Ok(review)
}
fn decode(body: &[u8]) -> Result<serde_json::Value, String> {
    let envelope: serde_json::Value =
        serde_json::from_slice(body).map_err(|_| "DeepSeek 响应不是合法 JSON")?;
    if envelope["choices"][0]["finish_reason"] != "stop" {
        return Err("DeepSeek 输出未完整结束，请缩小源码或重试".into());
    }
    let content = envelope["choices"][0]["message"]["content"]
        .as_str()
        .ok_or("DeepSeek 响应缺少内容")?;
    let content = strip_json_fence(content)?;
    serde_json::from_str(content).map_err(|_| "模型未返回有效 JSON".into())
}

// Accept only a complete outer JSON fence; never extract JSON from arbitrary prose.
fn strip_json_fence(content: &str) -> Result<&str, String> {
    let content = content.trim();
    if !content.starts_with("```") {
        return Ok(content);
    }
    let (opening, rest) = content
        .split_once('\n')
        .ok_or("DeepSeek JSON 代码块格式不完整")?;
    if opening.trim() != "```" && !opening.trim().eq_ignore_ascii_case("```json") {
        return Err("DeepSeek JSON 代码块语言标记无效".into());
    }
    let (json, closing) = rest
        .rsplit_once('\n')
        .ok_or("DeepSeek JSON 代码块缺少结束标记")?;
    if closing.trim() != "```" {
        return Err("DeepSeek JSON 代码块缺少结束标记或包含额外文字".into());
    }
    Ok(json.trim())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample(total: u16) -> Vec<u8> {
        serde_json::to_vec(&json!({"choices":[{"finish_reason":"stop","message":{"content":json!({"total_score":total,"summary":"测试报告","scores":{"correctness":20,"memory_safety":20,"concurrency":20,"os_knowledge":20,"code_quality":20},"issues":[]}).to_string()}}]})).unwrap()
    }
    fn test_files() -> Vec<(String, usize)> {
        vec![("main.c".into(), 10)]
    }
    #[test]
    fn validates_model_output() {
        assert!(parse_response(&sample(100), &test_files()).is_ok());
        assert!(parse_response(&sample(82), &test_files()).is_err());
        assert!(parse_response(b"not json", &test_files()).is_err());
        assert!(parse_response(br#"{"choices":[]}"#, &test_files()).is_err());
    }

    #[test]
    fn accepts_complete_json_fences_and_preserves_content() {
        let mut envelope: serde_json::Value = serde_json::from_slice(&sample(100)).unwrap();
        let mut review: serde_json::Value = serde_json::from_str(
            envelope["choices"][0]["message"]["content"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        review["summary"] = json!("建议中的 ``` 标记必须保留");
        for (opening, newline) in [("```json", "\n"), ("```", "\n"), ("```JSON", "\r\n")] {
            envelope["choices"][0]["message"]["content"] =
                json!(format!("  {opening}{newline}{review}{newline}```  "));
            let parsed =
                parse_response(&serde_json::to_vec(&envelope).unwrap(), &test_files()).unwrap();
            assert_eq!(parsed.total_score, 100);
            assert_eq!(parsed.summary, "建议中的 ``` 标记必须保留");
        }
    }

    #[test]
    fn rejects_incomplete_fences_and_surrounding_prose() {
        let mut envelope: serde_json::Value = serde_json::from_slice(&sample(100)).unwrap();
        let content = envelope["choices"][0]["message"]["content"]
            .as_str()
            .unwrap()
            .to_owned();
        for invalid in [
            format!("```json\n{content}"),
            format!("```python\n{content}\n```"),
            format!("说明\n```json\n{content}\n```"),
            format!("```json\n{content}\n```\n额外文字"),
            format!("```json\n{content}\n```\n```json\n{content}\n```"),
        ] {
            envelope["choices"][0]["message"]["content"] = json!(invalid);
            assert!(
                parse_response(&serde_json::to_vec(&envelope).unwrap(), &test_files()).is_err()
            );
        }
    }

    #[test]
    fn rejects_invalid_content_enums_and_truncated_output() {
        let mut envelope: serde_json::Value = serde_json::from_slice(&sample(100)).unwrap();
        for content in ["not json", "```json\n{}\n```", ""] {
            envelope["choices"][0]["message"]["content"] = json!(content);
            assert!(
                parse_response(&serde_json::to_vec(&envelope).unwrap(), &test_files()).is_err()
            );
        }
        let mut review: serde_json::Value = serde_json::from_str(
            serde_json::from_slice::<serde_json::Value>(&sample(100)).unwrap()["choices"][0]
                ["message"]["content"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        review["issues"] = json!([{"file":"main.c","line":3,"severity":"high","source":"clang","title":"空指针","explanation":"指针为空","os_knowledge":"内存安全","suggestion":"检查指针"}]);
        for (field, value) in [("severity", "critical"), ("source", "unknown")] {
            let mut invalid = review.clone();
            invalid["issues"][0][field] = json!(value);
            envelope["choices"][0]["message"]["content"] = json!(invalid.to_string());
            assert!(
                parse_response(&serde_json::to_vec(&envelope).unwrap(), &test_files()).is_err()
            );
        }
        envelope["choices"][0]["message"]["content"] = json!(review.to_string());
        assert!(parse_response(&serde_json::to_vec(&envelope).unwrap(), &test_files()).is_ok());
        envelope["choices"][0]["finish_reason"] = json!("length");
        assert!(parse_response(&serde_json::to_vec(&envelope).unwrap(), &test_files()).is_err());
    }

    #[test]
    fn http_errors_keep_status_and_redact_credentials() {
        let key = "local-test-secret";
        let body = json!({"error":{"message":format!("Invalid API key: {key}")}});
        let message = api_error(401, &serde_json::to_vec(&body).unwrap(), key);
        assert!(message.contains("HTTP 401"));
        assert!(message.contains("[REDACTED]"));
        assert!(!message.contains(key));
        let masked = api_error(
            401,
            br#"{"error":{"message":"Your api key: ****demo is invalid"}}"#,
            key,
        );
        assert!(!masked.contains("****demo"));
        assert!(masked.contains("[REDACTED]"));
        assert!(api_error(503, b"<html>unavailable</html>", key).contains("HTTP 503"));
        assert!(
            api_error(400, br#"{"error":{"message":"Model Not Exist"}}"#, key)
                .contains("Model Not Exist")
        );
    }
}
