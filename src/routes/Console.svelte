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
    PmDispatchResult,
    PmMessage,
    ProducerSuggestion,
    Settings,
    ThoughtPayload,
    WorldDetail
  } from '../lib/types';
  import { invoke, listen, type UnlistenFn, errorText } from '../lib/bridge';
  import { navigate } from '../lib/router.svelte';
  import { rememberWorld } from '../lib/session.svelte';
  import { toast } from '../lib/toast.svelte';
  import { fmtCny, fmtNum } from '../lib/labels';
  import TopBar from '../lib/components/TopBar.svelte';
  import Badge from '../lib/components/Badge.svelte';
  import LogStream from '../lib/components/LogStream.svelte';
  import AgentRoster from '../lib/components/AgentRoster.svelte';
  import AgentThoughts from '../lib/components/AgentThoughts.svelte';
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
    { value: 'semi', label: '半自动', hint: '关键处停一下' },
    { value: 'auto', label: '全自动', hint: '一路写下去' }
  ] as const;

  const starters = [
    { label: '续写一章', text: '先续写一章，保持现在的节奏和人物状态。' },
    { label: '扩充世界观', text: '我想先把世界观补厚一点，帮我看看从哪儿下手最值。' },
    { label: '看看问题', text: '最近有哪些问题需要我拍板？按轻重给我排一下。' }
  ];

  let world = $state<WorldDetail | null>(null);
  let chapters = $state<ChapterMeta[]>([]);
  let agents = $state<AgentState[]>([]);
  let beat = $state<Beat | null>(null);
  let logs = $state<LogLine[]>([]);
  let thoughts = $state<ThoughtPayload[]>([]);
  let pmThoughts = $state<ThoughtPayload[]>([]);
  let messages = $state<PmMessage[]>([]);
  let draft = $state('');
  let loading = $state(true);
  let failed = $state(false);
  let sending = $state(false);
  let expanding = $state(false);
  let autonomy = $state<Autonomy>('semi');
  let showThinking = $state(true);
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
  const busy = $derived(running || expanding);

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
      await listen<ThoughtPayload>('job://thought', (payload) => {
        if (payload.jobId === 'pm') {
          pmThoughts = appendThought(pmThoughts, payload);
          return;
        }
        // 自动派发时 jobId 可能比第一批思考晚到；先收下，拿到 jobId 后再按 id 过滤。
        if (jobId && payload.jobId && payload.jobId !== jobId) return;
        thoughts = appendThought(thoughts, payload);
      })
    );
    unlisteners.push(
      await listen<JobProgressPayload>('job://progress', (payload) => {
        // PM 的一轮对话也会发进度事件（jobId=pm），不能拿来改生成进度条。
        if (!jobId || payload.jobId !== jobId) return;
        progressPct = payload.progress;
        jobCost = payload.costCny;
        stageText = payload.message;
        if (payload.stage === 'paused') {
          running = false;
          expanding = false;
          paused = true;
        } else if (payload.progress >= 100) {
          running = false;
          expanding = false;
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
    unlisteners.push(
      await listen<{ jobId: string; message: string }>('job://error', (payload) => {
        if (jobId && payload.jobId !== jobId) return;
        running = false;
        expanding = false;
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
        expanding = false;
        paused = true;
        stageText = `第 ${payload.chapter} 章暂停：${payload.reason}`;
      })
    );
    unlisteners.push(
      await listen<{ jobId: string; chapters: number; costCny: number }>('job://done', (payload) => {
        if (jobId && payload.jobId !== jobId) return;
        running = false;
        expanding = false;
        paused = false;
        jobCost = payload.costCny;
        progressPct = 100;
        stageText = `本轮完成 ${payload.chapters} 章`;
        void refreshChapters();
      })
    );
  }

  /** 连续 reasoning_delta 合并成一条，避免每个 token 刷一行。 */
  function appendThought(list: ThoughtPayload[], payload: ThoughtPayload): ThoughtPayload[] {
    if (payload.kind === 'reasoning_delta') {
      const last = list[list.length - 1];
      if (last && last.kind === 'reasoning_delta' && last.agent === payload.agent) {
        return [...list.slice(0, -1), { ...last, ts: payload.ts, detail: last.detail + payload.detail }];
      }
    }
    return [...list.slice(-299), payload];
  }

  async function load(): Promise<void> {
    loading = true;
    failed = false;
    try {
      const [detail, chapterList, state, settingsList, history] = await Promise.all([
        invoke<WorldDetail>('world_get', { id: worldId }),
        invoke<ChapterMeta[]>('chapters_list', { worldId }),
        invoke<ConsoleState>('console_state', { worldId }),
        invoke<Settings>('settings_get'),
        invoke<PmMessage[]>('pm_history', { worldId })
      ]);
      world = detail;
      chapters = chapterList;
      agents = state.agents;
      beat = state.beat;
      logs = state.logs;
      messages = history;
      autonomy = settingsList.generation.autonomy;
      showThinking = settingsList.generation.showThinking ?? true;
      const written = chapterList.length;
      if (written > 0) stageText = `待命 · 已写 ${written} 章`;
      if (state.beat?.idx) stageText = `待命 · 下一拍为第 ${state.beat.idx} 章`;
    } catch (error) {
      failed = true;
      toast(`控制台未接通：${errorText(error)}`, 'error');
    } finally {
      loading = false;
    }
  }

  async function refreshChapters(): Promise<void> {
    try {
      chapters = await invoke<ChapterMeta[]>('chapters_list', { worldId });
      const detail = await invoke<WorldDetail>('world_get', { id: worldId });
      world = detail;
    } catch {
      /* 忽略刷新失败 */
    }
  }

  async function changeAutonomy(value: Autonomy): Promise<void> {
    autonomy = value;
    try {
      await invoke<Settings>('settings_set', { patch: { generation: { autonomy: value } } });
    } catch {
      /* 设置保存失败不阻断控制台 */
    }
  }

  async function send(text?: string): Promise<void> {
    const content = (text ?? draft).trim();
    if (!content || sending) return;
    draft = '';
    sending = true;
    pmThoughts = [];
    try {
      const added = await invoke<PmMessage[]>('pm_chat', {
        worldId,
        message: content,
        autonomyMode: autonomy
      });
      messages = [...messages, ...added];
      adoptDispatched(added);
    } catch (error) {
      draft = content;
      toast(`产品经理没接上话：${errorText(error)}`, 'error');
    } finally {
      sending = false;
    }
  }

  /** 产品经理直接派活时，把返回的 jobId 接管过来，进度和思维链才能接上。 */
  function adoptDispatched(added: PmMessage[]): void {
    for (const message of added) {
      for (const action of message.suggestions ?? []) {
        if (action.status !== 'dispatched' || !action.jobId || action.jobId === jobId) continue;
        jobId = action.jobId;
        jobCost = 0;
        progressPct = 0;
        paused = false;
        if (action.kind === 'expand_world') {
          running = false;
          expanding = true;
          stageText = '织理已把设定任务交给 Worldsmith';
        } else {
          expanding = false;
          running = true;
          stageText = '织理已把续写任务交给写作组';
        }
        toast(`${action.assignee ? `已交给 ${action.assignee}` : '已交给团队'}：${action.label}`);
        watchJob(action.jobId);
      }
    }
  }

  /**
   * 自动派发的任务可能在命令返回前就跑完了（Mock 尤其快）。
   * 补一次状态核对，避免界面一直停在「运行中」。
   */
  function watchJob(id: string): void {
    setTimeout(() => {
      void (async () => {
        try {
          const job = await invoke<{ running?: boolean; status?: string }>('job_status', {
            jobId: id
          });
          if (!job || jobId !== id) return;
          const active = job.running ?? job.status === 'running';
          if (active || (!running && !expanding)) return;
          running = false;
          expanding = false;
          progressPct = 100;
          stageText = '任务已完成 · 可以继续下一步';
          await refreshChapters();
        } catch {
          /* 任务可能刚被取消或已清理，下次事件会接管 */
        }
      })();
    }, 1200);
  }

  function onComposerKey(event: KeyboardEvent): void {
    if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      void send();
    }
  }

  async function applyAction(action: ProducerSuggestion): Promise<void> {
    if (busy) return;
    try {
      const result = await invoke<PmDispatchResult>('pm_dispatch', {
        worldId,
        suggestion: action,
        autonomyMode: autonomy
      });
      if (result.navigate) {
        navigate(result.navigate);
        return;
      }
      if (result.jobId) {
        jobId = result.jobId;
        jobCost = 0;
        progressPct = 0;
        paused = false;
        if (result.kind === 'expand_world') {
          running = false;
          expanding = true;
          stageText = result.assignee ? `已交给 ${result.assignee} · 正在补设定` : '正在补设定';
        } else {
          expanding = false;
          running = true;
          stageText = result.assignee ? `已交给 ${result.assignee} · 正在开写` : '正在开写';
        }
        toast(result.message || '任务已交给团队');
        markDispatched(action, result.jobId);
        watchJob(result.jobId);
        return;
      }
      draft = action.detail || action.label;
      toast(result.message || '已把这条建议放进输入框，你可以改完再发给我');
    } catch (error) {
      toast(`派发失败：${errorText(error)}`, 'error');
    }
  }

  /** 用户点选的任务也标成「已派出」，与产品经理自动派活保持同一套反馈。 */
  function markDispatched(action: ProducerSuggestion, dispatchedJobId: string): void {
    messages = messages.map((message) => ({
      ...message,
      suggestions: message.suggestions.map((item) =>
        item.label === action.label && item.kind === action.kind
          ? { ...item, status: 'dispatched', jobId: dispatchedJobId }
          : item
      )
    }));
  }

  async function start(count = 1, guidance = ''): Promise<void> {
    if (running || expanding || !world) return;
    paused = false;
    jobId = '';
    jobCost = 0;
    progressPct = 0;
    stageText = count > 1 ? `正在安排 ${count} 章` : '正在安排下一章';
    try {
      const result = await invoke<{ jobId: string }>('generate_start', {
        worldId,
        chapters: count,
        autonomyMode: autonomy,
        guidance: guidance || undefined
      });
      jobId = result.jobId;
      running = true;
      toast(count > 1 ? `已开工：写 ${count} 章` : '已开工：写下一章');
    } catch (error) {
      running = false;
      stageText = '启动失败';
      toast(`没能启动：${errorText(error)}`, 'error');
    }
  }

  async function pause(): Promise<void> {
    if (!running && !expanding) return;
    try {
      await invoke('job_cancel', { jobId });
      running = false;
      expanding = false;
      paused = true;
      stageText = '已暂停 · 可再次开始';
    } catch (error) {
      toast(`暂停失败：${errorText(error)}`, 'error');
    }
  }

  async function stop(): Promise<void> {
    try {
      if (jobId) await invoke('job_cancel', { jobId });
    } catch {
      /* 已结束的任务无需取消 */
    }
    running = false;
    expanding = false;
    paused = false;
    jobId = '';
    progressPct = 0;
    stageText = '已停止 · 世界静止';
  }

  function actionMark(kind: string): string {
    switch (kind) {
      case 'write':
        return '写';
      case 'expand_world':
        return '设';
      case 'review_issues':
        return '审';
      case 'tune_style':
        return '调';
      default:
        return '议';
    }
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
    <section class="pm-card">
      <header class="pm-head">
        <div class="pm-id">
          <span class="pm-avatar">织</span>
          <div>
            <p class="pm-name">产品经理 · 织理</p>
            <p class="pm-sub">你只跟它说想干什么，它替你安排；干不干由你点。</p>
          </div>
        </div>
        <span class="pm-state" class:live={sending}>{sending ? '在想' : '在线'}</span>
      </header>

      <div class="pm-thread">
        {#if messages.length === 0}
          <div class="msg assistant">
            <span class="msg-who">织理</span>
            <div class="bubble">
              <p>
                我是这部小说的产品经理。你不需要懂 Agent 怎么跑，只要告诉我：
                <strong>现在想往哪儿走</strong>——继续写、补设定、处理问题，还是调风格。
                我会把选择拆成能直接点的下一步。
              </p>
              <div class="starters">
                {#each starters as starter (starter.label)}
                  <button class="starter" type="button" disabled={sending} onclick={() => send(starter.text)}>
                    {starter.label}
                  </button>
                {/each}
              </div>
            </div>
          </div>
        {/if}

        {#each messages as message (message.id)}
          <div class="msg" class:user={message.role === 'user'} class:assistant={message.role === 'assistant'}>
            <span class="msg-who">{message.role === 'user' ? '你' : '织理'}</span>
            <div class="bubble">
              <p class="bubble-text">{message.content}</p>
              {#if (message.suggestions?.length ?? 0) > 0}
                <div class="suggestions">
                  {#each message.suggestions as action (action.label)}
                    <button
                      class="suggestion"
                      type="button"
                      disabled={busy || sending}
                      onclick={() => applyAction(action)}
                    >
                      <span class="suggestion-mark">{actionMark(action.kind)}</span>
                      <span class="suggestion-body">
                        <span class="suggestion-label">
                          {action.label}
                          {#if action.assignee}
                            <span class="suggestion-assignee">→ {action.assignee}</span>
                          {/if}
                          {#if action.status === 'dispatched'}
                            <span class="suggestion-sent">已派出</span>
                          {:else if action.status === 'failed'}
                            <span class="suggestion-failed">派发失败</span>
                          {/if}
                        </span>
                        <span class="suggestion-detail">{action.detail}</span>
                      </span>
                      <span class="suggestion-go"><Icon name="arrow" size={14} /></span>
                    </button>
                  {/each}
                </div>
              {/if}
            </div>
          </div>
        {/each}

        {#if sending}
          <div class="msg assistant">
            <span class="msg-who">织理</span>
            <div class="bubble typing">
              <span class="dot"></span><span class="dot"></span><span class="dot"></span>
            </div>
          </div>
        {/if}
      </div>

      {#if showThinking && (sending || pmThoughts.length > 0)}
        <div class="pm-thoughts">
          <AgentThoughts
            lines={pmThoughts}
            active={sending}
            title="织理的思考链"
            empty="正在请求模型，第一段推理马上到…"
            maxHeight={220}
            filterable
          />
        </div>
      {/if}

      <div class="composer">
        <textarea
          class="composer-input"
          rows="2"
          bind:value={draft}
          onkeydown={onComposerKey}
          placeholder="跟织理说：先写两章 / 把势力关系补细一点 / 这几条问题你怎么看……"
        ></textarea>
        <button class="btn btn-primary send-btn" type="button" disabled={sending || !draft.trim()} onclick={() => send()}>
          {sending ? '发送中' : '发送'}
        </button>
      </div>
      <p class="composer-hint">Enter 发送 · Shift+Enter 换行 · 只有点下选项才会真正开工</p>
    </section>

    <section class="status-card">
      <div class="stage-line">
        <span class="lamp" class:live={running || expanding} aria-hidden="true"></span>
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

      {#if running || expanding}
        <div class="run-progress">
          <div class="progress">
            <div class="progress-fill progress-fill--moss" style={`width:${expanding ? 40 : progressPct}%`}></div>
          </div>
          <span class="run-pct mono">{expanding ? '扩充中' : `${progressPct}%`}</span>
        </div>
      {/if}

      <div class="controls">
        <button class="btn btn-primary" type="button" disabled={busy} onclick={() => start(1)}>
          <Icon name="play" size={14} />
          {running ? '正在跑' : expanding ? '补设定中' : '开始下一章'}
        </button>
        <button class="btn" type="button" disabled={!running && !expanding} onclick={pause}>
          <Icon name="pause" size={14} />
          暂停
        </button>
        <button class="btn btn-danger" type="button" disabled={!running && !expanding} onclick={stop}>
          <Icon name="stop" size={14} />
          停止
        </button>
      </div>
      {#if paused}
        <p class="hint paused-note">已暂停。再次开始时，世界会从悬置点接着长。</p>
      {/if}

      <div class="autonomy-line">
        <span class="autonomy-caption">自治档位</span>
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
      </div>
    </section>

    <details class="drawer">
      <summary class="drawer-head">
        <span class="drawer-title">运行详情</span>
        <span class="drawer-sub">{running ? 'LIVE' : 'IDLE'} · {agents.length} 个 Agent · 日志与节拍</span>
      </summary>

      {#if beat}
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
      {/if}

      {#if showThinking}
        <div class="drawer-block">
          <div class="block-head">
            <h2 class="section-title">Agent 思维链</h2>
            <span class="live-tag" class:live={running || expanding}>{running || expanding ? 'LIVE' : 'IDLE'}</span>
          </div>
          <AgentThoughts
            lines={thoughts}
            active={running || expanding}
            title="本轮 Agent 思考过程"
            empty={running || expanding ? '正在请求模型，第一段推理马上到…' : '还没有思考记录。开始一章或补一次设定后，这里会显示模型的推理流。'}
            maxHeight={360}
            filterable
          />
        </div>
      {/if}

      <div class="drawer-block">
        <div class="block-head">
          <h2 class="section-title">运行日志</h2>
          <span class="live-tag" class:live={running}>{running ? 'LIVE' : 'IDLE'}</span>
        </div>
        <LogStream {logs} />
      </div>

      <div class="drawer-block">
        <div class="block-head">
          <h2 class="section-title">Agent 编制</h2>
          <span class="hint">点击查看最近输出</span>
        </div>
        <AgentRoster agents={roster} />
      </div>
    </details>

    <div class="thread-knot console-foot">PRODUCER · SHOWRUNNER · WRITER</div>
  {/if}
</div>

<style>
  .pm-card {
    display: flex;
    flex-direction: column;
    gap: 0;
    margin-bottom: 18px;
    background: var(--paper-card);
    border: 1px solid var(--hairline);
    border-left: 2px solid var(--cinnabar);
    border-radius: var(--radius);
    overflow: hidden;
  }

  .pm-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 12px 14px;
    border-bottom: 1px solid var(--hairline);
    background: rgba(166, 61, 47, 0.035);
  }

  .pm-id {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }

  .pm-avatar {
    width: 30px;
    height: 30px;
    flex: none;
    display: grid;
    place-items: center;
    border-radius: 50%;
    border: 1px solid rgba(166, 61, 47, 0.4);
    background: var(--cinnabar-soft);
    color: var(--cinnabar);
    font-family: var(--serif);
    font-size: 15px;
  }

  .pm-name {
    margin: 0;
    font-family: var(--serif);
    font-size: 14px;
    letter-spacing: 0.05em;
  }

  .pm-sub {
    margin: 2px 0 0;
    font-family: var(--sans);
    font-size: 9.5px;
    letter-spacing: 0.02em;
    color: var(--ink-3);
  }

  .pm-state {
    flex: none;
    font-family: var(--mono);
    font-size: 9px;
    letter-spacing: 0.1em;
    color: var(--moss);
    border: 1px solid rgba(93, 107, 74, 0.35);
    border-radius: 2px;
    padding: 2px 7px;
  }

  .pm-state.live {
    color: var(--ochre);
    border-color: rgba(180, 113, 47, 0.4);
    animation: breathe 1.2s ease-in-out infinite alternate;
  }

  @keyframes breathe {
    from {
      opacity: 0.5;
    }
    to {
      opacity: 1;
    }
  }

  .pm-thread {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 14px;
    max-height: 440px;
    overflow-y: auto;
  }

  .msg {
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-width: 94%;
  }

  .msg.assistant {
    align-self: flex-start;
  }

  .msg.user {
    align-self: flex-end;
    align-items: flex-end;
  }

  .msg-who {
    font-family: var(--sans);
    font-size: 9px;
    letter-spacing: 0.12em;
    color: var(--ink-3);
    padding: 0 3px;
  }

  .bubble {
    padding: 10px 12px;
    border: 1px solid var(--hairline);
    border-radius: 3px;
    background: rgba(27, 26, 23, 0.025);
  }

  .msg.assistant .bubble {
    border-left: 2px solid rgba(166, 61, 47, 0.4);
    border-top-left-radius: 0;
  }

  .msg.user .bubble {
    background: var(--cinnabar-soft);
    border-color: rgba(166, 61, 47, 0.25);
    border-top-right-radius: 0;
  }

  .bubble p {
    margin: 0;
    font-size: 13.5px;
    line-height: 1.9;
    color: var(--ink);
    white-space: pre-wrap;
  }

  .starters {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 10px;
  }

  .starter {
    padding: 5px 10px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: transparent;
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.03em;
    color: var(--ink-2);
    cursor: pointer;
    transition: all 0.18s var(--ease);
  }

  .starter:hover {
    border-color: var(--cinnabar);
    color: var(--cinnabar);
  }

  .suggestions {
    display: flex;
    flex-direction: column;
    gap: 7px;
    margin-top: 11px;
  }

  .suggestion {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 9px 10px;
    text-align: left;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: transparent;
    cursor: pointer;
    transition: all 0.18s var(--ease);
  }

  .suggestion:hover:not(:disabled) {
    border-color: rgba(166, 61, 47, 0.5);
    background: var(--cinnabar-soft);
  }

  .suggestion:disabled {
    opacity: 0.55;
    cursor: default;
  }

  .suggestion-mark {
    flex: none;
    width: 24px;
    height: 24px;
    display: grid;
    place-items: center;
    border: 1px solid rgba(44, 74, 99, 0.3);
    background: var(--indigo-soft);
    color: var(--indigo);
    font-family: var(--serif);
    font-size: 12px;
    border-radius: 2px;
  }

  .suggestion-body {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    flex: 1;
  }

  .suggestion-label {
    font-family: var(--sans);
    font-size: 12px;
    color: var(--ink);
    letter-spacing: 0.02em;
  }

  .suggestion-assignee {
    margin-left: 5px;
    font-family: var(--mono);
    font-size: 9px;
    letter-spacing: 0.04em;
    color: var(--moss);
  }

  .suggestion-sent,
  .suggestion-failed {
    margin-left: 5px;
    padding: 0 4px;
    border-radius: 2px;
    font-family: var(--sans);
    font-size: 8.5px;
    letter-spacing: 0.03em;
  }

  .suggestion-sent {
    color: var(--moss);
    border: 1px solid rgba(93, 107, 74, 0.35);
  }

  .suggestion-failed {
    color: var(--cinnabar);
    border: 1px solid rgba(166, 61, 47, 0.35);
  }

  .suggestion-detail {
    font-family: var(--sans);
    font-size: 9.5px;
    line-height: 1.6;
    color: var(--ink-3);
  }

  .suggestion-go {
    flex: none;
    color: var(--ink-3);
  }

  .typing {
    display: flex;
    gap: 4px;
    align-items: center;
    padding: 12px 14px;
  }

  .typing .dot {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: var(--ink-3);
    animation: dot 1s ease-in-out infinite alternate;
  }

  .typing .dot:nth-child(2) {
    animation-delay: 0.2s;
  }

  .typing .dot:nth-child(3) {
    animation-delay: 0.4s;
  }

  @keyframes dot {
    from {
      opacity: 0.25;
      transform: translateY(0);
    }
    to {
      opacity: 1;
      transform: translateY(-2px);
    }
  }

  .pm-thoughts {
    padding: 0 14px 12px;
  }

  .composer {
    display: flex;
    gap: 8px;
    align-items: flex-end;
    padding: 10px 14px;
    border-top: 1px solid var(--hairline);
  }

  .composer-input {
    flex: 1;
    box-sizing: border-box;
    padding: 9px 10px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: var(--paper-card);
    color: var(--ink);
    font-family: var(--serif);
    font-size: 13px;
    line-height: 1.7;
    resize: none;
  }

  .composer-input:focus {
    outline: none;
    border-color: rgba(166, 61, 47, 0.5);
  }

  .send-btn {
    flex: none;
    padding-inline: 18px;
  }

  .composer-hint {
    margin: 0;
    padding: 0 14px 11px;
    font-family: var(--sans);
    font-size: 9px;
    letter-spacing: 0.03em;
    color: var(--ink-3);
  }

  .status-card {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 14px;
    background: var(--paper-card);
    border: 1px solid var(--hairline);
    border-left: 2px solid var(--moss);
    border-radius: var(--radius);
    margin-bottom: 18px;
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
    width: 40px;
    text-align: right;
  }

  .controls {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 8px;
  }

  .paused-note {
    margin-top: 0;
    text-align: center;
  }

  .autonomy-line {
    display: flex;
    flex-direction: column;
    gap: 7px;
    padding-top: 10px;
    border-top: 1px solid var(--hairline);
  }

  .autonomy-caption {
    font-family: var(--sans);
    font-size: 9.5px;
    letter-spacing: 0.12em;
    color: var(--ink-3);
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
    padding: 7px 9px;
    border: 1px solid var(--hairline);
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
    border-color: rgba(166, 61, 47, 0.35);
    border-left: 2px solid var(--cinnabar);
    background: var(--cinnabar-soft);
    padding-left: 8px;
  }

  .autonomy-label {
    font-family: var(--sans);
    font-size: 11px;
    letter-spacing: 0.04em;
    color: var(--ink);
  }

  .autonomy-hint {
    font-family: var(--sans);
    font-size: 8.5px;
    letter-spacing: 0.02em;
    color: var(--ink-3);
  }

  .drawer {
    border: 1px solid var(--hairline);
    border-radius: var(--radius);
    background: rgba(251, 248, 240, 0.5);
    padding: 0 14px;
  }

  .drawer-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
    padding: 12px 0;
    cursor: pointer;
    list-style: none;
  }

  .drawer-head::-webkit-details-marker {
    display: none;
  }

  .drawer-title {
    font-family: var(--serif);
    font-size: 14px;
    letter-spacing: 0.05em;
  }

  .drawer-sub {
    font-family: var(--sans);
    font-size: 9px;
    letter-spacing: 0.06em;
    color: var(--ink-3);
  }

  .drawer-block {
    padding: 10px 0 14px;
    border-top: 1px solid var(--hairline);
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

  .beat {
    margin: 10px 0 4px;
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

  @media (max-width: 380px) {
    .autonomy-hint,
    .pm-sub,
    .suggestion-detail {
      display: none;
    }

    .composer {
      flex-direction: column;
      align-items: stretch;
    }

    .send-btn {
      width: 100%;
    }
  }
</style>
