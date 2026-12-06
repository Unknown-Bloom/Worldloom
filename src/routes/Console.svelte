<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import type {
    AgentState,
    Autonomy,
    Beat,
    ChapterCreatedPayload,
    ChapterMeta,
    JobProgressPayload,
    LogLine,
    Settings,
    WorldDetail
  } from '../lib/types';
  import { invoke, listen, type UnlistenFn } from '../lib/bridge';
  import { navigate } from '../lib/router.svelte';
  import { rememberWorld } from '../lib/session.svelte';
  import { toast } from '../lib/toast.svelte';
  import { fmtCny, fmtNum } from '../lib/labels';
  import TopBar from '../lib/components/TopBar.svelte';
  import Badge from '../lib/components/Badge.svelte';
  import LogStream from '../lib/components/LogStream.svelte';
  import AgentRoster from '../lib/components/AgentRoster.svelte';
  import Empty from '../lib/components/Empty.svelte';
  import Icon from '../lib/components/Icon.svelte';

  interface Props {
    worldId: string;
  }
  let { worldId }: Props = $props();

  interface ConsoleState {
    logs: LogLine[];
    beat: Beat;
    agents: AgentState[];
  }

  const autonomyOptions = [
    { value: 'confirm', label: '逐章确认', hint: '每章等你点头' },
    { value: 'semi', label: '半自动', hint: '每章停一次' },
    { value: 'auto', label: '全自动', hint: '跑完整卷' }
  ] as const;

  let world = $state<WorldDetail | null>(null);
  let chapters = $state<ChapterMeta[]>([]);
  let agents = $state<AgentState[]>([]);
  let beat = $state<Beat | null>(null);
  let logs = $state<LogLine[]>([]);
  let loading = $state(true);
  let failed = $state(false);
  let autonomy = $state<Autonomy>('semi');
  let running = $state(false);
  let paused = $state(false);
  let jobId = '';
  let jobCost = $state(0);
  let progressPct = $state(0);
  let stageText = $state('待命 · 还没开拍');
  let budgetCap = 8;
  const unlisteners: UnlistenFn[] = [];

  const currentChapter = $derived(chapters.length ? Math.max(...chapters.map((c) => c.idx)) : 0);
  const baseCost = $derived(world?.stats.costCny ?? 0);
  const spent = $derived(baseCost + jobCost);
  const budgetPct = $derived(Math.min(100, (spent / budgetCap) * 100));

  const roster = $derived.by(() => {
    if (!running) return agents;
    const base = (name: string) => name.split('·')[0].split(' ')[0];
    const last = logs.at(-1);
    const touched = new Set(logs.map((line) => base(line.agent)));
    return agents.map((agent) => {
      const key = base(agent.name);
      if (last && base(last.agent) === key) {
        return { ...agent, status: 'running' as const, lastOutput: last.action };
      }
      if (touched.has(key)) return { ...agent, status: 'done' as const };
      return { ...agent, status: 'idle' as const };
    });
  });

  onMount(() => {
    rememberWorld(worldId);
    void load();
    void bindEvents();
  });

  onDestroy(() => {
    unlisteners.forEach((off) => off());
  });

  async function bindEvents(): Promise<void> {
    unlisteners.push(
      await listen<LogLine>('log://line', (line) => {
        logs = [...logs, line];
      })
    );
    unlisteners.push(
      await listen<JobProgressPayload>('job://progress', (payload) => {
        if (jobId && payload.jobId !== jobId) return;
        progressPct = payload.progress;
        jobCost = payload.costCny;
        stageText = payload.message;
        if (payload.stage === 'paused') {
          running = false;
          paused = true;
        } else if (payload.progress >= 100) {
          running = false;
          paused = false;
          agents = agents.map((agent) =>
            agent.status === 'idle' ? { ...agent, status: 'done' as const } : agent
          );
          stageText = `${payload.message} · 已归档`;
        }
      })
    );
    unlisteners.push(
      await listen<ChapterCreatedPayload>('chapter://created', (payload) => {
        toast(`第 ${payload.idx} 章落笔，正在归档`);
        void refreshChapters();
      })
    );
    // 失败必须落到界面上：否则进度条卡在 60% 不动，用户以为还在写。
    unlisteners.push(
      await listen<{ jobId: string; message: string }>('job://error', (payload) => {
        if (jobId && payload.jobId !== jobId) return;
        running = false;
        paused = false;
        progressPct = 0;
        stageText = '已中止';
        toast(`生成失败：${payload.message}`, 'error');
      })
    );
    unlisteners.push(
      await listen<{ jobId: string; reason: string; chapter: number }>('job://paused', (payload) => {
        if (jobId && payload.jobId !== jobId) return;
        running = false;
        paused = true;
        stageText = `第 ${payload.chapter} 章暂停：${payload.reason}`;
      })
    );
    unlisteners.push(
      await listen<{ jobId: string; chapters: number; costCny: number }>('job://done', (payload) => {
        if (jobId && payload.jobId !== jobId) return;
        running = false;
        paused = false;
        jobCost = payload.costCny;
        progressPct = 100;
        stageText = `本轮完成 ${payload.chapters} 章`;
        void refreshChapters();
      })
    );
  }

  async function load(): Promise<void> {
    loading = true;
    failed = false;
    try {
      const [detail, chapterList, state, settings] = await Promise.all([
        invoke<WorldDetail>('world_get', { id: worldId }),
        invoke<ChapterMeta[]>('chapters_list', { worldId }),
        invoke<ConsoleState>('console_state', { worldId }),
        invoke<Settings>('settings_get')
      ]);
      world = detail;
      chapters = chapterList;
      agents = state.agents;
      beat = state.beat;
      logs = state.logs;
      // 首屏文案要跟数据一致：已经有章节就别再显示"尚未选拍"。
      const written = chapterList.length;
      if (written > 0) stageText = `待命 · 已写 ${written} 章`;
      if (state.beat?.idx) stageText = `待命 · 下一拍为第 ${state.beat.idx} 章`;
      autonomy = settings.generation.autonomy;
    } catch (error) {
      failed = true;
      toast(`控制台未接通：${(error as Error).message}`, 'error');
    } finally {
      loading = false;
    }
  }

  async function refreshChapters(): Promise<void> {
    try {
      chapters = await invoke<ChapterMeta[]>('chapters_list', { worldId });
    } catch {
      /* 忽略刷新失败 */
    }
  }

  async function changeAutonomy(value: Autonomy): Promise<void> {
    autonomy = value;
    try {
      await invoke<Settings>('settings_set', { patch: { generation: { autonomy: value } } });
    } catch {
      /* 演示模式下静默 */
    }
  }

  async function start(): Promise<void> {
    if (running || !world) return;
    paused = false;
    jobId = '';
    jobCost = 0;
    progressPct = 0;
    stageText = '正在唤醒 Showrunner';
    try {
      const result = await invoke<{ jobId: string }>('generate_start', {
        worldId,
        chapters: 1,
        autonomy
      });
      jobId = result.jobId;
      running = true;
      toast('世界开始自行生长');
    } catch (error) {
      running = false;
      stageText = '启动失败';
      toast(`没能启动：${(error as Error).message}`, 'error');
    }
  }

  async function pause(): Promise<void> {
    if (!running) return;
    try {
      await invoke('job_cancel', { jobId });
      running = false;
      paused = true;
      stageText = '已暂停 · 可再次开始';
    } catch (error) {
      toast(`暂停失败：${(error as Error).message}`, 'error');
    }
  }

  async function stop(): Promise<void> {
    try {
      if (jobId) await invoke('job_cancel', { jobId });
    } catch {
      /* 已结束的任务无需取消 */
    }
    running = false;
    paused = false;
    jobId = '';
    progressPct = 0;
    stageText = '已停止 · 世界静止';
  }
</script>

<div class="wrap page">
  <TopBar title="控制台" eyebrow={world?.title ?? 'CONSOLE'} back={`/world/${worldId}`} />

  {#if loading}
    <div class="loading-line">正在接通织机</div>
  {:else if failed || !world}
    <Empty line="织机没有回应。" hint="检查设置里的模型源，或回到书架。" />
    <div class="center-action">
      <button class="btn btn-sm" type="button" onclick={() => navigate('/settings')}>去设置</button>
    </div>
  {:else}
    <section class="status-card">
      <div class="stage-line">
        <span class="lamp" class:live={running} aria-hidden="true"></span>
        <span class="stage-text">{stageText}</span>
        <span class="stage-chapter">{currentChapter ? `第 ${currentChapter} 章` : '尚未开篇'}</span>
      </div>

      <div class="status-nums">
        <div class="snum">
          <span class="snum-label">本次花费</span>
          <span class="snum-value">{fmtCny(jobCost)}</span>
        </div>
        <div class="snum">
          <span class="snum-label">累计花费</span>
          <span class="snum-value">{fmtCny(spent)}</span>
        </div>
        <div class="snum">
          <span class="snum-label">已写章节</span>
          <span class="snum-value">{fmtNum(chapters.length)}</span>
        </div>
      </div>

      <div class="budget">
        <div class="budget-line">
          <span>预算</span>
          <span class="mono">{fmtCny(spent)} / {fmtCny(budgetCap)}</span>
        </div>
        <div class="progress">
          <div class="progress-fill" class:progress-fill--cinnabar={budgetPct > 80} style={`width:${budgetPct}%`}></div>
        </div>
      </div>

      {#if running}
        <div class="run-progress">
          <div class="progress"><div class="progress-fill progress-fill--moss" style={`width:${progressPct}%`}></div></div>
          <span class="run-pct mono">{progressPct}%</span>
        </div>
      {/if}
    </section>

    <section class="block">
      <div class="block-head">
        <h2 class="section-title">自治档位</h2>
        <span class="hint">Agent 自己在跑，你只定边界</span>
      </div>
      <div class="autonomy">
        {#each autonomyOptions as option (option.value)}
          <button
            type="button"
            class="autonomy-btn"
            class:chosen={autonomy === option.value}
            aria-pressed={autonomy === option.value}
            onclick={() => changeAutonomy(option.value)}
          >
            <span class="autonomy-label">{option.label}</span>
            <span class="autonomy-hint">{option.hint}</span>
          </button>
        {/each}
      </div>
    </section>

    <section class="block">
      <div class="block-head">
        <h2 class="section-title">运行日志</h2>
        <span class="live-tag" class:live={running}>{running ? 'LIVE' : 'IDLE'}</span>
      </div>
      <LogStream {logs} />
      <div class="controls">
        <button class="btn btn-primary" type="button" disabled={running} onclick={start}>
          <Icon name="play" size={14} />
          {running ? '正在跑' : '开始'}
        </button>
        <button class="btn" type="button" disabled={!running} onclick={pause}>
          <Icon name="pause" size={14} />
          暂停
        </button>
        <button class="btn btn-danger" type="button" disabled={!running} onclick={stop}>
          <Icon name="stop" size={14} />
          停止
        </button>
      </div>
      {#if paused}
        <p class="hint paused-note">已暂停在第 {currentChapter} 章之后。再次开始时，世界会从悬置点接着长。</p>
      {/if}
    </section>

    {#if beat}
      <section class="block">
        <div class="block-head">
          <h2 class="section-title">下一拍</h2>
          <span class="hint">Showrunner 的节拍卡</span>
        </div>
        <article class="card beat">
          <header class="beat-head">
            <span class="beat-index">BEAT {String(beat.idx).padStart(2, '0')}</span>
            <div class="beat-tags">
              <Badge label={`张力 ${beat.tension}`} tone={beat.tension === '高' ? 'major' : 'rumor'} />
              {#each beat.focus as name (name)}
                <span class="focus-chip">{name}</span>
              {/each}
            </div>
          </header>
          <p class="beat-goal">{beat.goal}</p>
          {#if beat.note}<p class="beat-note">{beat.note}</p>{/if}
        </article>
      </section>
    {/if}

    <section class="block">
      <div class="block-head">
        <h2 class="section-title">Agent 编制</h2>
        <span class="hint">{agents.length} 个角色 · 点击查看最近输出</span>
      </div>
      <AgentRoster agents={roster} />
    </section>

    <div class="thread-knot console-foot">SHOWRUNNER · WRITER · AUDITOR</div>
  {/if}
</div>

<style>
  .status-card {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 14px;
    background: var(--paper-card);
    border: 1px solid var(--hairline);
    border-left: 2px solid var(--cinnabar);
    border-radius: var(--radius);
    margin-bottom: 20px;
  }

  .stage-line {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .lamp {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    border: 1px solid var(--ink-3);
    flex: none;
  }

  .lamp.live {
    background: var(--cinnabar);
    border-color: var(--cinnabar);
    box-shadow: 0 0 0 3px rgba(166, 61, 47, 0.14);
    animation: live 1.2s ease-in-out infinite alternate;
  }

  @keyframes live {
    from {
      opacity: 0.5;
    }
    to {
      opacity: 1;
    }
  }

  .stage-text {
    font-size: 13.5px;
    letter-spacing: 0.03em;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .stage-chapter {
    margin-left: auto;
    font-family: var(--sans);
    font-size: 10.5px;
    color: var(--ink-3);
    white-space: nowrap;
  }

  .status-nums {
    display: flex;
    border-top: 1px solid var(--hairline);
    padding-top: 10px;
  }

  .snum {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding-left: 12px;
    border-left: 1px solid var(--hairline);
  }

  .snum:first-child {
    padding-left: 0;
    border-left: 0;
  }

  .snum-label {
    font-family: var(--sans);
    font-size: 9.5px;
    letter-spacing: 0.12em;
    color: var(--ink-3);
  }

  .snum-value {
    font-family: var(--serif);
    font-size: 17px;
    font-variant-numeric: tabular-nums;
  }

  .budget {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .budget-line {
    display: flex;
    justify-content: space-between;
    font-family: var(--sans);
    font-size: 10px;
    letter-spacing: 0.06em;
    color: var(--ink-3);
  }

  .budget-line .mono {
    font-variant-numeric: tabular-nums;
  }

  .run-progress {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .run-progress .progress {
    flex: 1;
  }

  .run-pct {
    font-family: var(--sans);
    font-size: 9.5px;
    color: var(--ink-3);
    width: 30px;
    text-align: right;
  }

  .block {
    margin-bottom: 22px;
  }

  .block-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
    padding-bottom: 8px;
    border-bottom: 1px solid var(--hairline);
    margin-bottom: 10px;
  }

  .block-head .hint {
    font-size: 9.5px;
    text-align: right;
  }

  .live-tag {
    font-family: var(--mono);
    font-size: 9px;
    letter-spacing: 0.14em;
    color: var(--ink-3);
    padding: 1px 6px;
    border: 1px solid var(--hairline);
    border-radius: 2px;
  }

  .live-tag.live {
    color: var(--cinnabar);
    border-color: rgba(166, 61, 47, 0.4);
  }

  .autonomy {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 8px;
  }

  .autonomy-btn {
    display: flex;
    flex-direction: column;
    gap: 3px;
    align-items: flex-start;
    padding: 9px 10px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: transparent;
    cursor: pointer;
    text-align: left;
    transition: all 0.18s var(--ease);
  }

  .autonomy-btn:hover {
    border-color: var(--ink-2);
  }

  .autonomy-btn.chosen {
    border-left: 2px solid var(--cinnabar);
    border-color: rgba(166, 61, 47, 0.35);
    background: var(--cinnabar-soft);
    padding-left: 9px;
  }

  .autonomy-label {
    font-family: var(--sans);
    font-size: 12px;
    letter-spacing: 0.05em;
    color: var(--ink);
  }

  .autonomy-hint {
    font-family: var(--sans);
    font-size: 9px;
    letter-spacing: 0.02em;
    color: var(--ink-3);
  }

  .controls {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 8px;
    margin-top: 10px;
  }

  .paused-note {
    margin-top: 8px;
    text-align: center;
  }

  .beat {
    padding: 13px 14px;
  }

  .beat-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
  }

  .beat-index {
    font-family: var(--mono);
    font-size: 9px;
    letter-spacing: 0.18em;
    color: var(--ink-3);
  }

  .beat-tags {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
  }

  .focus-chip {
    font-family: var(--sans);
    font-size: 10px;
    color: var(--indigo);
    padding: 1px 7px;
    border: 1px solid rgba(44, 74, 99, 0.24);
    border-radius: 2px;
    background: var(--indigo-soft);
  }

  .beat-goal {
    margin-top: 9px;
    font-size: 13.5px;
    line-height: 1.85;
    color: var(--ink);
  }

  .beat-note {
    margin-top: 7px;
    padding-top: 7px;
    border-top: 1px dashed var(--hairline);
    font-size: 11.5px;
    line-height: 1.75;
    color: var(--ink-3);
  }

  .center-action {
    display: flex;
    justify-content: center;
    padding-bottom: 20px;
  }

  .console-foot {
    margin-top: 26px;
  }

  @media (max-width: 360px) {
    .autonomy-hint {
      display: none;
    }
  }
</style>
