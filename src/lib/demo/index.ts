import type {
  AgentMeta,
  Chapter,
  ChapterCreatedPayload,
  Entity,
  Fact,
  Hook,
  ImportPlan,
  ImportPreview,
  Job,
  JobProgressPayload,
  LogLine,
  PmMessage,
  ProducerSuggestion,
  Relation,
  Settings,
  World,
  WorldDetail
} from '../types';
import { createDemoState, logScript, type DemoState } from './data';

/* ------------------------------------------------------------------ */
/* 内存状态                                                            */
/* ------------------------------------------------------------------ */

let cache: DemoState | null = null;

function db(): DemoState {
  if (!cache) cache = createDemoState();
  return cache;
}

type Listener = (payload: unknown) => void;
const bus = new Map<string, Set<Listener>>();

export function demoListen(event: string, cb: Listener): () => void {
  let set = bus.get(event);
  if (!set) {
    set = new Set();
    bus.set(event, set);
  }
  set.add(cb);
  return () => {
    set?.delete(cb);
  };
}

function emit(event: string, payload: unknown): void {
  bus.get(event)?.forEach((cb) => {
    try {
      cb(payload);
    } catch {
      /* 单个订阅者异常不影响其他订阅 */
    }
  });
}

const jobs = new Map<string, Job>();
const timers = new Map<string, ReturnType<typeof setTimeout>[]>();
/** 演示模式的导入规划：按 sessionId 暂存，供预览 / 启动复用。 */
const plans = new Map<string, ImportPlan>();

function track(jobId: string, handle: ReturnType<typeof setTimeout>): void {
  const list = timers.get(jobId) ?? [];
  list.push(handle);
  timers.set(jobId, list);
}

function clearJobTimers(jobId: string): void {
  timers.get(jobId)?.forEach((t) => clearTimeout(t));
  timers.delete(jobId);
}

function delay(min = 120, max = 400): Promise<void> {
  const ms = min + Math.random() * (max - min);
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function uid(prefix: string): string {
  return `${prefix}-${Math.random().toString(36).slice(2, 8)}`;
}

function clone<T>(v: T): T {
  return JSON.parse(JSON.stringify(v)) as T;
}

function wordCount(text: string): number {
  return text.replace(/\s/g, '').length;
}

const CN_DIGITS = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];

function cnNumber(n: number): string {
  if (n < 10) return CN_DIGITS[n];
  if (n < 20) return `十${n % 10 === 0 ? '' : CN_DIGITS[n % 10]}`;
  if (n < 100) return `${CN_DIGITS[Math.floor(n / 10)]}十${n % 10 === 0 ? '' : CN_DIGITS[n % 10]}`;
  return String(n);
}

function syncWorld(worldId: string): void {
  const s = db();
  const world = s.worlds.find((w) => w.id === worldId);
  if (!world) return;
  const chapters = s.chapters[worldId] ?? [];
  const entities = s.entities[worldId] ?? [];
  const issues = s.issues[worldId] ?? [];
  world.chapterCount = chapters.length;
  world.entityCount = entities.length;
  world.openIssueCount = issues.filter((i) => i.status === 'open' || i.status === 'human_pending').length;
  world.updatedAt = new Date().toISOString();

  const detail = s.details[worldId];
  if (detail) {
    const facts = s.facts[worldId] ?? [];
    detail.chapterCount = world.chapterCount;
    detail.entityCount = world.entityCount;
    detail.openIssueCount = world.openIssueCount;
    detail.updatedAt = world.updatedAt;
    detail.stats = {
      entities: entities.length,
      facts: facts.length,
      hooks: (s.hooks[worldId] ?? []).length,
      chapters: chapters.length,
      issues: world.openIssueCount,
      words: chapters.reduce((sum, c) => sum + c.wordCount, 0),
      costCny: detail.stats?.costCny ?? 0
    };
  }
}

function requireWorld(worldId: string): WorldDetail {
  const detail = db().details[worldId];
  if (!detail) throw new Error(`世界不存在：${worldId}`);
  return detail;
}

/** 建一座空世界并把所有内存表挂好；新建与导入共用。 */
function createDemoWorld(input: {
  title: string;
  premise: string;
  genre: string;
  tags: string[];
  tone: string;
  entryMode: 'scratch' | 'import';
}): World {
  const s = db();
  const id = uid('w');
  const nowIso = new Date().toISOString();
  const world: World = {
    id,
    title: input.title,
    premise: input.premise,
    genre: input.genre || '未分类',
    tags: input.tags,
    tone: input.tone || '未定',
    entryMode: input.entryMode,
    createdAt: nowIso,
    updatedAt: nowIso,
    chapterCount: 0,
    entityCount: 0,
    openIssueCount: 0
  };
  s.worlds.unshift(world);
  s.details[id] = {
    ...world,
    canonRules: '',
    styleSample: '',
    stats: { entities: 0, facts: 0, hooks: 0, chapters: 0, issues: 0, words: 0, costCny: 0 }
  };
  s.entities[id] = [];
  s.facts[id] = [];
  s.hooks[id] = [];
  s.relations[id] = [];
  s.chapters[id] = [];
  s.issues[id] = [];
  s.pm[id] = [];
  s.logs[id] = [];
  s.beats[id] = {
    idx: 1,
    goal: '建立第一拍：让主角在开场十分钟内遇上无法回避的麻烦。',
    tension: '中',
    focus: [],
    note: '从零孵化，Showrunner 尚未开跑。'
  };
  s.style[id] = {
    baselineLabel: '尚无基线',
    currentLabel: '尚无样本',
    metrics: [],
    drift: [{ label: '等待第一批正文', note: '写完 3 章后自动生成文风基线。', level: 'stable' }]
  };
  return world;
}

/** 演示模式的导出：字段形状与 Rust 端备份保持一致，方便对照。 */
function demoBackup(world: World): Record<string, unknown> {
  const s = db();
  const chapters = (s.chapters[world.id] ?? []).map((chapter) => ({
    id: chapter.id,
    world_id: world.id,
    idx: chapter.idx,
    title: chapter.title,
    outline: {},
    body_md: chapter.bodyMd ?? '',
    word_count: chapter.wordCount,
    content_hash: '',
    status: 'final',
    origin: 'generated',
    created_at: chapter.updatedAt
  }));
  return {
    world: {
      id: world.id,
      title: world.title,
      premise: world.premise,
      genre: world.genre,
      tags: world.tags,
      tone: world.tone,
      entry_mode: world.entryMode === 'import' ? 'import' : 'scratch',
      canon_rules: [],
      config: {},
      created_at: world.createdAt
    },
    state: {
      world_id: world.id,
      last_applied_chapter: world.chapterCount,
      entities: [],
      relations: [],
      facts: [],
      hooks: [],
      summaries: [],
      setting_changes: []
    },
    chapters,
    issues: [],
    pmMessages: [],
    style: null,
    runs: []
  };
}

function backupFile(worlds: Record<string, unknown>[]): Record<string, unknown> {
  return {
    format: 'worldloom.backup',
    version: 1,
    exportedAt: new Date().toISOString(),
    worlds
  };
}

/* ------------------------------------------------------------------ */
/* 导入预览                                                            */
/* ------------------------------------------------------------------ */

function previewFor(path: string): ImportPreview {
  const base = db().importPreview;
  const filename = path.split(/[\\/]/).pop() || base.filename;
  const lower = filename.toLowerCase();
  const format = lower.endsWith('.md')
    ? 'Markdown'
    : lower.endsWith('.docx')
      ? 'DOCX'
      : lower.endsWith('.epub')
        ? 'EPUB'
        : 'TXT';
  const encoding = /gbk|gb18030|gb2312/.test(lower) ? 'GB18030' : 'UTF-8';
  return { ...clone(base), path, filename, format, encoding };
}

/* ------------------------------------------------------------------ */
/* 任务模拟                                                            */
/* ------------------------------------------------------------------ */

const GENERIC_SCRIPT: [string, string, number, number][] = [
  ['Showrunner', '选拍 · 下一拍「门后的风」', 780, 1520],
  ['Actor', '意图：主角想推开第一扇门', 1180, 2210],
  ['Actor', '意图：门外的人先一步等候', 1090, 2080],
  ['Arbiter', '判定：成功 · 代价「留下痕迹」', 610, 940],
  ['Writer', '起草场景 1/3 · 门与风', 2640, 5120],
  ['Writer', '起草场景 2/3 · 未干的名字', 2810, 5360],
  ['Writer', '起草场景 3/3 · 第一声轻响', 2590, 4980],
  ['Critic', '评审：开场稳，结尾可再收', 910, 1720],
  ['Auditor', '事实核查：0 项疑点', 860, 1630],
  ['Advocate', '无被驳回项', 420, 760],
  ['Judge', '裁定：全部放行', 380, 690],
  ['Archivist', '提交 delta：+6 facts · 2 hooks', 1120, 2140]
];

function genericChapter(worldTitle: string): string {
  return `夜从${worldTitle}的边缘漫上来。

有人推开第一扇门，风先一步进去。桌上的灯晃了一下，照见墙上尚未干透的字迹——那是一个名字，被写了又划掉。

“你确定要从这里开始？”身后的人问。

没有人回答。远处传来一声极轻的响动，像有什么东西，终于开始转动。`;
}

function startGenerate(worldId: string): Job {
  const s = db();
  const world = requireWorld(worldId);
  const chapters = (s.chapters[worldId] ??= []);
  const idx = chapters.reduce((m, c) => Math.max(m, c.idx), 0) + 1;
  const script = worldId === 'w-memory' ? logScript : GENERIC_SCRIPT;
  const job: Job = {
    id: uid('job-gen'),
    kind: 'generate',
    status: 'running',
    stage: 'showrunner',
    progress: 0,
    message: 'Showrunner 正在选拍',
    costCny: 0
  };
  jobs.set(job.id, job);

  const chapterId = uid(`ch-${worldId}`);
  let cost = 0;
  let chapterCreated = false;

  script.forEach((entry, i) => {
    const handle = setTimeout(() => {
      if (job.status !== 'running') return;
      const [agent, action, tokens, ms] = entry;
      cost += 0.02 + (i % 4) * 0.013;
      job.costCny = Number(cost.toFixed(2));
      job.progress = Math.round(((i + 1) / script.length) * 100);
      job.message = action;

      const line: LogLine = { ts: new Date().toISOString(), agent, action, tokens, ms };
      s.logs[worldId] = [...(s.logs[worldId] ?? []), line].slice(-160);
      emit('log://line', line);
      emit('job://thought', {
        jobId: job.id,
        ts: new Date().toLocaleTimeString('zh-CN', { hour12: false }),
        scope: 'generate',
        agent,
        stage: agent,
        kind: i === 0 ? 'thinking' : 'reasoning_delta',
        title: i === 0 ? '请求模型' : '思考中',
        detail:
          i === 0
            ? '先看这一拍要推进什么，再决定谁出手。'
            : `${action}。检查与上一章的衔接、人物动机和伏笔，不急着把矛盾一次写完。`
      });
      emit('job://progress', {
        jobId: job.id,
        stage: agent,
        progress: job.progress,
        message: action,
        costCny: job.costCny
      } satisfies JobProgressPayload);

      if (!chapterCreated && agent.startsWith('Writer')) {
        chapterCreated = true;
        const memory = worldId === 'w-memory';
        const body = memory
          ? `沉钟响过之后，城里的人开始学会在梦里说话。

林昭站在钟下，掌心的银钱还带着体温。白露说，合拢的银钱只认一个主人，而那个人不是他。他没有争辩，只是把银钱重新嵌回钟身的凹槽，听它发出很轻的一声。

“你娘当年也这么做过。”白露在他身后说。

“她做成了吗？”

“她做成了。”白露顿了顿，“所以她死了。”

远处，阿绫抱着一篮白花，从码头那头跑过来。她的鞋湿了，花却一朵没少。`
          : genericChapter(world.title);
        const chapter: Chapter = {
          id: chapterId,
          worldId,
          idx,
          title: memory
            ? `第${cnNumber(idx)}章 银钱与白花`
            : `第${cnNumber(idx)}章 ${idx === 1 ? '第一夜' : '门后的风'}`,
          wordCount: wordCount(body),
          status: 'generating',
          updatedAt: new Date().toISOString(),
          bodyMd: body
        };
        chapters.push(chapter);
        syncWorld(worldId);
        emit('chapter://created', { chapterId, idx } satisfies ChapterCreatedPayload);
      }

      if (i === script.length - 1) {
        // 演示最后一道产品终审：真实链路里它发生在落库之前。
        emit('job://thought', {
          jobId: job.id,
          ts: new Date().toLocaleTimeString('zh-CN', { hour12: false }),
          scope: 'generate',
          agent: 'Producer · 终审',
          stage: 'producer_review',
          kind: 'thought',
          title: '终审通过',
          detail: '方向与 canon 一致，没有为了收束矛盾而偷偷改设定；可以落库。'
        });
        const reviewLine: LogLine = {
          ts: new Date().toISOString(),
          agent: 'producer_review',
          action: '终审 approve：方向与 canon 一致',
          tokens: 260,
          ms: 640
        };
        s.logs[worldId] = [...(s.logs[worldId] ?? []), reviewLine].slice(-160);
        emit('log://line', reviewLine);
        job.status = 'succeeded';
        job.stage = 'done';
        job.progress = 100;
        job.message = `第${cnNumber(idx)}章已完成`;
        const created = chapters.find((c) => c.id === chapterId);
        if (created) created.status = 'final';
        if (world) world.updatedAt = new Date().toISOString();
        detailCost(worldId, cost);
        emit('job://progress', {
          jobId: job.id,
          stage: 'done',
          progress: 100,
          message: job.message,
          costCny: job.costCny
        } satisfies JobProgressPayload);
        clearJobTimers(job.id);
      }
    }, 700 + i * 780);
    track(job.id, handle);
  });

  return job;
}

function detailCost(worldId: string, delta: number): void {
  const detail = db().details[worldId];
  if (detail?.stats) detail.stats.costCny = Number((detail.stats.costCny + delta).toFixed(2));
}

function startImport(worldId: string): Job {
  const s = db();
  const job: Job = {
    id: uid('job-imp'),
    kind: 'import',
    status: 'running',
    stage: 'parse',
    progress: 0,
    message: '解析文本',
    costCny: 0
  };
  jobs.set(job.id, job);

  const stages: { key: string; label: string; progress: number; cost: number }[] = [
    { key: 'parse', label: '切章与归一化', progress: 12, cost: 0.02 },
    { key: 'extract', label: '抽取实体与事实', progress: 42, cost: 0.46 },
    { key: 'reconcile', label: '对齐与裁决', progress: 68, cost: 0.7 },
    { key: 'baseline', label: '锁定基线', progress: 86, cost: 0.86 },
    { key: 'prime', label: '生成续写启动包', progress: 100, cost: 0.94 }
  ];

  stages.forEach((stage, i) => {
    const handle = setTimeout(
      () => {
        if (job.status !== 'running') return;
        job.stage = stage.key;
        job.progress = stage.progress;
        job.costCny = stage.cost;
        job.message = stage.label;
        emit('job://progress', {
          jobId: job.id,
          stage: stage.key,
          progress: stage.progress,
          message: stage.label,
          costCny: stage.cost
        } satisfies JobProgressPayload);

        if (i === stages.length - 1) {
          job.status = 'succeeded';
          job.report = clone(s.importReport);
          materializeImport(worldId);
        }
      },
      500 + i * 1250
    );
    track(job.id, handle);
  });

  return job;
}

/** 把导入结果落进一个空世界，让演示可以完整进入世界页。 */
function materializeImport(worldId: string): void {
  const s = db();
  const world = s.worlds.find((w) => w.id === worldId);
  const detail = s.details[worldId];
  if (!world || !detail) return;
  if ((s.chapters[worldId] ?? []).length > 0) {
    syncWorld(worldId);
    return;
  }

  const source = s.chapters['w-memory'] ?? [];
  s.chapters[worldId] = source.map((c) => ({
    ...clone(c),
    id: `imp-${worldId}-${c.idx}`,
    worldId
  }));

  const remap = <T extends { worldId?: string }>(item: T): T => ({ ...clone(item), worldId });
  if ((s.entities[worldId] ?? []).length === 0) {
    s.entities[worldId] = (s.entities['w-memory'] ?? []).map((e) => remap(e));
    s.facts[worldId] = (s.facts['w-memory'] ?? []).map((f) => remap(f));
    s.hooks[worldId] = (s.hooks['w-memory'] ?? []).map((h) => remap(h));
    s.relations[worldId] = (s.relations['w-memory'] ?? []).map((r) => remap(r));
    s.issues[worldId] = (s.issues['w-memory'] ?? []).map((i) => ({
      ...remap(i),
      id: `imp-${i.id}`,
      chapterId: `imp-${worldId}-${i.chapterIdx}`
    }));
  }

  detail.canonRules = '记忆可买卖但须登记；记忆税一年一缴；缄默会不得直接取走已登记的记忆。';
  detail.styleSample = '雨落在记忆之城的青石板上，声音像有人在很远的地方数钱。';
  world.entryMode = 'import';
  world.updatedAt = new Date().toISOString();
  s.logs[worldId] = [
    {
      ts: new Date().toISOString(),
      agent: 'Ingest',
      action: '导入完成：12 章 · 98,420 字 · 23 条新事实',
      tokens: 0,
      ms: 6250
    }
  ];
  syncWorld(worldId);
}

/* ------------------------------------------------------------------ */
/* invoke                                                              */
/* ------------------------------------------------------------------ */

const AGENT_CATALOG: AgentMeta[] = [
  ['producer', 'Producer', '产品经理 · 对接口', 'medium', '你是这部小说的产品经理……'],
  ['producer_review', 'Producer · 终审', '协作终审', 'medium', '你是产品经理「织理」，现在只做最后一道产品终审……'],
  ['architect', 'Architect', '世界骨架', 'medium', '你是世界架构师……'],
  ['worldsmith', 'Worldsmith', '设定扩充', 'high', '你是世界设定师……'],
  ['casting', 'Casting', '角色铸造', 'low', '你是选角导演……'],
  ['showrunner', 'Showrunner', '节拍', 'medium', '你是总导演……'],
  ['actor', 'Actor', '角色意图', 'off', '你是某个角色的扮演者……'],
  ['arbiter', 'Arbiter', '裁决', 'medium', '你是裁定者……'],
  ['writer', 'Writer', '叙事', 'off', '你是小说写作者……'],
  ['critic', 'Critic', '文笔', 'low', '你是文学评论家……'],
  ['auditor', 'Auditor', '事实', 'high', '你是设定稽核员……'],
  ['advocate', 'Advocate', '辩护', 'medium', '你是辩护律师……'],
  ['judge', 'Judge', '定案', 'off', '纯 Rust 定案，不接模型。'],
  ['archivist', 'Archivist', '归档', 'off', '你是档案管理员……'],
  ['import_plan', 'Librarian', '导入规划', 'low', '你是图书管理员……'],
  ['chapter_split', 'Editor', '按原书结构切章', 'medium', '你是资深图书编辑……'],
  ['import_extract', 'ImportExtract', '旧稿抽取', 'off', '你是旧稿逆向工程师……'],
  ['reconcile', 'Reconcile', '设定对齐', 'medium', '你是设定对齐员……']
].map(([key, name, role, thinking, prompt]) => ({
  key,
  name,
  role,
  llm: key !== 'judge',
  defaultThinking: thinking as AgentMeta['defaultThinking'],
  defaultPrompt: prompt
}));

function demoPmMessages(worldId: string, message: string): PmMessage[] {
  const writeSuggestion: ProducerSuggestion = {
    kind: 'write',
    label: '续写 1 章',
    detail: '顺着当前节拍写下去，保留现有伏笔。',
    assignee: 'showrunner',
    params: { chapters: 1, guidance: message }
  };
  const expandSuggestion: ProducerSuggestion = {
    kind: 'expand_world',
    label: '扩充世界观',
    detail: '补一组能马上用上的设定条目，不推进正文。',
    assignee: 'worldsmith',
    params: { instruction: message, focus: '世界观' }
  };
  const issueSuggestion: ProducerSuggestion = {
    kind: 'review_issues',
    label: '去问题清单拍板',
    detail: '按严重度排好，等你的意见。',
    assignee: 'auditor',
    params: {}
  };
  const styleSuggestion: ProducerSuggestion = {
    kind: 'tune_style',
    label: '调整文风与思考强度',
    detail: '到设置里改 Agent 的提示词或思考强度。',
    assignee: 'producer',
    params: {}
  };

  let reply = '我听见了。你想先动手，还是先补世界？我可以把下一步拆成你能直接点的选项。';
  let suggestions: ProducerSuggestion[] = [writeSuggestion, expandSuggestion, issueSuggestion];

  if (/设定|世界观|扩充|补/.test(message)) {
    reply = '这个方向值得先做。补设定不会推进时间线，也不会把正文写乱；补完再写，章节会稳很多。';
    suggestions = [expandSuggestion, writeSuggestion];
  } else if (/问题|意见|矛盾|审/.test(message)) {
    reply = '先去问题清单看一眼最稳。你可以把不同判断写在「我的意见」里，重写和后续稽核都会带上它。';
    suggestions = [issueSuggestion, writeSuggestion];
  } else if (/风格|文笔|提示词|思考/.test(message)) {
    reply = '这属于产品参数，不用改代码。设置里每个 Agent 都能单独调思考强度和提示词，改完下一轮就生效。';
    suggestions = [styleSuggestion, writeSuggestion];
  } else if (/写|续|章/.test(message)) {
    reply = '可以。现在最顺的是顺着当前节拍写一章，不急着一次铺太开；写完再决定要不要补设定。';
    suggestions = [writeSuggestion, expandSuggestion];
  }

  const nowIso = new Date().toISOString();
  return [
    {
      id: uid('pm-user'),
      worldId,
      role: 'user',
      content: message,
      suggestions: [],
      createdAt: nowIso
    },
    {
      id: uid('pm-pm'),
      worldId,
      role: 'assistant',
      content: reply,
      suggestions,
      createdAt: new Date().toISOString()
    }
  ];
}

export async function demoInvoke(cmd: string, raw: Record<string, unknown>): Promise<unknown> {
  await delay();
  const s = db();
  const args = raw ?? {};

  switch (cmd) {
    case 'world_list':
      return clone(s.worlds);

    case 'world_create': {
      const title = String(args.title ?? '未命名世界').trim() || '未命名世界';
      return clone(
        createDemoWorld({
          title,
          premise: String(args.premise ?? ''),
          genre: String(args.genre ?? '未分类') || '未分类',
          tags: Array.isArray(args.tags) ? (args.tags as string[]) : [],
          tone: String(args.tone ?? '未定') || '未定',
          entryMode: args.entryMode === 'import' ? 'import' : 'scratch'
        })
      );
    }

    case 'world_export': {
      const world = requireWorld(String(args.worldId));
      return backupFile([demoBackup(world)]);
    }

    case 'world_export_all':
      return backupFile(s.worlds.map(demoBackup));

    case 'world_import': {
      const file = (args.bundle ?? {}) as { worlds?: unknown[] };
      const list = Array.isArray(file.worlds) ? file.worlds : [];
      if (list.length === 0) throw new Error('这份备份里没有世界');
      const created: World[] = [];
      for (const item of list) {
        const entry = item as { world?: Record<string, unknown>; chapters?: unknown[] };
        const src = entry.world ?? {};
        const world = createDemoWorld({
          title: String(src.title ?? '导入的世界').trim() || '导入的世界',
          premise: String(src.premise ?? ''),
          genre: String(src.genre ?? '未分类') || '未分类',
          tags: Array.isArray(src.tags) ? (src.tags as string[]) : [],
          tone: String(src.tone ?? '未定') || '未定',
          entryMode: src.entry_mode === 'import' ? 'import' : 'scratch'
        });
        const chapters = (Array.isArray(entry.chapters) ? entry.chapters : []) as Record<
          string,
          unknown
        >[];
        if (chapters.length > 0) {
          const mapped: Chapter[] = chapters.map((chapter, i) => {
            const idx = Number(chapter.idx ?? i + 1);
            return {
              id: `${world.id}-ch-${idx}`,
              worldId: world.id,
              idx,
              title: String(chapter.title ?? `第 ${idx} 章`),
              wordCount: Number(chapter.word_count ?? 0),
              status: 'final',
              updatedAt: String(chapter.created_at ?? new Date().toISOString()),
              bodyMd: String(chapter.body_md ?? '')
            };
          });
          const words = mapped.reduce((sum, chapter) => sum + chapter.wordCount, 0);
          const nowIso = new Date().toISOString();
          world.chapterCount = mapped.length;
          world.updatedAt = nowIso;
          s.chapters[world.id] = mapped;
          s.details[world.id] = {
            ...s.details[world.id],
            chapterCount: mapped.length,
            updatedAt: nowIso,
            stats: { ...s.details[world.id].stats, chapters: mapped.length, words }
          };
        }
        created.push(world);
      }
      return created;
    }

    case 'world_get':
      return clone(requireWorld(String(args.id)));

    case 'world_delete': {
      const id = String(args.id);
      requireWorld(id);
      s.worlds = s.worlds.filter((world) => world.id !== id);
      delete s.details[id];
      delete s.entities[id];
      delete s.facts[id];
      delete s.hooks[id];
      delete s.relations[id];
      delete s.chapters[id];
      delete s.issues[id];
      delete s.pm[id];
      delete s.logs[id];
      delete s.beats[id];
      delete s.style[id];
      return true;
    }

    case 'world_stats':
      return clone(requireWorld(String(args.id)).stats);

    case 'entities_list': {
      const worldId = String(args.worldId);
      let list = clone(s.entities[worldId] ?? []);
      const kind = args.kind ? String(args.kind) : null;
      if (kind) list = list.filter((e) => e.kind === kind);
      return list;
    }

    case 'facts_list': {
      const worldId = String(args.worldId);
      let list = clone(s.facts[worldId] ?? []);
      const subjectId = args.subjectId ? String(args.subjectId) : null;
      if (subjectId) list = list.filter((f) => f.subjectId === subjectId);
      if (args.activeOnly) list = list.filter((f) => f.validUntilChapter === null);
      return list;
    }

    case 'hooks_list':
      return clone(s.hooks[String(args.worldId)] ?? []);

    case 'relations_list':
      return clone(s.relations[String(args.worldId)] ?? []);

    case 'graph_get': {
      const worldId = String(args.worldId);
      const entities = s.entities[worldId] ?? [];
      const relations = s.relations[worldId] ?? [];
      return {
        nodes: entities.map((e) => ({ id: e.id, name: e.name, kind: e.kind })),
        edges: relations.map((r) => ({
          id: r.id,
          src: r.srcId,
          dst: r.dstId,
          label: r.label,
          strength: r.strength
        }))
      };
    }

    case 'chapters_list': {
      const worldId = String(args.worldId);
      const list = (s.chapters[worldId] ?? [])
        .slice()
        .sort((a, b) => a.idx - b.idx)
        .map((c) => ({
          id: c.id,
          worldId: c.worldId,
          idx: c.idx,
          title: c.title,
          wordCount: c.wordCount,
          status: c.status,
          updatedAt: c.updatedAt
        }));
      return list;
    }

    case 'chapter_get': {
      const id = String(args.id);
      for (const worldId of Object.keys(s.chapters)) {
        const found = s.chapters[worldId].find((c) => c.id === id);
        if (found) return clone(found);
      }
      throw new Error(`章节不存在：${id}`);
    }

    case 'chapter_save': {
      const id = String(args.id);
      const body = String(args.bodyMd ?? '');
      for (const worldId of Object.keys(s.chapters)) {
        const found = s.chapters[worldId].find((c) => c.id === id);
        if (found) {
          found.bodyMd = body;
          found.wordCount = wordCount(body);
          found.status = 'final';
          found.updatedAt = new Date().toISOString();
          syncWorld(worldId);
          return clone(found);
        }
      }
      throw new Error(`章节不存在：${id}`);
    }

    case 'issues_list': {
      const worldId = String(args.worldId);
      let list = clone(s.issues[worldId] ?? []);
      const status = args.status ? String(args.status) : null;
      if (status) list = list.filter((i) => i.status === status);
      return list;
    }

    case 'issue_update': {
      const id = String(args.id);
      const action = String(args.action);
      for (const worldId of Object.keys(s.issues)) {
        const found = s.issues[worldId].find((i) => i.id === id);
        if (!found) continue;
        if (action === 'dismiss') found.status = 'dismissed';
        else if (action === 'resolve') found.status = 'resolved';
        else if (action === 'rewrite') found.status = 'auto_fixed';
        syncWorld(worldId);
        return clone(found);
      }
      throw new Error(`问题不存在：${id}`);
    }

    case 'issue_comment': {
      const id = String(args.id);
      const note = String(args.note ?? '');
      for (const worldId of Object.keys(s.issues)) {
        const found = s.issues[worldId].find((i) => i.id === id);
        if (!found) continue;
        found.userNote = note;
        syncWorld(worldId);
        return clone(found);
      }
      throw new Error(`问题不存在：${id}`);
    }

    case 'issue_rewrite': {
      const id = String(args.id);
      for (const worldId of Object.keys(s.issues)) {
        const found = s.issues[worldId].find((i) => i.id === id);
        if (!found) continue;
        found.status = 'auto_fixed';
        syncWorld(worldId);
        return {
          saved: true,
          blockers: 0,
          issues: 0,
          costCny: 0.06,
          message: '演示模式：重写已完成，原文已更新'
        };
      }
      throw new Error(`问题不存在：${id}`);
    }

    case 'agent_catalog':
      return clone(AGENT_CATALOG);

    case 'pm_history': {
      const worldId = String(args.worldId);
      return clone(s.pm[worldId] ?? []);
    }

    case 'pm_clear': {
      const worldId = String(args.worldId);
      s.pm[worldId] = [];
      return;
    }

    case 'pm_chat': {
      const worldId = String(args.worldId);
      requireWorld(worldId);
      emit('job://thought', {
        jobId: 'pm',
        ts: new Date().toLocaleTimeString('zh-CN', { hour12: false }),
        scope: 'pm',
        agent: 'Producer',
        stage: 'pm',
        kind: 'reasoning_delta',
        title: '思考中',
        detail: '先接住用户的意思：他想要的是下一步，而不是一堆参数。判断该续写、补设定，还是先过问题清单。'
      });
      const messages = demoPmMessages(worldId, String(args.message ?? ''));
      s.pm[worldId] = [...(s.pm[worldId] ?? []), ...messages];
      const reply = messages.at(-1);
      // 演示模式也走同一套「产品经理直接派活」的体验：命令句直接开工。
      const text = String(args.message ?? '').trim();
      const selected = (args.selected ?? null) as ProducerSuggestion | null;
      // 用户点选建议时，消息是系统代写的「就按…来」，不能按提问句处理。
      const question =
        !selected && /[?？]|怎么|哪些|看看|要不要|能不能/.test(text);
      const intent =
        selected?.kind ??
        (/续写|写一|写两|写三|接着写/.test(text)
          ? 'write'
          : /补|设定|世界观|扩充|扩写|改/.test(text)
            ? 'expand_world'
            : '');
      if (reply && intent && !question && s.settings.generation.producerAuto) {
        const index = reply.suggestions.findIndex((item) => item.kind === intent);
        if (index >= 0) {
          const outcome = (await demoInvoke('pm_dispatch', {
            worldId,
            suggestion: reply.suggestions[index],
            autonomyMode: args.autonomyMode
          })) as { jobId: string; message: string };
          reply.suggestions[index] = {
            ...reply.suggestions[index],
            status: 'dispatched',
            jobId: outcome.jobId
          };
          reply.content = `${reply.content}\n\n${outcome.message}`;
        }
      }
      if (reply) {
        s.logs[worldId] = [
          ...(s.logs[worldId] ?? []),
          {
            ts: new Date().toISOString(),
            agent: 'Producer',
            action: '陪你聊了一轮，给出下一步选项',
            tokens: 420,
            ms: 880
          }
        ];
        emit('log://line', s.logs[worldId].at(-1));
      }
      return clone(messages);
    }

    case 'pm_dispatch': {
      const worldId = String(args.worldId);
      requireWorld(worldId);
      const suggestion = (args.suggestion ?? {}) as ProducerSuggestion;
      const kind = String(suggestion.kind ?? 'freeform');
      const assignee = String(
        suggestion.assignee ??
          (kind === 'write'
            ? 'showrunner'
            : kind === 'expand_world'
              ? 'worldsmith'
              : kind === 'review_issues'
                ? 'auditor'
                : 'producer')
      );
      if (kind === 'write') {
        const job = startGenerate(worldId);
        return {
          kind,
          assignee,
          jobId: job.id,
          message: '已经交给 Showrunner 带队的写作组，写出下一章。',
          navigate: ''
        };
      }
      if (kind === 'expand_world') {
        const instruction = String(
          suggestion.params?.instruction ?? suggestion.detail ?? suggestion.label ?? ''
        );
        const job: Job = {
          id: uid('job-expand'),
          kind: 'expand',
          status: 'running',
          stage: 'worldsmith',
          progress: 8,
          message: 'Worldsmith 正在补设定',
          costCny: 0
        };
        jobs.set(job.id, job);
        emit('job://progress', {
          jobId: job.id,
          stage: 'worldsmith',
          progress: 8,
          message: job.message,
          costCny: job.costCny
        } satisfies JobProgressPayload);
        const handle = setTimeout(async () => {
          emit('job://thought', {
            jobId: job.id,
            ts: new Date().toLocaleTimeString('zh-CN', { hour12: false }),
            scope: 'expand',
            agent: 'Worldsmith',
            stage: 'worldsmith',
            kind: 'reasoning_delta',
            title: '思考中',
            detail: `只补新增项，不推翻现有 canon。按「${instruction.slice(0, 40)}」拆成可查的规则与地点。`
          });
          await demoInvoke('world_expand', { worldId, instruction });
          job.status = 'succeeded';
          job.stage = 'done';
          job.progress = 100;
          job.message = '设定已扩充';
          job.costCny = 0.12;
          emit('job://progress', {
            jobId: job.id,
            stage: 'done',
            progress: 100,
            message: job.message,
            costCny: job.costCny
          } satisfies JobProgressPayload);
        }, 400);
        track(job.id, handle);
        return {
          kind,
          assignee,
          jobId: job.id,
          message: '已经交给 Worldsmith 的设定组，按你的方向补设定。',
          navigate: ''
        };
      }
      if (kind === 'review_issues') {
        return {
          kind,
          assignee,
          jobId: '',
          message: '我把问题清单整理好，等你去拍板。',
          navigate: `/issues/${worldId}`
        };
      }
      if (kind === 'tune_style') {
        return {
          kind,
          assignee,
          jobId: '',
          message: '这是产品参数，需要你到设置里定。',
          navigate: '/settings'
        };
      }
      return {
        kind: 'freeform',
        assignee: '',
        jobId: '',
        message: '这条我先记下，等你给更明确的方向。',
        navigate: ''
      };
    }

    case 'world_expand': {
      const worldId = String(args.worldId);
      const instruction = String(args.instruction ?? '');
      const detail = requireWorld(worldId);
      const nowIso = new Date().toISOString();
      const entities = (s.entities[worldId] ??= []);
      const facts = (s.facts[worldId] ??= []);
      const seed: Entity = {
        id: uid('ent'),
        worldId,
        kind: 'location',
        name: '补写的地点',
        aliases: [],
        oneLiner: instruction || '按你的方向新增的世界条目',
        sheet: { source: '产品经理扩充' },
        origin: 'derived',
        status: 'active',
        firstAppearanceChapter: 0,
        updatedAt: nowIso
      };
      entities.push(seed);
      const fact: Fact = {
        id: uid('fact'),
        worldId,
        subjectId: seed.id,
        subjectName: seed.name,
        predicate: '用途',
        objectText: instruction || '补完的设定',
        factType: 'canon',
        confidence: 0.95,
        origin: 'derived',
        sourceChapter: detail.stats.chapters,
        validFromChapter: Math.max(1, detail.stats.chapters),
        validUntilChapter: null,
        locked: true
      };
      facts.push(fact);
      detail.stats.entities = entities.length;
      detail.stats.facts = facts.length;
      syncWorld(worldId);
      s.logs[worldId] = [
        ...(s.logs[worldId] ?? []),
        {
          ts: new Date().toISOString(),
          agent: 'Worldsmith',
          action: `按「${instruction.slice(0, 18) || '你的方向'}」补了 1 个实体、1 条 canon`,
          tokens: 1120,
          ms: 2400
        }
      ];
      emit('log://line', s.logs[worldId].at(-1));
      return {
        summary: '演示模式：已补一条世界观设定',
        entities: 1,
        relations: 0,
        facts: 1,
        hooks: 0,
        skipped: [],
        costCny: 0.12
      };
    }

    case 'audit_run': {
      const worldId = String(args.worldId);
      const job: Job = {
        id: uid('job-audit'),
        kind: 'audit',
        status: 'running',
        stage: 'lint',
        progress: 0,
        message: 'L0 文本 Lint',
        costCny: 0
      };
      jobs.set(job.id, job);
      const steps = [
        ['L0 文本 Lint', 18],
        ['L1 结构 Lint', 42],
        ['L2 语义稽核', 74],
        ['L3 确定性门', 92],
        ['体检报告', 100]
      ] as const;
      steps.forEach(([label, progress], i) => {
        const handle = setTimeout(() => {
          if (job.status !== 'running') return;
          job.stage = label;
          job.progress = progress;
          job.message = label;
          job.costCny = Number((0.02 + i * 0.19).toFixed(2));
          if (progress === 100) job.status = 'succeeded';
          emit('job://progress', {
            jobId: job.id,
            stage: label,
            progress,
            message: label,
            costCny: job.costCny
          } satisfies JobProgressPayload);
          if (progress === 100) {
            emit('job://done', { jobId: job.id, chapters: 0, costCny: job.costCny });
          }
        }, 300 + i * 520);
        track(job.id, handle);
      });
      return { jobId: job.id };
    }

    case 'generate_start': {
      const worldId = String(args.worldId);
      requireWorld(worldId);
      const job = startGenerate(worldId);
      return { jobId: job.id };
    }

    case 'job_cancel': {
      const jobId = String(args.jobId);
      const job = jobs.get(jobId);
      clearJobTimers(jobId);
      if (job) {
        job.status = 'cancelled';
        job.stage = 'paused';
        job.message = '已暂停，可随时继续';
        emit('job://progress', {
          jobId,
          stage: 'paused',
          progress: job.progress,
          message: job.message,
          costCny: job.costCny
        } satisfies JobProgressPayload);
      }
      return;
    }

    case 'job_status': {
      const job = jobs.get(String(args.jobId));
      if (!job) throw new Error('任务不存在');
      return clone(job);
    }

    case 'import_plan': {
      const inputFiles = Array.isArray(args.files)
        ? (args.files as { name: string; relativePath?: string }[])
        : [];
      if (inputFiles.length === 0) throw new Error('没有选择任何文件');
      const hint = String(args.hint ?? '');
      const sessionId = uid('import');
      const files = inputFiles.map((file, index) => {
        const path = file.relativePath || file.name;
        const lower = path.toLowerCase();
        const role = /设定|人物|大纲|世界观|setting|character|outline|lore/.test(lower)
          ? ('settings' as const)
          : /草稿|编辑区|未入正文|draft|scratch|editing/.test(lower)
            ? ('draft' as const)
            : ('manuscript' as const);
        return {
          path,
          name: file.name,
          relativePath: path,
          format: 'txt',
          encoding: 'UTF-8',
          wordCount: 12_000 + index * 3_400,
          role,
          reason: '演示模式：按文件名判断'
        };
      });
      const manuscript = files.find((file) => file.role === 'manuscript');
      const draftFile = files.find((file) => file.role === 'draft');
      const source = manuscript ?? draftFile ?? files[0];
      const base = db().importPreview;
      const chapters = clone(base.chapters).map((chapter, index) => ({
        idx: index + 1,
        title: chapter.title,
        wordCount: chapter.wordCount,
        draft: !manuscript && Boolean(draftFile),
        sourceFile: source.path,
        level: 1
      }));
      const tags = /BL|耽美/.test(hint) ? ['硬科幻', 'BL', '群像'] : ['硬科幻', '群像'];
      const plan: ImportPlan = {
        sessionId,
        title: '记忆之城',
        premise: '一座靠出售记忆维持运转的城市，记忆贩子买到了自己七岁那年的死讯。',
        genre: '科幻',
        tags,
        tone: '冷峻克制',
        notes: '演示模式：设定集单独对齐，编辑区草稿接在正文末尾。',
        files,
        chapters,
        settingsText: '记忆可买卖，但必须登记；无名者不得进入档案馆。',
        totalWords: chapters.reduce((sum, chapter) => sum + chapter.wordCount, 0),
        warnings: [],
        usedAgent: true,
        agentSplit: true,
        planCost: 0
      };
      plans.set(sessionId, plan);
      return clone(plan);
    }

    case 'import_resplit': {
      const plan = plans.get(String(args.sessionId));
      if (!plan) throw new Error('导入会话已失效，请重新选择文件');
      const overrides = Array.isArray(args.roles)
        ? (args.roles as { path: string; role: 'settings' | 'manuscript' | 'draft' | 'ignore' }[])
        : [];
      for (const override of overrides) {
        const file = plan.files.find((item) => item.path === override.path);
        if (file) {
          file.role = override.role;
          file.reason = '演示模式：手动指定';
        }
      }
      const settingsFiles = plan.files.filter((file) => file.role === 'settings');
      plan.settingsText = settingsFiles
        .map((file) => `## ${file.path}\n（演示模式：这里的设定会锁为 canon）`)
        .join('\n\n');
      const hasManuscript = plan.files.some((file) => file.role === 'manuscript');
      plan.chapters = plan.chapters.map((chapter) => ({
        ...chapter,
        draft: !hasManuscript && plan.files.some((file) => file.role === 'draft')
      }));
      plans.set(plan.sessionId, plan);
      return clone(plan);
    }

    case 'import_run_plan': {
      const worldId = String(args.worldId);
      const detail = requireWorld(worldId);
      const plan = plans.get(String(args.sessionId));
      if (plan) {
        const meta = (args.meta ?? {}) as {
          title?: string;
          premise?: string;
          genre?: string;
          tags?: string[];
          tone?: string;
        };
        detail.title = meta.title?.trim() || detail.title;
        detail.premise = meta.premise?.trim() || detail.premise;
        detail.genre = meta.genre?.trim() || detail.genre;
        detail.tone = meta.tone?.trim() || detail.tone;
        detail.tags = Array.isArray(meta.tags) && meta.tags.length > 0 ? meta.tags : plan.tags;
        const world = db().worlds.find((item) => item.id === worldId);
        if (world) {
          world.title = detail.title;
          world.premise = detail.premise;
          world.genre = detail.genre;
          world.tone = detail.tone;
          world.tags = detail.tags;
        }
      }
      plans.delete(String(args.sessionId));
      const job = startImport(worldId);
      return { jobId: job.id };
    }

    case 'import_preview':
      return previewFor(String(args.path ?? '记忆之城_全本.txt'));

    case 'import_run': {
      const worldId = String(args.worldId);
      requireWorld(worldId);
      const job = startImport(worldId);
      return { jobId: job.id };
    }

    case 'settings_get':
      return clone(s.settings);

    case 'settings_set': {
      const patch = (args.patch ?? {}) as Partial<Settings>;
      s.settings = {
        provider: { ...s.settings.provider, ...(patch.provider ?? {}) },
        generation: { ...s.settings.generation, ...(patch.generation ?? {}) },
        audit: { ...s.settings.audit, ...(patch.audit ?? {}) },
        import: { ...s.settings.import, ...(patch.import ?? {}) },
        limits: { ...s.settings.limits, ...(patch.limits ?? {}) },
        agents: { ...s.settings.agents, ...(patch.agents ?? {}) }
      };
      return clone(s.settings);
    }

    case 'style_get': {
      const worldId = String(args.worldId);
      return clone(
        s.style[worldId] ?? {
          baselineLabel: '尚无基线',
          currentLabel: '尚无样本',
          metrics: [],
          drift: []
        }
      );
    }

    case 'console_state': {
      const worldId = String(args.worldId);
      requireWorld(worldId);
      const fresh = worldId !== 'w-memory';
      return clone({
        logs: s.logs[worldId] ?? [],
        beat: s.beats[worldId] ?? {
          idx: 1,
          goal: '等待第一次选拍。',
          tension: '中',
          focus: [],
          note: ''
        },
        agents: fresh
          ? s.agents.map((agent) => ({ ...agent, status: 'idle' as const, lastOutput: '' }))
          : s.agents
      });
    }

    default:
      throw new Error(`未知命令：${cmd}`);
  }
}
