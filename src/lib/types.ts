/**
 * 织界 · 前端类型契约
 * 字段名与 PLAN.md §12 对齐，统一 camelCase；Rust 端 serde 使用 rename_all = "camelCase"。
 */

export type EntryMode = 'scratch' | 'import';

export type EntityKind = 'character' | 'location' | 'faction' | 'item' | 'concept';

export type EntityStatus = 'active' | 'dead' | 'missing' | 'sealed';

export type FactType = 'canon' | 'derived' | 'rumor';

export type HookStatus = 'open' | 'progressing' | 'deferred' | 'resolved' | 'superseded';

export type ChapterStatus = 'draft' | 'generating' | 'final' | 'imported';

export type IssueSeverity = 'blocker' | 'major' | 'minor' | 'pending';

export type IssueStatus = 'open' | 'auto_fixed' | 'human_pending' | 'dismissed' | 'resolved';

export type Autonomy = 'confirm' | 'semi' | 'auto';

export type ProviderKind = 'deepseek' | 'openai' | 'ollama' | 'mock';

/** 思考强度。仅对支持思考的模型生效；其它模型会忽略。 */
export type ThinkingEffort = 'off' | 'low' | 'medium' | 'high' | 'max';

export interface AgentSetting {
  thinking: ThinkingEffort | '';
  systemPrompt: string;
}

export interface AgentMeta {
  key: string;
  name: string;
  role: string;
  llm: boolean;
  defaultThinking: ThinkingEffort;
  defaultPrompt: string;
}

export type SheetValue = string | string[] | number;

export interface World {
  id: string;
  title: string;
  premise: string;
  genre: string;
  /** 复合标签：硬科幻 / BL / 群像……由导入规划或用户输入。 */
  tags: string[];
  tone: string;
  entryMode: EntryMode;
  createdAt: string;
  updatedAt: string;
  chapterCount: number;
  entityCount: number;
  openIssueCount: number;
}

export interface Stats {
  entities: number;
  facts: number;
  hooks: number;
  chapters: number;
  issues: number;
  words: number;
  costCny: number;
}

export interface WorldDetail extends World {
  stats: Stats;
  canonRules: string;
  styleSample: string;
}

export interface Entity {
  id: string;
  worldId: string;
  kind: EntityKind;
  name: string;
  aliases: string[];
  oneLiner: string;
  sheet: Record<string, SheetValue>;
  origin: 'imported' | 'derived';
  status: EntityStatus;
  firstAppearanceChapter: number;
  updatedAt: string;
}

export interface Fact {
  id: string;
  worldId: string;
  subjectId: string;
  subjectName: string;
  predicate: string;
  objectText: string;
  factType: FactType;
  confidence: number;
  origin: 'imported' | 'derived';
  sourceChapter: number;
  validFromChapter: number;
  validUntilChapter: number | null;
  locked: boolean;
}

export interface Hook {
  id: string;
  worldId: string;
  kind: string;
  title: string;
  status: HookStatus;
  startChapter: number;
  lastAdvancedChapter: number;
  expectedPayoff: string;
  notes: string;
}

export interface Relation {
  id: string;
  worldId: string;
  srcId: string;
  dstId: string;
  kind: string;
  label: string;
  strength: number;
  sinceChapter: number;
  untilChapter: number | null;
  note: string;
}

export interface GraphNode {
  id: string;
  name: string;
  kind: EntityKind;
}

export interface GraphEdge {
  id: string;
  src: string;
  dst: string;
  label: string;
  strength: number;
}

export interface Graph {
  nodes: GraphNode[];
  edges: GraphEdge[];
}

export interface ChapterMeta {
  id: string;
  worldId: string;
  idx: number;
  title: string;
  wordCount: number;
  status: ChapterStatus;
  updatedAt: string;
}

export interface Chapter extends ChapterMeta {
  bodyMd: string;
}

export interface EvidenceRef {
  chapterIdx: number;
  lineStart: number;
  lineEnd: number;
  quote: string;
}

export interface Issue {
  id: string;
  worldId: string;
  chapterId: string;
  chapterIdx: number;
  type: string;
  severity: IssueSeverity;
  confidence: number;
  evidence: EvidenceRef[];
  conflictingFactIds: string[];
  explanation: string;
  suggestedFix: string;
  /** 用户对这条问题的意见；空串表示没写过。 */
  userNote?: string;
  code: string;
  status: IssueStatus;
  createdAt: string;
}

export interface StyleMetric {
  key: string;
  label: string;
  baseline: number;
  current: number;
  unit: string;
}

export interface StyleMetrics {
  baselineLabel: string;
  currentLabel: string;
  metrics: StyleMetric[];
  drift: { label: string; note: string; level: 'stable' | 'drift' | 'alert' }[];
}

export interface ProviderConfig {
  provider: ProviderKind;
  baseUrl: string;
  apiKey: string;
  model: string;
}

export interface GenerationConfig {
  chapterWords: number;
  temperature: number;
  autonomy: Autonomy;
  rewriteLimit: number;
  /** 控制台是否显示 Agent 的 reasoning 流。 */
  showThinking: boolean;
  /** 产品经理是否可以直接把任务派给团队。 */
  producerAuto: boolean;
  /** 协作完成后是否让产品经理做最后一道产品终审。 */
  producerReview: boolean;
}

export interface AuditConfig {
  bias: 'fluent' | 'strict';
  hookOverdueThreshold: number;
}

/** 全局上限与预算。默认值保守，但都可以按钱包和机器能力调高。 */
export interface LimitsConfig {
  /** 写作链单次输出的 token 上限。 */
  agentMaxTokens: number;
  /** 产品经理单轮回复的 token 上限。 */
  producerMaxTokens: number;
  /** 结构化输出自愈次数。 */
  maxRepairs: number;
  /** 输出被截断时，预算最多抬到多少 token。 */
  truncationMaxTokens: number;
  /** 一次派活最多连写几章。 */
  maxChaptersPerRun: number;
  /** 一次设定扩充最多新增几个实体。 */
  maxEntitiesPerExpand: number;
  /** 产品经理一轮最多给几条建议。 */
  maxSuggestions: number;
  /** 上下文里带最近几章摘要。 */
  contextRecentChapters: number;
  /** 设定上下文最多多少字。 */
  contextSettingsChars: number;
  /** 记忆上下文最多多少字。 */
  contextMemoryChars: number;
  /** 检索候选实体数。 */
  contextSearchHits: number;
  /** 最终注入的实体数。 */
  contextEntities: number;
  /** 注入的未收伏笔数。 */
  contextHooks: number;
  /** 单次模型请求超时（秒）。 */
  requestTimeoutSecs: number;
  /** 网络/限流失败后的重试次数。 */
  requestRetries: number;
}

export interface ImportConfig {
  /** 单次 Agent 调用的输出 token 上限。角色卡很长时可以调高。 */
  maxOutputTokens: number;
  /** 抽取时每批章节数。 */
  batchChapters: number;
  /** 设定集合并不超过多少字。 */
  maxSettingsChars: number;
  /** 一次导入最多几个文件。 */
  maxFiles: number;
  /** 单个文件最大 MB。 */
  maxFileMb: number;
  /** Agent 切章最多处理几个文件。 */
  maxSplitFiles: number;
  /** 是否显示 Agent 的思考过程（reasoning）与工具动作。 */
  showThinking: boolean;
  /** 导入链路统一的思考强度；auto 表示跟随各 Agent 设置。 */
  thinking: ThinkingEffort | '' | 'auto';
}

export interface Settings {
  provider: ProviderConfig;
  generation: GenerationConfig;
  audit: AuditConfig;
  import: ImportConfig;
  /** 全局上限与预算。 */
  limits: LimitsConfig;
  /** 按 Agent key 存放的思考强度与自定义提示词。 */
  agents: Record<string, AgentSetting>;
}

export type ProducerActionKind =
  | 'write'
  | 'expand_world'
  | 'review_issues'
  | 'tune_style'
  | 'freeform';

export interface ProducerSuggestion {
  kind: ProducerActionKind | string;
  label: string;
  detail: string;
  params?: {
    chapters?: number;
    guidance?: string;
    instruction?: string;
    focus?: string;
  };
  /** 这张任务单交给哪个 Agent（showrunner / worldsmith / auditor / producer）。 */
  assignee?: string;
  /** 产品经理已决定直接派发，不再等用户点击。 */
  auto?: boolean;
  /** pending / dispatched / failed；只用于界面提示。 */
  status?: string;
  /** 派发后拿到的后台任务 id。 */
  jobId?: string;
}

export interface PmMessage {
  id: string;
  worldId: string;
  role: 'user' | 'assistant';
  content: string;
  suggestions: ProducerSuggestion[];
  createdAt: string;
}

export interface ImportChapter {
  idx: number;
  title: string;
  wordCount: number;
  excluded?: boolean;
}

export type ImportFileRole = 'settings' | 'manuscript' | 'draft' | 'ignore';

export interface ImportPlanFile {
  path: string;
  name: string;
  relativePath: string;
  format: string;
  encoding: string;
  wordCount: number;
  role: ImportFileRole;
  reason: string;
}

export interface ImportPlanChapter {
  idx: number;
  title: string;
  wordCount: number;
  draft: boolean;
  sourceFile: string;
  /** 结构层级（1 为最外层），仅用于展示。 */
  level: number;
}

/** Agent（或本地规则）对一摞稿子的导入规划。 */
export interface ImportPlan {
  sessionId: string;
  title: string;
  premise: string;
  genre: string;
  tags: string[];
  tone: string;
  notes: string;
  files: ImportPlanFile[];
  chapters: ImportPlanChapter[];
  settingsText: string;
  totalWords: number;
  warnings: string[];
  usedAgent: boolean;
  /** 是否至少有一个文件由 Agent 切章；false 时切章走正则兜底。 */
  agentSplit: boolean;
  /** 规划与切章已经花掉的费用。 */
  planCost: number;
}

export interface ImportMeta {
  title: string;
  premise: string;
  genre: string;
  tags: string[];
  tone: string;
}

export interface ImportPreview {
  path: string;
  filename: string;
  format: string;
  encoding: string;
  wordCount: number;
  /** 切分器的告警：短章合并、阈值自适应、编码回退等，必须让用户看到。 */
  warnings: string[];
  chapters: ImportChapter[];
}

export interface ImportConflict {
  id: string;
  entityName: string;
  field: string;
  settingText: string;
  manuscriptText: string;
  chapterIdx: number;
  lineStart: number;
  lineEnd: number;
  quote: string;
}

export interface ImportDuplicate {
  id: string;
  primary: { name: string; aliases: string[]; chapter: number };
  secondary: { name: string; aliases: string[]; chapter: number };
  confidence: number;
}

export interface ImportReport {
  entityStats: { kind: string; label: string; count: number; added: number }[];
  conflicts: ImportConflict[];
  duplicates: ImportDuplicate[];
  factsAdded: number;
  hooksFound: number;
  costCny: number;
  /** 命中前缀缓存的 prompt token 数（DeepSeek prompt_cache_hit_tokens）。 */
  cacheHitTokens?: number;
  /** 未命中缓存的 prompt token 数。 */
  cacheMissTokens?: number;
  warnings?: string[];
}

export interface Job {
  id: string;
  kind: string;
  status: 'queued' | 'running' | 'succeeded' | 'failed' | 'cancelled';
  stage: string;
  progress: number;
  message: string;
  costCny: number;
  report?: ImportReport;
}

export interface Beat {
  idx: number;
  goal: string;
  tension: '低' | '中' | '高';
  focus: string[];
  note: string;
  /** 3-5 个场景节点：地点 + 谁做什么 + 冲突/转折。 */
  scenes?: string[];
}

export interface LogLine {
  ts: string;
  agent: string;
  action: string;
  tokens: number;
  ms: number;
}

export interface AgentState {
  key: string;
  name: string;
  role: string;
  status: 'idle' | 'running' | 'done';
  lastOutput: string;
}

export interface JobProgressPayload {
  jobId: string;
  stage: string;
  progress: number;
  message: string;
  costCny: number;
}

/** 后端心跳：模型仍在生成，不代表有新内容。 */
export interface JobHeartbeatPayload {
  jobId: string;
  stage: string;
  message: string;
  elapsedSecs: number;
}

/** 导入过程中 Agent 的思考 / 工具动作 / 心跳。 */
export interface ThoughtPayload {
  jobId?: string;
  ts: string;
  /** plan：规划与切章；run：抽取；pm：产品经理；generate：一拍生成。 */
  scope?: string;
  agent: string;
  stage: string;
  /** thinking / thought / action / observation / heartbeat / done / error */
  kind: string;
  step?: number;
  title: string;
  detail: string;
}

export interface ChapterCreatedPayload {
  chapterId: string;
  idx: number;
}
