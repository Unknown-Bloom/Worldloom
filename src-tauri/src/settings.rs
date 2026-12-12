//! 应用设置。整体以 JSON 存进 `settings` 表，避免每加一个开关就改表结构。
//!
//! 密钥说明：v1 存 SQLite（应用私有目录）。Android Keystore 加密放在打包阶段，
//! 已在 README 标注为待办，不在这里假装安全。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use wl_agents::{AgentProfile, AgentProfiles};
use wl_llm::ThinkingEffort;
use wl_store::Db;

const KEY: &str = "app.settings";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderConfig {
    pub provider: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationConfig {
    pub chapter_words: u32,
    pub temperature: f32,
    pub autonomy: String,
    pub rewrite_limit: u32,
    /// 控制台是否显示 Agent 的 reasoning 流。
    #[serde(default = "default_true")]
    pub show_thinking: bool,
    /// 产品经理是否可以直接把任务派给团队（无需用户再点一次）。
    #[serde(default = "default_true")]
    pub producer_auto: bool,
    /// 协作完成后是否让产品经理做最后一道产品终审。
    #[serde(default = "default_true")]
    pub producer_review: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditConfig {
    pub bias: String,
    pub hook_overdue_threshold: i32,
}

/// 导入相关的可调参数。默认值保持保守，但都能在设置页改。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportConfig {
    /// 单次 Agent 调用的最大输出 token；角色卡很长时可以调高。
    #[serde(default = "default_max_output_tokens")]
    pub max_output_tokens: u32,
    /// 抽取时每批放几章。章越长/设定越多，越应该调小。
    #[serde(default = "default_batch_chapters")]
    pub batch_chapters: u32,
    /// 设定集合并后最多送多少字给模型。
    #[serde(default = "default_max_settings_chars")]
    pub max_settings_chars: usize,
    /// 一次导入最多几个文件。
    #[serde(default = "default_max_files")]
    pub max_files: usize,
    /// 单个文件最大多少 MB。
    #[serde(default = "default_max_file_mb")]
    pub max_file_mb: usize,
    /// Agent 切章最多处理几个文件，其余回退正则。
    #[serde(default = "default_max_split_files")]
    pub max_split_files: usize,
    /// 是否在导入过程里显示 Agent 的思考内容（reasoning / 工具动作）。
    #[serde(default = "default_show_thinking")]
    pub show_thinking: bool,
    /// 导入相关 Agent 的思考强度覆盖：空串表示跟随各 Agent 自己的设置。
    /// 默认 `medium`，让用户一导入就能看到思考过程；想省钱可改成「跟随各 Agent」。
    #[serde(default = "default_import_thinking")]
    pub thinking: String,
}

fn default_max_output_tokens() -> u32 {
    8192
}
fn default_batch_chapters() -> u32 {
    3
}
fn default_max_settings_chars() -> usize {
    60_000
}
fn default_max_files() -> usize {
    200
}
fn default_max_file_mb() -> usize {
    32
}
fn default_max_split_files() -> usize {
    8
}
fn default_show_thinking() -> bool {
    true
}
fn default_import_thinking() -> String {
    "medium".into()
}

impl Default for ImportConfig {
    fn default() -> Self {
        Self {
            max_output_tokens: default_max_output_tokens(),
            batch_chapters: default_batch_chapters(),
            max_settings_chars: default_max_settings_chars(),
            max_files: default_max_files(),
            max_file_mb: default_max_file_mb(),
            max_split_files: default_max_split_files(),
            show_thinking: default_show_thinking(),
            thinking: default_import_thinking(),
        }
    }
}

/// 全局上限。默认值保守，但都能在设置页调高——
/// 有些用户不差钱，愿意用更长的输出、更多自愈次数和更厚的上下文换质量。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitsConfig {
    /// 写作链（Showrunner / Actor / Writer / 稽核 / 重写 / 扩充）单次输出的 token 上限。
    #[serde(default = "default_agent_max_tokens")]
    pub agent_max_tokens: u32,
    /// 产品经理单轮回复的 token 上限。
    #[serde(default = "default_producer_max_tokens")]
    pub producer_max_tokens: u32,
    /// 结构化输出自愈（回灌重试）次数。
    #[serde(default = "default_max_repairs")]
    pub max_repairs: u32,
    /// 输出被截断时，预算最多抬到多少 token。
    #[serde(default = "default_truncation_max_tokens")]
    pub truncation_max_tokens: u32,
    /// 一次派活最多连写几章。
    #[serde(default = "default_max_chapters_per_run")]
    pub max_chapters_per_run: u32,
    /// 一次设定扩充最多新增几个实体。
    #[serde(default = "default_max_entities_per_expand")]
    pub max_entities_per_expand: u32,
    /// 产品经理一轮最多给几条建议。
    #[serde(default = "default_max_suggestions")]
    pub max_suggestions: u32,
    /// 写作上下文里带最近几章摘要。
    #[serde(default = "default_context_recent_chapters")]
    pub context_recent_chapters: u32,
    /// 设定上下文最多多少字。
    #[serde(default = "default_context_settings_chars")]
    pub context_settings_chars: u32,
    /// 记忆上下文最多多少字。
    #[serde(default = "default_context_memory_chars")]
    pub context_memory_chars: u32,
    /// 检索候选实体数。
    #[serde(default = "default_context_search_hits")]
    pub context_search_hits: u32,
    /// 最终注入的实体数。
    #[serde(default = "default_context_entities")]
    pub context_entities: u32,
    /// 注入的未收伏笔数。
    #[serde(default = "default_context_hooks")]
    pub context_hooks: u32,
    /// 单次模型请求超时（秒）。慢模型或极限思考时可以调高。
    #[serde(default = "default_request_timeout_secs")]
    pub request_timeout_secs: u64,
    /// 网络/限流失败后的重试次数。
    #[serde(default = "default_request_retries")]
    pub request_retries: u32,
}

fn default_agent_max_tokens() -> u32 {
    8192
}
fn default_producer_max_tokens() -> u32 {
    4096
}
fn default_max_repairs() -> u32 {
    2
}
fn default_truncation_max_tokens() -> u32 {
    16_384
}
fn default_max_chapters_per_run() -> u32 {
    5
}
fn default_max_entities_per_expand() -> u32 {
    6
}
fn default_max_suggestions() -> u32 {
    4
}
fn default_context_recent_chapters() -> u32 {
    3
}
fn default_context_settings_chars() -> u32 {
    8000
}
fn default_context_memory_chars() -> u32 {
    5000
}
fn default_context_search_hits() -> u32 {
    16
}
fn default_context_entities() -> u32 {
    14
}
fn default_context_hooks() -> u32 {
    8
}
fn default_request_timeout_secs() -> u64 {
    300
}
fn default_request_retries() -> u32 {
    2
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            agent_max_tokens: default_agent_max_tokens(),
            producer_max_tokens: default_producer_max_tokens(),
            max_repairs: default_max_repairs(),
            truncation_max_tokens: default_truncation_max_tokens(),
            max_chapters_per_run: default_max_chapters_per_run(),
            max_entities_per_expand: default_max_entities_per_expand(),
            max_suggestions: default_max_suggestions(),
            context_recent_chapters: default_context_recent_chapters(),
            context_settings_chars: default_context_settings_chars(),
            context_memory_chars: default_context_memory_chars(),
            context_search_hits: default_context_search_hits(),
            context_entities: default_context_entities(),
            context_hooks: default_context_hooks(),
            request_timeout_secs: default_request_timeout_secs(),
            request_retries: default_request_retries(),
        }
    }
}

/// 单个 Agent 的用户配置。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentConfig {
    /// `off` / `low` / `medium` / `high` / `max`。
    #[serde(default)]
    pub thinking: String,
    /// 留空表示使用内置提示词；填写后整段接管。
    #[serde(default)]
    pub system_prompt: String,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            thinking: "medium".into(),
            system_prompt: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub provider: ProviderConfig,
    pub generation: GenerationConfig,
    pub audit: AuditConfig,
    #[serde(default)]
    pub import: ImportConfig,
    /// 全局上限与预算；旧配置缺这一段时用默认值补齐。
    #[serde(default)]
    pub limits: LimitsConfig,
    /// 按 task 键存放的 Agent 配置。用 map 而不是固定字段：以后加 Agent 不用改表结构。
    #[serde(default)]
    pub agents: BTreeMap<String, AgentConfig>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            provider: ProviderConfig {
                provider: "mock".into(),
                base_url: "https://api.deepseek.com".into(),
                api_key: String::new(),
                model: "deepseek-flash".into(),
            },
            generation: GenerationConfig {
                chapter_words: 2000,
                temperature: 0.85,
                autonomy: "semi".into(),
                rewrite_limit: 2,
                show_thinking: true,
                producer_auto: true,
                producer_review: true,
            },
            audit: AuditConfig {
                bias: "fluent".into(),
                hook_overdue_threshold: 8,
            },
            import: ImportConfig::default(),
            limits: LimitsConfig::default(),
            agents: default_agents(),
        }
    }
}

/// 以 Agent 目录为准生成默认配置：新增 Agent 会自动出现在设置页。
fn default_agents() -> BTreeMap<String, AgentConfig> {
    wl_agents::prompts::AGENTS
        .iter()
        .map(|meta| {
            (
                meta.key.to_string(),
                AgentConfig {
                    thinking: meta.default_thinking.to_string(),
                    system_prompt: String::new(),
                },
            )
        })
        .collect()
}

impl Settings {
    pub fn load(db: &Db) -> Result<Self, wl_store::StoreError> {
        let mut settings: Self = match db.get_setting(KEY)? {
            Some(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            None => Self::default(),
        };
        settings.normalize();
        Ok(settings)
    }

    pub fn save(&self, db: &Db) -> Result<(), wl_store::StoreError> {
        let raw = serde_json::to_string(self).unwrap_or_else(|_| "{}".into());
        db.set_setting(KEY, &raw)
    }

    /// 把过期配置拉到当前可用值。
    ///
    /// DeepSeek 在 2026 年把模型名换成了 `deepseek-flash` / `deepseek-v4-pro`，
    /// 旧配置里的 `deepseek-chat` 会被服务端拒绝；库里的设置不动，读出来就顺手改掉，
    /// 免得用户升级后被一个「查无此模型」卡住。
    fn normalize(&mut self) {
        // 补全新版本新增的 Agent，并把写坏的思考强度拉回默认值。
        for meta in wl_agents::prompts::AGENTS {
            let entry = self
                .agents
                .entry(meta.key.to_string())
                .or_insert_with(|| AgentConfig {
                    thinking: meta.default_thinking.to_string(),
                    system_prompt: String::new(),
                });
            if ThinkingEffort::parse(&entry.thinking).is_none() {
                entry.thinking = meta.default_thinking.to_string();
            }
        }
        // 已知 key 之外的条目保留（向前兼容用户手写的 task），不在这里清理。
        self.import.max_output_tokens = self.import.max_output_tokens.clamp(512, 1_048_576);
        self.import.batch_chapters = self.import.batch_chapters.clamp(1, 50);
        self.import.max_settings_chars = self.import.max_settings_chars.clamp(5_000, 10_000_000);
        self.import.max_files = self.import.max_files.clamp(1, 10_000);
        self.import.max_file_mb = self.import.max_file_mb.clamp(1, 4_096);
        self.import.max_split_files = self.import.max_split_files.clamp(1, 500);
        // 生成与全局上限：只防「0 / 天文数字」这类明显写坏的值，不替用户省钱。
        self.generation.chapter_words = self.generation.chapter_words.clamp(200, 100_000);
        self.generation.rewrite_limit = self.generation.rewrite_limit.clamp(0, 50);
        self.audit.hook_overdue_threshold = self.audit.hook_overdue_threshold.clamp(1, 500);
        self.limits.agent_max_tokens = self.limits.agent_max_tokens.clamp(512, 1_048_576);
        self.limits.producer_max_tokens = self.limits.producer_max_tokens.clamp(256, 1_048_576);
        self.limits.max_repairs = self.limits.max_repairs.clamp(0, 16);
        self.limits.truncation_max_tokens =
            self.limits.truncation_max_tokens.clamp(1_024, 2_097_152);
        self.limits.max_chapters_per_run = self.limits.max_chapters_per_run.clamp(1, 500);
        self.limits.max_entities_per_expand = self.limits.max_entities_per_expand.clamp(1, 500);
        self.limits.max_suggestions = self.limits.max_suggestions.clamp(1, 20);
        self.limits.context_recent_chapters = self.limits.context_recent_chapters.clamp(0, 500);
        self.limits.context_settings_chars =
            self.limits.context_settings_chars.clamp(1_000, 10_000_000);
        self.limits.context_memory_chars = self.limits.context_memory_chars.clamp(1_000, 10_000_000);
        self.limits.context_search_hits = self.limits.context_search_hits.clamp(1, 2_000);
        self.limits.context_entities = self.limits.context_entities.clamp(1, 2_000);
        self.limits.context_hooks = self.limits.context_hooks.clamp(1, 2_000);
        self.limits.request_timeout_secs = self.limits.request_timeout_secs.clamp(10, 7_200);
        self.limits.request_retries = self.limits.request_retries.clamp(0, 20);
        // 导入思考强度：迁移旧配置里的空串（旧版本允许存 ""），并统一大小写。
        // 空串 → `medium`（保证一导入就能看到 reasoning）；
        // `auto` → 保留，表示跟随各 Agent 自己的设置；其余非法值 → `medium`。
        let thinking = self.import.thinking.trim().to_ascii_lowercase();
        self.import.thinking = match thinking.as_str() {
            "" => "medium".into(),
            "auto" => "auto".into(),
            other if ThinkingEffort::parse(other).is_some() => other.to_string(),
            _ => "medium".into(),
        };

        if self.provider.provider != "deepseek" {
            return;
        }
        let base = self.provider.base_url.trim().trim_end_matches('/');
        if base.is_empty() || base == "https://api.deepseek.com/v1" {
            self.provider.base_url = "https://api.deepseek.com".into();
        }
        let model = self.provider.model.trim();
        if matches!(
            model,
            "" | "deepseek-chat" | "deepseek-reasoner" | "deepseek-coder"
        ) {
            self.provider.model = "deepseek-flash".into();
        }
    }

    /// 转成 Agent 层需要的配置表。
    pub fn profiles(&self) -> AgentProfiles {
        self.agents
            .iter()
            .map(|(key, cfg)| {
                (
                    key.clone(),
                    AgentProfile {
                        thinking: cfg.thinking.clone(),
                        system_prompt: cfg.system_prompt.clone(),
                    },
                )
            })
            .collect()
    }

    /// 导入链路（规划 / 切章 / 抽取 / 对齐）的 Agent 配置。
    ///
    /// 设置页的「导入思考强度」若填写，会覆盖这四个 Agent 各自的值；
    /// `auto` / 空串表示跟随上面的逐 Agent 设置。
    pub fn import_profiles(&self) -> AgentProfiles {
        let mut profiles = self.profiles();
        let override_thinking = self.import.thinking.trim();
        if override_thinking.is_empty() || override_thinking.eq_ignore_ascii_case("auto") {
            return profiles;
        }
        for key in ["import_plan", "chapter_split", "import_extract", "reconcile"] {
            if let Some(profile) = profiles.get_mut(key) {
                profile.thinking = override_thinking.to_string();
            }
        }
        profiles
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_empty_import_thinking_migrates_to_medium() {
        let mut settings = Settings::default();
        settings.import.thinking = String::new();
        settings.normalize();
        assert_eq!(settings.import.thinking, "medium");
    }

    #[test]
    fn auto_thinking_is_preserved_and_does_not_override_agents() {
        let mut settings = Settings::default();
        settings.import.thinking = "auto".into();
        settings.normalize();
        assert_eq!(settings.import.thinking, "auto");
        let profiles = settings.import_profiles();
        let extract = profiles.get("import_extract").expect("agent exists");
        assert_eq!(extract.thinking, "off", "auto 不应覆盖单个 Agent 的设置");
    }

    #[test]
    fn explicit_import_thinking_overrides_all_import_agents() {
        let mut settings = Settings::default();
        settings.import.thinking = "high".into();
        let profiles = settings.import_profiles();
        for key in ["import_plan", "chapter_split", "import_extract", "reconcile"] {
            assert_eq!(
                profiles.get(key).map(|p| p.thinking.as_str()),
                Some("high"),
                "{key} 应被导入思考强度覆盖"
            );
        }
    }
}
