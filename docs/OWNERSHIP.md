# 模块所有权与协作规则

> 本文件由产品总监维护。任何人改动边界需先改本文件。

## 团队角色

| 角色 | 负责人 | 职责 | 不做什么 |
|---|---|---|---|
| 产品总监 | 主 Agent | 范围、优先级、验收、对外交付 | 不写业务模块 |
| 高级工程师 / 架构负责人 | `tech-lead` | 架构契约、`wl-core` 共享类型、模块接口、集成评审、依赖方向 | 不替模块作者改实现细节 |
| 模块作者 | 各子代理 | 在自有目录内实现 + 测试 | 不跨目录改文件、不改 `wl-core` |

## 文件所有权

| 路径 | 所有者 | 说明 |
|---|---|---|
| `docs/ARCHITECTURE.md` | tech-lead | 唯一架构事实来源。接口变更必须先改这里 |
| `crates/wl-core/**` | tech-lead | 领域模型、Delta、状态应用、不变量、快照哈希 |
| `crates/wl-llm/**` | llm 模块 | Provider、OpenAI 兼容、契约校验、自愈、计费 |
| `crates/wl-text/**` | text 模块 | bigram、BM25、图扩展、打包、文风、L0 lint |
| `crates/wl-ingest/**` | ingest 模块 | 编码、docx/epub/txt/md 解析、切章 |
| `crates/wl-store/**` | store 模块 | 迁移、仓储、FTS5、快照持久化 |
| `crates/wl-agents/**` | agents 模块 | 14 类 Agent、稽核三件套、引擎循环 |
| `crates/worldloom-cli/**` | 产品总监 / 集成 | 无头演示与验收脚本 |
| `src-tauri/**` | 产品总监 / 集成 | 命令层、事件、Tauri 配置 |
| `src/**` | 前端模块 | Svelte UI |
| `PLAN.md` | 产品总监 | 需求与计划，只读参考 |

## 依赖方向（单向，禁止回指）

```
wl-core  ◀── wl-store
   ▲    ◀── wl-agents ──▶ wl-llm
   │           │
   │           └────────▶ wl-text
   └── wl-ingest（独立）   wl-llm（独立）   wl-text（独立）

src-tauri ──▶ 以上全部
worldloom-cli ──▶ 以上全部
```

- `wl-core` 不依赖任何内部 crate，不做 IO，不 async。
- `wl-llm` / `wl-text` / `wl-ingest` 互不依赖。
- `wl-agents` 可以依赖 core/llm/text，但**不得**依赖 store 或 tauri。
- 持久化只在 `wl-store` 与 `src-tauri` 发生。

## 接口纪律

1. **公共类型只从 `wl-core` 出**。其他 crate 不得重复定义 `Fact`、`Hook`、`Issue` 等。
2. **错误分层**：每个 crate 自己的 `thiserror` 枚举；跨层用 `#[from]` 汇聚到 `wl-agents::EngineError` 或 `wl-store::StoreError`。
3. **不做静默降级**：解析失败、schema 违约、状态非法一律显式报错，由上层决定重试或挂起。
4. **所有 LLM 输出先过契约**：`wl-agents` 不直接 `serde_json::from_str` 模型输出，必须走 `wl-llm::contract`。
5. **测试即验收**：每个 crate 至少覆盖计划书中标注的刁难场景；`cargo test -p <crate>` 必须绿。
6. **注释纪律**：反直觉但正确的实现（defer 不算进展、整条打包不截断、引文逐字校验）必须写明理由。

## 集成检查点

| 检查点 | 通过条件 |
|---|---|
| CP1 契约冻结 | `cargo check --workspace --exclude worldloom-app` 通过；ARCHITECTURE.md 记录全部公共签名 |
| CP2 模块自测 | 每个 crate `cargo test` 绿；无 `todo!()` 留在公共路径 |
| CP3 端到端 | CLI `wl demo` 用 MockProvider 跑完 导入→基线→生成 3 章→稽核→落库 |
| CP4 界面 | `pnpm build` 通过；浏览器演示模式可浏览全部页面 |
| CP5 打包 | Android workflow 产出 APK（或 CI 可复现） |
