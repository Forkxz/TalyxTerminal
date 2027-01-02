//! Transport-free metadata and explicit original provider settings intents.
//! Presets mirror modules/agent/frontend/settings/modelInfo.ts exactly.
//! No provider transport, secret lookup or automatic test here.
use serde_json::{Value, json};
pub const PROVIDERS: &[&str] = &[
    "openrouter",
    "alibaba",
    "anthropic",
    "openai",
    "google",
    "deepseek",
    "xai",
    "moonshotai",
    "zhipuai",
];
pub fn native_search(provider: &str) -> bool {
    matches!(provider, "openai" | "anthropic" | "google" | "xai")
}
pub fn official(
    provider: &str,
    site: Option<&str>,
) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match (provider, site) {
        ("openrouter", None) => ("OpenRouter", "openai", "https://openrouter.ai/api/v1"),
        ("alibaba", Some("domestic")) => (
            "Qwen · China",
            "openai",
            "https://dashscope.aliyuncs.com/compatible-mode/v1",
        ),
        ("alibaba", Some("international")) => (
            "Qwen · International",
            "openai",
            "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        ),
        ("anthropic", None) => ("Anthropic", "anthropic", "https://api.anthropic.com"),
        ("openai", None) => ("OpenAI", "openai", "https://api.openai.com/v1"),
        ("google", None) => (
            "Google",
            "google",
            "https://generativelanguage.googleapis.com",
        ),
        ("deepseek", None) => ("DeepSeek", "openai", "https://api.deepseek.com"),
        ("xai", None) => ("xAI", "openai", "https://api.x.ai/v1"),
        ("moonshotai", Some("domestic")) => {
            ("Kimi · China", "openai", "https://api.moonshot.cn/v1")
        }
        ("moonshotai", Some("international")) => (
            "Kimi · International",
            "openai",
            "https://api.moonshot.ai/v1",
        ),
        ("zhipuai", Some("domestic")) => (
            "Zhipu · China",
            "openai",
            "https://open.bigmodel.cn/api/paas/v4",
        ),
        ("zhipuai", Some("international")) => (
            "Zhipu · International",
            "openai",
            "https://api.z.ai/api/paas/v4",
        ),
        _ => return None,
    })
}
pub fn site_required(provider: &str) -> bool {
    matches!(provider, "alibaba" | "moonshotai" | "zhipuai")
}
pub(crate) fn slug(value: &str) -> String {
    let mut result = String::new();
    for c in value.to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            result.push(c)
        } else if !result.is_empty() && !result.ends_with('-') {
            result.push('-')
        }
    }
    result.trim_matches('-').chars().take(120).collect()
}
pub(crate) fn valid_base(base: &str) -> bool {
    url::Url::parse(base).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
    })
}
#[derive(Clone, Debug, Default)]
pub struct ModelEditDraft {
    pub id: String,
    pub expected: Value,
    pub window: String,
    pub output: String,
    pub tools: Option<bool>,
    pub images: Option<bool>,
    pub pdf: Option<bool>,
    pub input_price: String,
    pub output_price: String,
    pub cache_read: String,
    pub cache_write: String,
    pub multiplier: String,
    pub show_price: bool,
    pub search_mode: String,
}
fn strval(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").into()
}
fn number(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_u64)
        .map(|u| u.to_string())
        .unwrap_or_default()
}
impl ModelEditDraft {
    pub fn from_model(model: &Value) -> Option<Self> {
        let expected = model.get("overrides")?.clone();
        if !expected.is_object() {
            return None;
        }
        let price = expected.get("price").unwrap_or(&Value::Null);
        Some(Self {
            id: model.get("id")?.as_str()?.into(),
            window: number(&expected, "contextWindow"),
            output: number(&expected, "maxOutputTokens"),
            tools: expected.get("tools").and_then(Value::as_bool),
            images: expected.get("images").and_then(Value::as_bool),
            pdf: expected.get("pdf").and_then(Value::as_bool),
            input_price: strval(price, "input"),
            output_price: strval(price, "output"),
            cache_read: strval(price, "cache_read"),
            cache_write: strval(price, "cache_write"),
            multiplier: strval(&expected, "priceMultiplier"),
            show_price: expected.get("showPrice").and_then(Value::as_bool) == Some(true),
            search_mode: strval(model, "searchMode"),
            expected,
        })
    }
    pub(crate) fn changes(&self) -> Option<Value> {
        fn number(s: &str) -> Option<Value> {
            if s.trim().is_empty() {
                Some(Value::Null)
            } else {
                let n = s.trim().parse::<u64>().ok()?;
                if n > 0 { Some(json!(n)) } else { None }
            }
        }
        if !matches!(self.search_mode.as_str(), "provider" | "talyx") {
            return None;
        }
        let input = self.input_price.trim();
        let output = self.output_price.trim();
        if input.is_empty() != output.is_empty() {
            return None;
        }
        let mut price = if input.is_empty() {
            Value::Null
        } else {
            json!({"input":input,"output":output,"version":"user","currency":"USD"})
        };
        if !price.is_null() {
            for (key, value) in [
                ("cache_read", &self.cache_read),
                ("cache_write", &self.cache_write),
            ] {
                if !value.trim().is_empty() {
                    price[key] = json!(value.trim());
                }
            }
        }
        Some(
            json!({"contextWindow":number(&self.window)?,"maxOutputTokens":number(&self.output)?,"tools":self.tools,"images":self.images,"pdf":self.pdf,"price":price,"priceMultiplier":if self.multiplier.trim().is_empty(){"1"}else{self.multiplier.trim()},"showPrice":self.show_price,"searchMode":self.search_mode}),
        )
    }
}
