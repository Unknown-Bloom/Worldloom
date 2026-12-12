//! 结构化输出契约层（PLAN §11 的核心价值）。
//!
//! 职责：本地 JSON Schema 子集校验、首个平衡 JSON 块提取、尾部内容拒绝、
//! 以及「请求 → 校验 → 回灌自愈 → 平衡块兜底 → 标记 degraded / RepairExhausted」循环。
//!
//! 反直觉但正确的取舍：
//! - **绝不静默降级**：请求了 `JsonSchema` 但 Provider 不具备该能力时直接报错，
//!   而不是偷偷改发 `JsonObject` 把兼容问题掩盖掉（源码注释明确要求原样暴露）。
//! - **拒绝尾部多余内容**：模型常输出「JSON + 一句解释」，首轮严格解析应当失败并进入
//!   自愈或兜底，而不是把脏文本当合法结果。

use std::collections::HashSet;

use regex::Regex;
use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::error::LlmError;
use crate::provider::LlmProvider;
use crate::types::{Message, ResponseFormat, Role, Usage};

/// 默认自愈次数（首次请求之外最多再修 2 次）。
pub const DEFAULT_MAX_REPAIRS: u32 = 2;

/// 单条 schema 违约信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaError {
    /// 出错位置，形如 `$.facts[2].predicate`。
    pub path: String,
    /// 机器可读的错误码，如 `type` / `required` / `enum`。
    pub code: String,
    /// 期望内容描述。
    pub expected: String,
    /// 实际内容描述（已截断）。
    pub actual: String,
}

/// 按 JSON Schema 子集校验 `instance`。
///
/// 支持：`type`（可为数组）、`properties`、`required`、`additionalProperties`（bool 或
/// schema）、`items`、`enum`、`minimum` / `maximum`、`minLength` / `maxLength`、
/// `minItems` / `maxItems`、`pattern`。未知关键字忽略（向前兼容）；`$ref` 不支持并显式报错。
pub fn validate(
    schema: &serde_json::Value,
    instance: &serde_json::Value,
) -> Result<(), Vec<SchemaError>> {
    let mut errors = Vec::new();
    validate_at(schema, instance, "$", &mut errors);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn validate_at(
    schema: &serde_json::Value,
    instance: &serde_json::Value,
    path: &str,
    errors: &mut Vec<SchemaError>,
) {
    let Some(obj) = schema.as_object() else {
        // 非对象 schema（如 bool）在本子集里视为无约束。
        return;
    };

    if obj.contains_key("$ref") {
        errors.push(SchemaError {
            path: path.to_string(),
            code: "ref_unsupported".to_string(),
            expected: "schema without $ref".to_string(),
            actual: "$ref present".to_string(),
        });
        return;
    }

    if let Some(ty) = obj.get("type") {
        if !type_matches(ty, instance) {
            errors.push(SchemaError {
                path: path.to_string(),
                code: "type".to_string(),
                expected: describe_type(ty),
                actual: describe_value(instance),
            });
            // 类型不符时再深入校验只会产生噪音，直接返回。
            return;
        }
    }

    if let Some(allowed) = obj.get("enum").and_then(|e| e.as_array()) {
        if !allowed.iter().any(|v| v == instance) {
            errors.push(SchemaError {
                path: path.to_string(),
                code: "enum".to_string(),
                expected: format!("one of {allowed:?}"),
                actual: describe_value(instance),
            });
        }
    }

    match instance {
        serde_json::Value::Object(map) => validate_object(obj, map, path, errors),
        serde_json::Value::Array(arr) => validate_array(obj, arr, path, errors),
        serde_json::Value::String(s) => validate_string(obj, s, path, errors),
        serde_json::Value::Number(n) => validate_number(obj, n, path, errors),
        _ => {}
    }
}

fn validate_object(
    obj: &serde_json::Map<String, serde_json::Value>,
    map: &serde_json::Map<String, serde_json::Value>,
    path: &str,
    errors: &mut Vec<SchemaError>,
) {
    let props = obj.get("properties").and_then(|p| p.as_object());
    if let Some(props) = props {
        for (key, sub) in props {
            if let Some(value) = map.get(key) {
                validate_at(sub, value, &child(path, key), errors);
            }
        }
    }

    if let Some(required) = obj.get("required").and_then(|r| r.as_array()) {
        for name in required.iter().filter_map(|v| v.as_str()) {
            if !map.contains_key(name) {
                errors.push(SchemaError {
                    path: child(path, name),
                    code: "required".to_string(),
                    expected: format!("required property '{name}'"),
                    actual: "missing".to_string(),
                });
            }
        }
    }

    if let Some(additional) = obj.get("additionalProperties") {
        let known: HashSet<&str> = props
            .map(|p| p.keys().map(String::as_str).collect())
            .unwrap_or_default();
        for (key, value) in map {
            if known.contains(key.as_str()) {
                continue;
            }
            match additional {
                serde_json::Value::Bool(false) => errors.push(SchemaError {
                    path: child(path, key),
                    code: "additionalProperties".to_string(),
                    expected: "no additional properties".to_string(),
                    actual: format!("property '{key}'"),
                }),
                serde_json::Value::Bool(true) => {}
                other => validate_at(other, value, &child(path, key), errors),
            }
        }
    }
}

fn validate_array(
    obj: &serde_json::Map<String, serde_json::Value>,
    arr: &[serde_json::Value],
    path: &str,
    errors: &mut Vec<SchemaError>,
) {
    if let Some(items) = obj.get("items") {
        match items {
            serde_json::Value::Array(schemas) => {
                for (i, sub) in schemas.iter().enumerate() {
                    if let Some(value) = arr.get(i) {
                        validate_at(sub, value, &index(path, i), errors);
                    }
                }
            }
            other => {
                for (i, value) in arr.iter().enumerate() {
                    validate_at(other, value, &index(path, i), errors);
                }
            }
        }
    }
    if let Some(min) = obj.get("minItems").and_then(|v| v.as_u64()) {
        if (arr.len() as u64) < min {
            errors.push(count_error(
                path,
                "minItems",
                format!("at least {min} items"),
                arr.len(),
            ));
        }
    }
    if let Some(max) = obj.get("maxItems").and_then(|v| v.as_u64()) {
        if (arr.len() as u64) > max {
            errors.push(count_error(
                path,
                "maxItems",
                format!("at most {max} items"),
                arr.len(),
            ));
        }
    }
}

fn validate_string(
    obj: &serde_json::Map<String, serde_json::Value>,
    s: &str,
    path: &str,
    errors: &mut Vec<SchemaError>,
) {
    let len = s.chars().count() as u64;
    if let Some(min) = obj.get("minLength").and_then(|v| v.as_u64()) {
        if len < min {
            errors.push(count_error(
                path,
                "minLength",
                format!("at least {min} chars"),
                len as usize,
            ));
        }
    }
    if let Some(max) = obj.get("maxLength").and_then(|v| v.as_u64()) {
        if len > max {
            errors.push(count_error(
                path,
                "maxLength",
                format!("at most {max} chars"),
                len as usize,
            ));
        }
    }
    if let Some(pattern) = obj.get("pattern").and_then(|v| v.as_str()) {
        match Regex::new(pattern) {
            Ok(re) => {
                if !re.is_match(s) {
                    errors.push(SchemaError {
                        path: path.to_string(),
                        code: "pattern".to_string(),
                        expected: format!("match /{pattern}/"),
                        actual: describe_value(&serde_json::Value::String(s.to_string())),
                    });
                }
            }
            Err(e) => errors.push(SchemaError {
                path: path.to_string(),
                code: "pattern_invalid".to_string(),
                expected: format!("valid regex /{pattern}/"),
                actual: e.to_string(),
            }),
        }
    }
}

fn validate_number(
    obj: &serde_json::Map<String, serde_json::Value>,
    n: &serde_json::Number,
    path: &str,
    errors: &mut Vec<SchemaError>,
) {
    let Some(value) = n.as_f64() else {
        return;
    };
    if let Some(min) = obj.get("minimum").and_then(|v| v.as_f64()) {
        if value < min {
            errors.push(SchemaError {
                path: path.to_string(),
                code: "minimum".to_string(),
                expected: format!(">= {min}"),
                actual: value.to_string(),
            });
        }
    }
    if let Some(max) = obj.get("maximum").and_then(|v| v.as_f64()) {
        if value > max {
            errors.push(SchemaError {
                path: path.to_string(),
                code: "maximum".to_string(),
                expected: format!("<= {max}"),
                actual: value.to_string(),
            });
        }
    }
}

fn count_error(path: &str, code: &str, expected: String, actual: usize) -> SchemaError {
    SchemaError {
        path: path.to_string(),
        code: code.to_string(),
        expected,
        actual: actual.to_string(),
    }
}

fn type_matches(expected: &serde_json::Value, instance: &serde_json::Value) -> bool {
    if let Some(name) = expected.as_str() {
        return match_name(name, instance);
    }
    if let Some(arr) = expected.as_array() {
        return arr
            .iter()
            .filter_map(|v| v.as_str())
            .any(|name| match_name(name, instance));
    }
    true
}

fn match_name(name: &str, instance: &serde_json::Value) -> bool {
    match name {
        "object" => instance.is_object(),
        "array" => instance.is_array(),
        "string" => instance.is_string(),
        "integer" => instance.is_i64() || instance.is_u64(),
        "number" => instance.is_number(),
        "boolean" => instance.is_boolean(),
        "null" => instance.is_null(),
        // 未知类型名向前兼容，视为满足。
        _ => true,
    }
}

fn describe_type(ty: &serde_json::Value) -> String {
    match ty {
        serde_json::Value::String(s) => format!("type {s}"),
        serde_json::Value::Array(a) => {
            let names: Vec<&str> = a.iter().filter_map(|v| v.as_str()).collect();
            format!("one of types [{}]", names.join(", "))
        }
        _ => "unknown type".to_string(),
    }
}

fn describe_value(value: &serde_json::Value) -> String {
    let text = match value {
        serde_json::Value::String(s) => format!("\"{s}\""),
        other => other.to_string(),
    };
    truncate_chars(&text, 80)
}

fn child(path: &str, key: &str) -> String {
    if is_identifier(key) {
        format!("{path}.{key}")
    } else {
        format!("{path}[{}]", serde_json::Value::String(key.to_string()))
    }
}

fn index(path: &str, i: usize) -> String {
    format!("{path}[{i}]")
}

fn is_identifier(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect()
}

/// 提取首个平衡的 JSON 块（`{...}` 或 `[...]`）。
///
/// 正确处理：markdown ```json 围栏、前后解释文字、字符串内的 `{` `}`、`\"` 转义、嵌套数组。
pub fn extract_json_block(raw: &str) -> Option<String> {
    let start = raw.char_indices().find(|(_, c)| *c == '{' || *c == '[')?.0;
    let mut depth: i32 = 0;
    let mut in_string = false;
    let mut escaped = false;
    for (offset, ch) in raw[start..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' | '[' => depth += 1,
            '}' | ']' => {
                depth -= 1;
                if depth == 0 {
                    let end = start + offset + ch.len_utf8();
                    return Some(raw[start..end].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

/// 确保 `raw` 是「一个完整 JSON + 仅空白」。若 JSON 后还有解释文字则拒绝。
pub fn ensure_no_trailing(raw: &str) -> Result<(), String> {
    let mut de = serde_json::Deserializer::from_str(raw);
    serde_json::Value::deserialize(&mut de).map_err(|e| e.to_string())?;
    de.end()
        .map_err(|e| format!("trailing content after JSON: {e}"))
}

/// 带 schema 的补全请求。
#[derive(Debug, Clone)]
pub struct JsonRequest {
    /// 底层补全请求。
    pub completion: crate::types::CompletionRequest,
    /// 期望满足的 schema。
    pub schema: serde_json::Value,
    /// 首次失败后最多允许的修复次数（默认 [`DEFAULT_MAX_REPAIRS`]）。
    pub max_repairs: u32,
    /// 输出被截断时，预算最多抬到多少 token（默认 16384）。
    /// 用户可以在设置里调高；0 表示不额外抬高。
    pub max_tokens_ceiling: u32,
}

impl JsonRequest {
    /// 使用默认修复次数构造。
    pub fn new(completion: crate::types::CompletionRequest, schema: serde_json::Value) -> Self {
        Self {
            completion,
            schema,
            max_repairs: DEFAULT_MAX_REPAIRS,
            max_tokens_ceiling: 16_384,
        }
    }
}

/// 带 schema 的补全结果。
#[derive(Debug, Clone)]
pub struct JsonResponse {
    /// 通过校验的 JSON 值。
    pub value: serde_json::Value,
    /// 最后一次模型原始输出。
    pub raw: String,
    /// 各次调用的 token 用量累计。
    pub usage: Usage,
    /// 实际执行的修复次数。
    pub repairs: u32,
    /// 是否走了「首个平衡块兜底」（严格解析失败但兜底通过）。
    pub degraded: bool,
    /// 各次尝试里模型返回的思考内容（已拼接）。
    pub reasoning: String,
    /// 各次尝试累计命中的 prompt 缓存 token。
    pub cache_hit_tokens: u32,
    /// 各次尝试累计未命中的 prompt token。
    pub cache_miss_tokens: u32,
}

/// 执行带 schema 校验与自愈的补全。
///
/// 流程：首次请求 → 解析/校验 → 失败则回灌 `{code,path,actual,expected}` 重试（≤`max_repairs`）
/// → 仍失败则对最后一次原文取首个平衡块再校验 → 通过标记 `degraded`，否则 `RepairExhausted`。
pub async fn complete_json(
    provider: &dyn LlmProvider,
    req: JsonRequest,
) -> Result<JsonResponse, LlmError> {
    complete_json_streaming(provider, req, &|_| {}).await
}

/// 与 [`complete_json`] 相同，但把流式 reasoning/content 增量实时回调出去。
pub async fn complete_json_streaming(
    provider: &dyn LlmProvider,
    req: JsonRequest,
    on_delta: &(dyn Fn(crate::types::StreamDelta) + Send + Sync),
) -> Result<JsonResponse, LlmError> {
    if let ResponseFormat::JsonSchema { .. } = req.completion.response {
        if !provider.capabilities().json_schema {
            return Err(LlmError::BadResponse(format!(
                "provider '{}' does not support native json_schema; caller must explicitly \
                 request JsonObject or Text instead of silently downgrading",
                provider.name()
            )));
        }
    }

    let mut completion = req.completion.clone();
    let mut usage = Usage::default();
    let mut repairs = 0u32;
    let attempts = req.max_repairs.saturating_add(1);
    let mut last_raw = String::new();
    let mut reasoning = String::new();
    let mut cache_hit_tokens = 0u32;
    let mut cache_miss_tokens = 0u32;

    for attempt in 0..attempts {
        let response = provider
            .complete_stream(completion.clone(), on_delta)
            .await?;
        usage.prompt_tokens = usage
            .prompt_tokens
            .saturating_add(response.usage.prompt_tokens);
        usage.completion_tokens = usage
            .completion_tokens
            .saturating_add(response.usage.completion_tokens);
        cache_hit_tokens = cache_hit_tokens.saturating_add(response.cache_hit_tokens);
        cache_miss_tokens = cache_miss_tokens.saturating_add(response.cache_miss_tokens);
        if let Some(thought) = response.reasoning.as_deref().filter(|s| !s.trim().is_empty()) {
            if !reasoning.is_empty() {
                reasoning.push_str("\n\n");
            }
            reasoning.push_str(thought);
        }
        last_raw = response.text.clone();

        match parse_and_validate(&req.schema, &response.text) {
            Ok(value) => {
                return Ok(JsonResponse {
                    value,
                    raw: response.text,
                    usage,
                    repairs,
                    degraded: false,
                    reasoning,
                    cache_hit_tokens,
                    cache_miss_tokens,
                })
            }
            Err(errors) => {
                if attempt + 1 < attempts {
                    repairs += 1;
                    let truncated = matches!(
                        response.finish_reason.as_deref(),
                        Some("length") | Some("max_tokens")
                    );
                    if truncated {
                        // 截断时继续把半截 JSON 放回上下文只会让它更容易再截断。
                        // 压缩上一条输出、抬高预算，并要求减少条目先保证完整。
                        // 上限由调用方给：愿意花钱的用户可以把天花板调得更高。
                        let ceiling = req.max_tokens_ceiling.max(completion.max_tokens);
                        completion.max_tokens = completion
                            .max_tokens
                            .saturating_mul(2)
                            .min(ceiling);
                        completion.messages.push(Message::new(
                            Role::Assistant,
                            truncate_chars(&response.text, 1_200),
                        ));
                        completion.messages.push(Message::new(
                            Role::User,
                            "上次输出因长度被截断。请减少条目与字段，先输出一个完整的 JSON；\
                             不要输出解释，也不要重复已给出的内容。",
                        ));
                    } else {
                        completion
                            .messages
                            .push(Message::new(Role::Assistant, response.text));
                        completion
                            .messages
                            .push(Message::new(Role::User, build_correction(&errors)));
                    }
                }
            }
        }
    }

    // 兜底：从最后一次原文里取首个平衡块再试一次。
    if let Some(block) = extract_json_block(&last_raw) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&block) {
            if validate(&req.schema, &value).is_ok() {
                return Ok(JsonResponse {
                    value,
                    raw: last_raw,
                    usage,
                    repairs,
                    degraded: true,
                    reasoning,
                    cache_hit_tokens,
                    cache_miss_tokens,
                });
            }
        }
    }

    Err(LlmError::RepairExhausted {
        last: truncate_chars(&last_raw, 2000),
    })
}

/// 在 [`complete_json`] 之上反序列化为强类型。
pub async fn complete_typed<T: DeserializeOwned>(
    provider: &dyn LlmProvider,
    req: JsonRequest,
) -> Result<T, LlmError> {
    let response = complete_json(provider, req).await?;
    serde_json::from_value(response.value)
        .map_err(|e| LlmError::BadResponse(format!("typed deserialization failed: {e}")))
}

fn parse_and_validate(
    schema: &serde_json::Value,
    text: &str,
) -> Result<serde_json::Value, Vec<SchemaError>> {
    let value: serde_json::Value = serde_json::from_str(text.trim()).map_err(|e| {
        vec![SchemaError {
            path: "$".to_string(),
            code: "parse".to_string(),
            expected: "valid JSON".to_string(),
            actual: truncate_chars(&e.to_string(), 200),
        }]
    })?;
    validate(schema, &value)?;
    Ok(value)
}

fn build_correction(errors: &[SchemaError]) -> String {
    let issues: Vec<serde_json::Value> = errors
        .iter()
        .map(|e| {
            serde_json::json!({
                "code": e.code,
                "path": e.path,
                "actual": e.actual,
                "expected": e.expected,
            })
        })
        .collect();
    serde_json::json!({
        "error": "schema_validation_failed",
        "instruction": "Return ONLY valid JSON matching the schema. No prose, no markdown fences.",
        "issues": issues,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Capabilities, CompletionRequest, CompletionResponse};
    use async_trait::async_trait;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    // ---------- validate ----------

    fn facts_schema() -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["facts"],
            "properties": {
                "facts": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["predicate"],
                        "properties": { "predicate": { "type": "string" } },
                        "additionalProperties": false
                    }
                }
            },
            "additionalProperties": false
        })
    }

    #[test]
    fn missing_required_is_reported_with_path() {
        let errs = validate(&facts_schema(), &serde_json::json!({})).unwrap_err();
        assert!(errs
            .iter()
            .any(|e| e.code == "required" && e.path == "$.facts"));
    }

    #[test]
    fn type_error_path_is_precise() {
        let instance = serde_json::json!({"facts":[{"predicate": 1}]});
        let errs = validate(&facts_schema(), &instance).unwrap_err();
        let target = errs
            .iter()
            .find(|e| e.code == "type")
            .expect("should have type error");
        assert_eq!(target.path, "$.facts[0].predicate");
    }

    #[test]
    fn additional_properties_false_rejects_unknown() {
        let instance = serde_json::json!({"facts": [], "extra": 1});
        let errs = validate(&facts_schema(), &instance).unwrap_err();
        assert!(errs
            .iter()
            .any(|e| e.code == "additionalProperties" && e.path == "$.extra"));
    }

    #[test]
    fn enum_is_enforced() {
        let schema = serde_json::json!({"type": "string", "enum": ["a", "b"]});
        assert!(validate(&schema, &serde_json::json!("a")).is_ok());
        let errs = validate(&schema, &serde_json::json!("c")).unwrap_err();
        assert_eq!(errs[0].code, "enum");
    }

    #[test]
    fn array_items_are_validated() {
        let schema = serde_json::json!({"type": "array", "items": {"type": "integer"}});
        let errs = validate(&schema, &serde_json::json!([1, "x"])).unwrap_err();
        assert_eq!(errs[0].path, "$[1]");
        assert_eq!(errs[0].code, "type");
    }

    #[test]
    fn ref_is_explicitly_unsupported() {
        let schema = serde_json::json!({"$ref": "#/definitions/x"});
        let errs = validate(&schema, &serde_json::json!({})).unwrap_err();
        assert_eq!(errs[0].code, "ref_unsupported");
    }

    #[test]
    fn pattern_and_bounds_work() {
        let schema = serde_json::json!({
            "type": "string",
            "pattern": "^[a-z]+$",
            "minLength": 2,
            "maxLength": 4
        });
        assert!(validate(&schema, &serde_json::json!("abc")).is_ok());
        let errs = validate(&schema, &serde_json::json!("ABC")).unwrap_err();
        assert!(errs.iter().any(|e| e.code == "pattern"));
        let errs = validate(&schema, &serde_json::json!("a")).unwrap_err();
        assert!(errs.iter().any(|e| e.code == "minLength"));
    }

    #[test]
    fn number_bounds_work() {
        let schema = serde_json::json!({"type": "number", "minimum": 0, "maximum": 1});
        assert!(validate(&schema, &serde_json::json!(0.5)).is_ok());
        assert!(validate(&schema, &serde_json::json!(2)).is_err());
    }

    // ---------- extract_json_block ----------

    #[test]
    fn extract_from_markdown_fence() {
        let raw = "```json\n{\"a\": 1}\n```";
        assert_eq!(extract_json_block(raw).unwrap(), "{\"a\": 1}");
    }

    #[test]
    fn extract_ignores_surrounding_prose() {
        let raw = "Sure, here it is: {\"a\": [1, 2]} hope it helps";
        assert_eq!(extract_json_block(raw).unwrap(), "{\"a\": [1, 2]}");
    }

    #[test]
    fn extract_handles_braces_inside_strings() {
        let raw = "prefix {\"s\": \"a { b } c\", \"n\": 1} suffix";
        assert_eq!(
            extract_json_block(raw).unwrap(),
            "{\"s\": \"a { b } c\", \"n\": 1}"
        );
    }

    #[test]
    fn extract_handles_nested_and_escapes() {
        let raw = "x [ {\"k\": \"a \\\" } b\"} ] y";
        assert_eq!(
            extract_json_block(raw).unwrap(),
            "[ {\"k\": \"a \\\" } b\"} ]"
        );
    }

    #[test]
    fn extract_returns_none_without_json() {
        assert!(extract_json_block("no json here").is_none());
    }

    // ---------- ensure_no_trailing ----------

    #[test]
    fn trailing_content_is_rejected() {
        assert!(ensure_no_trailing("{\"a\":1}\nExplanation follows").is_err());
        assert!(ensure_no_trailing("{\"a\":1}   \n\t").is_ok());
    }

    // ---------- complete_json ----------

    struct StubProvider {
        texts: Mutex<VecDeque<String>>,
        caps: Capabilities,
        calls: Mutex<usize>,
    }

    impl StubProvider {
        fn new(texts: Vec<&str>, json_schema: bool) -> Self {
            Self {
                texts: Mutex::new(texts.into_iter().map(str::to_string).collect()),
                caps: Capabilities {
                    json_schema,
                    streaming: false,
                    max_context: 4096,
                },
                calls: Mutex::new(0),
            }
        }
        fn calls(&self) -> usize {
            *self.calls.lock().unwrap()
        }
    }

    #[async_trait]
    impl LlmProvider for StubProvider {
        fn name(&self) -> &str {
            "stub"
        }
        fn capabilities(&self) -> Capabilities {
            self.caps
        }
        async fn complete(&self, _req: CompletionRequest) -> Result<CompletionResponse, LlmError> {
            *self.calls.lock().unwrap() += 1;
            let text = self
                .texts
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| "{}".to_string());
            Ok(CompletionResponse {
                text,
                model: "stub".into(),
                usage: Usage {
                    prompt_tokens: 1,
                    completion_tokens: 1,
                },
                finish_reason: Some("stop".into()),
                reasoning: None,
                cache_hit_tokens: 0,
                cache_miss_tokens: 0,
                latency_ms: 0,
            })
        }
    }

    fn json_request(schema: serde_json::Value) -> JsonRequest {
        JsonRequest::new(
            CompletionRequest {
                model: "stub".into(),
                system: "sys".into(),
                messages: vec![Message::new(Role::User, "go")],
                temperature: 0.0,
                max_tokens: 128,
                response: ResponseFormat::JsonObject,
                task: Some("architect".into()),
                seed: Some(0),
                thinking: None,
            },
            schema,
        )
    }

    #[tokio::test]
    async fn repairs_once_then_succeeds() {
        let stub = StubProvider::new(vec!["not json", "{\"facts\":[]}"], true);
        let result = complete_json(&stub, json_request(facts_schema()))
            .await
            .unwrap();
        assert_eq!(result.repairs, 1);
        assert!(!result.degraded);
        assert_eq!(stub.calls(), 2);
    }

    #[tokio::test]
    async fn exhausted_returns_repair_exhausted() {
        let stub = StubProvider::new(vec!["nope", "still nope"], true);
        let mut req = json_request(facts_schema());
        req.max_repairs = 1;
        let err = complete_json(&stub, req).await.unwrap_err();
        match err {
            LlmError::RepairExhausted { last } => assert!(last.contains("still nope")),
            other => panic!("expected RepairExhausted, got {other:?}"),
        }
    }

    struct TruncatingProvider {
        calls: Mutex<usize>,
        budgets: Mutex<Vec<u32>>,
    }

    #[async_trait]
    impl LlmProvider for TruncatingProvider {
        fn name(&self) -> &str {
            "truncating"
        }

        fn capabilities(&self) -> Capabilities {
            Capabilities {
                json_schema: true,
                streaming: false,
                max_context: 8192,
            }
        }

        async fn complete(&self, req: CompletionRequest) -> Result<CompletionResponse, LlmError> {
            self.budgets.lock().unwrap().push(req.max_tokens);
            let mut calls = self.calls.lock().unwrap();
            *calls += 1;
            let (text, finish_reason) = if *calls == 1 {
                ("{\"facts\":[".to_string(), "length".to_string())
            } else {
                ("{\"facts\":[]}".to_string(), "stop".to_string())
            };
            Ok(CompletionResponse {
                text,
                model: "truncating".into(),
                usage: Usage {
                    prompt_tokens: 1,
                    completion_tokens: 1,
                },
                finish_reason: Some(finish_reason),
                reasoning: None,
                cache_hit_tokens: 0,
                cache_miss_tokens: 0,
                latency_ms: 0,
            })
        }
    }

    #[tokio::test]
    async fn truncation_raises_budget_and_retries() {
        let provider = TruncatingProvider {
            calls: Mutex::new(0),
            budgets: Mutex::new(Vec::new()),
        };
        let mut req = json_request(facts_schema());
        req.completion.max_tokens = 128;
        req.max_repairs = 1;
        let result = complete_json(&provider, req).await.unwrap();
        assert_eq!(result.repairs, 1);
        let budgets = provider.budgets.lock().unwrap();
        assert_eq!(budgets.len(), 2);
        assert!(
            budgets[1] >= 256,
            "截断后应抬高输出预算，实际：{:?}",
            *budgets
        );
    }

    #[tokio::test]
    async fn balanced_block_fallback_marks_degraded() {
        let stub = StubProvider::new(vec!["Here you go: {\"facts\":[]}"], true);
        let mut req = json_request(facts_schema());
        req.max_repairs = 0;
        let result = complete_json(&stub, req).await.unwrap();
        assert!(result.degraded);
        assert_eq!(result.repairs, 0);
        assert_eq!(stub.calls(), 1);
    }

    #[tokio::test]
    async fn json_schema_without_capability_is_not_silently_downgraded() {
        let stub = StubProvider::new(vec!["{}"], false);
        let mut req = json_request(facts_schema());
        req.completion.response = ResponseFormat::JsonSchema {
            name: "facts".into(),
            schema: facts_schema(),
            strict: true,
        };
        let err = complete_json(&stub, req).await.unwrap_err();
        assert!(matches!(err, LlmError::BadResponse(_)));
        assert_eq!(stub.calls(), 0, "能力不足时不应发请求");
    }

    #[tokio::test]
    async fn usage_is_accumulated_across_attempts() {
        let stub = StubProvider::new(vec!["bad", "{\"facts\":[]}"], true);
        let result = complete_json(&stub, json_request(facts_schema()))
            .await
            .unwrap();
        assert_eq!(result.usage.prompt_tokens, 2);
        assert_eq!(result.usage.completion_tokens, 2);
    }

    #[derive(Debug, Deserialize)]
    struct Typed {
        facts: Vec<serde_json::Value>,
    }

    #[tokio::test]
    async fn complete_typed_deserializes() {
        let stub = StubProvider::new(vec!["{\"facts\":[]}"], true);
        let typed: Typed = complete_typed(&stub, json_request(facts_schema()))
            .await
            .unwrap();
        assert!(typed.facts.is_empty());
    }
}
