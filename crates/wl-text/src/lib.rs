//! # wl-text · 织界文本层
//!
//! 面向“Android 本地运行”的轻量文本能力，全部 0 成本、可解释、可跨章对比：
//!
//! - [`tokenize`]：CJK bigram + ASCII 分词的检索词表（不用 jieba / embedding）；
//! - [`Bm25Index`]：BM25 排序 + 名称强匹配 + [`expand_one_hop`] 一跳图扩展；
//! - [`pack`]：整条记录打包，装不下整条跳过、绝不截半；
//! - [`style_fingerprint`]：文风指纹与 [`compare_style`] 基线漂移；
//! - [`lint_text`]：L0 文本 Lint，只报事实、不阻断。
//!
//! 依赖方向：本 crate 自成一体，不依赖任何其他内部 crate（见 docs/OWNERSHIP.md）。

pub mod bm25;
pub mod lint;
pub mod pack;
pub mod style;
pub mod tokenize;

mod util;

pub use bm25::{expand_one_hop, Bm25Index, Doc, Hit};
pub use lint::{lint_text, LintConfig, Severity, Violation};
pub use pack::{pack, PackItem, PackResult};
pub use style::{compare_style, style_fingerprint, StyleDrift, StyleMetrics};
pub use tokenize::{token_stream, tokenize, TokenStream};
