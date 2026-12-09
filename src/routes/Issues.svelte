<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import type {
    Hook,
    Issue,
    JobProgressPayload,
    Settings,
    StyleMetrics,
    WorldDetail
  } from '../lib/types';
  import { invoke, listen, errorText, type UnlistenFn } from '../lib/bridge';
  import { rememberWorld } from '../lib/session.svelte';
  import { toast } from '../lib/toast.svelte';
  import { fmtNum } from '../lib/labels';
  import TopBar from '../lib/components/TopBar.svelte';
  import Segmented from '../lib/components/Segmented.svelte';
  import IssueCard from '../lib/components/IssueCard.svelte';
  import AuditReport from '../lib/components/AuditReport.svelte';
  import Empty from '../lib/components/Empty.svelte';
  import Icon from '../lib/components/Icon.svelte';

  interface Props {
    worldId: string;
  }
  let { worldId }: Props = $props();

  type Filter = 'all' | 'blocker' | 'major' | 'pending';
  type View = 'list' | 'report';

  let world = $state<WorldDetail | null>(null);
  let issues = $state<Issue[]>([]);
  let hooks = $state<Hook[]>([]);
  let style = $state<StyleMetrics | null>(null);
  let loading = $state(true);
  let filter = $state<Filter>('all');
  let view = $state<View>('list');
  let scanning = $state(false);
  let reportReady = $state(false);
  let hookThreshold = $state(8);
  let scanStage = $state('');
  let auditJobId = '';
  const unlisteners: UnlistenFn[] = [];

  const openIssues = $derived(issues.filter((i) => i.status === 'open' || i.status === 'human_pending'));
  const counts = $derived({
    blocker: openIssues.filter((i) => i.severity === 'blocker').length,
    major: openIssues.filter((i) => i.severity === 'major' || i.severity === 'minor').length,
    pending: openIssues.filter((i) => i.severity === 'pending').length,
    resolved: issues.filter((i) => i.status === 'resolved' || i.status === 'auto_fixed').length
  });

  const filtered = $derived(
    issues.filter((issue) => {
      if (filter === 'all') return true;
      if (issue.status !== 'open' && issue.status !== 'human_pending') return false;
      if (filter === 'blocker') return issue.severity === 'blocker';
      if (filter === 'major') return issue.severity === 'major' || issue.severity === 'minor';
      return issue.severity === 'pending';
    })
  );

  const chips = $derived([
    { value: 'all', label: '全部', count: issues.length },
    { value: 'blocker', label: '阻断', count: counts.blocker },
    { value: 'major', label: '待确认', count: counts.major },
    { value: 'pending', label: '存疑', count: counts.pending }
  ]);

  onMount(() => {
    rememberWorld(worldId);
    void load();
    void bindJobEvents();
  });

  onDestroy(() => {
    unlisteners.forEach((off) => off());
  });

  async function bindJobEvents(): Promise<void> {
    unlisteners.push(
      await listen<JobProgressPayload>('job://progress', (payload) => {
        if (!auditJobId || payload.jobId !== auditJobId) return;
        scanStage = payload.message;
      })
    );
    // 全量体检可能几十秒。以前用 1.8 秒的假定时器把报告“显示出来”，
    // 章数一多就会把旧问题当成新报告。现在只认后端真正完成。
    unlisteners.push(
      await listen<{ jobId: string }>('job://done', (payload) => {
        if (!auditJobId || payload.jobId !== auditJobId) return;
        auditJobId = '';
        scanning = false;
        reportReady = true;
        void load();
      })
    );
    unlisteners.push(
      await listen<{ jobId: string; message: string }>('job://error', (payload) => {
        if (!auditJobId || payload.jobId !== auditJobId) return;
        auditJobId = '';
        scanning = false;
        toast(`体检失败：${payload.message}`, 'error');
      })
    );
  }

  async function load(): Promise<void> {
    loading = true;
    try {
      const [detail, issueList, hookList, styleMetrics, settings] = await Promise.all([
        invoke<WorldDetail>('world_get', { id: worldId }),
        invoke<Issue[]>('issues_list', { worldId }),
        invoke<Hook[]>('hooks_list', { worldId }),
        invoke<StyleMetrics>('style_get', { worldId }),
        invoke<Settings>('settings_get')
      ]);
      world = detail;
      issues = issueList;
      hooks = hookList;
      style = styleMetrics;
      hookThreshold = settings.audit.hookOverdueThreshold;
    } catch (error) {
      toast(`问题清单打不开：${errorText(error)}`, 'error');
    } finally {
      loading = false;
    }
  }

  async function act(issue: Issue, action: 'dismiss' | 'resolve' | 'rewrite'): Promise<void> {
    try {
      if (action === 'rewrite') {
        toast('已交给 Writer 按你的意见重写这一章，可能需要一会儿');
        const report = await invoke<{ saved: boolean; blockers: number; message: string }>(
          'issue_rewrite',
          { id: issue.id }
        );
        toast(report.message, report.saved ? 'ink' : 'error');
      } else {
        const updated = await invoke<Issue>('issue_update', { id: issue.id, action });
        issues = issues.map((item) => (item.id === updated.id ? updated : item));
        toast(action === 'dismiss' ? '已忽略，记录仍保留在案' : '已标记为修复');
      }
      issues = await invoke<Issue[]>('issues_list', { worldId });
    } catch (error) {
      toast(`操作失败：${errorText(error)}`, 'error');
    }
  }

  async function comment(issue: Issue, note: string): Promise<void> {
    try {
      const updated = await invoke<Issue>('issue_comment', { id: issue.id, note });
      issues = issues.map((item) => (item.id === updated.id ? updated : item));
      toast(note ? '意见已记下 · 后续稽核与产品经理都会参考' : '意见已清除');
    } catch (error) {
      toast(`意见保存失败：${errorText(error)}`, 'error');
    }
  }

  async function switchView(next: View): Promise<void> {
    view = next;
    if (next === 'report' && !reportReady && !scanning) await runAudit();
  }

  async function runAudit(): Promise<void> {
    scanning = true;
    reportReady = false;
    scanStage = '正在准备全量体检';
    try {
      const result = await invoke<{ jobId: string }>('audit_run', { worldId, scope: 'full' });
      auditJobId = result.jobId;
    } catch (error) {
      scanning = false;
      toast(`体检未能开始：${errorText(error)}`, 'error');
    }
  }
</script>

<div class="wrap page">
  <TopBar title="问题清单" eyebrow={world?.title ?? 'AUDIT'} back={world ? `/world/${worldId}` : '/'} />

  {#if loading}
    <div class="loading-line">正在核对每一根线</div>
  {:else if !world}
    <Empty line="这份体检报告还没有落笔。" />
  {:else}
    <div class="stats-row issue-stats">
      <div class="stat"><div class="stat-value blocker">{counts.blocker}</div><div class="stat-label">阻断</div></div>
      <div class="stat"><div class="stat-value major">{counts.major}</div><div class="stat-label">待确认</div></div>
      <div class="stat"><div class="stat-value pending">{counts.pending}</div><div class="stat-label">存疑</div></div>
      <div class="stat"><div class="stat-value resolved">{counts.resolved}</div><div class="stat-label">已解决</div></div>
    </div>

    <div class="issues-toolbar">
      <Segmented
        options={[
          { value: 'list', label: '问题清单', count: openIssues.length },
          { value: 'report', label: '体检报告' }
        ]}
        value={view}
        label="问题视图"
        onchange={(value) => void switchView(value as View)}
      />
    </div>

    {#if view === 'list'}
      <div class="filters">
        <div class="chips" role="group" aria-label="按严重度筛选">
          {#each chips as chip (chip.value)}
            <button
              type="button"
              class="chip"
              aria-pressed={filter === chip.value}
              onclick={() => (filter = chip.value as Filter)}
            >
              {chip.label}
              <span class="chip-count">{chip.count}</span>
            </button>
          {/each}
        </div>
        <p class="filter-note">审计只报事实、不给指令；最终由你拍板。不同意就写在「我的意见」里，它会被带进重写与稽核。</p>
      </div>

      {#if filtered.length === 0}
        <Empty
          line={filter === 'all' ? '这一版世界没有裂缝，至少暂时没有。' : '这一类暂时干净。'}
          hint="全量体检可以再做一次交叉检查。"
        />
      {:else}
        <ul class="issue-list">
          {#each filtered as issue (issue.id)}
            <li>
              <IssueCard
                {issue}
                onaction={(action) => act(issue, action)}
                oncomment={(note) => comment(issue, note)}
              />
            </li>
          {/each}
        </ul>
      {/if}
    {:else if scanning}
      <div class="scanning" role="status">
        <div class="scan-ring" aria-hidden="true"></div>
        <p class="scan-title">全量体检进行中</p>
        <p class="scan-sub">{scanStage || 'L0 Lint → L1 结构 → L2 语义 → 门裁定'} · 逐章交叉检查</p>
        <div class="weaving wide" aria-hidden="true"></div>
        <button class="btn btn-sm scan-cancel" type="button" onclick={() => (scanning = false)}>
          先看清单
        </button>
      </div>
    {:else if reportReady}
      <div class="report-bar">
        <span class="hint">报告生成于刚刚 · 覆盖 {fmtNum(world.stats.chapters)} 章</span>
        <button class="btn btn-ghost btn-sm" type="button" onclick={runAudit}>
          <Icon name="alert" size={13} />
          重新体检
        </button>
      </div>
      <AuditReport issues={issues} hooks={hooks} {style} chapterCount={world.stats.chapters} threshold={hookThreshold} />
    {/if}

    <div class="thread-knot issues-foot">AUDIT · L0 / L1 / L2 / GATE</div>
  {/if}
</div>

<style>
  .issue-stats {
    margin-top: 4px;
    margin-bottom: 14px;
  }

  .stat-value.blocker {
    color: var(--cinnabar);
  }

  .stat-value.major {
    color: var(--ochre);
  }

  .stat-value.pending {
    color: var(--ink-2);
  }

  .stat-value.resolved {
    color: var(--moss);
  }

  .issues-toolbar {
    margin-bottom: 14px;
  }

  .filters {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-bottom: 14px;
  }

  .chip-count {
    margin-left: 5px;
    font-size: 9.5px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .chip[aria-pressed='true'] .chip-count {
    color: var(--cinnabar);
  }

  .filter-note {
    font-family: var(--sans);
    font-size: 10px;
    letter-spacing: 0.03em;
    color: var(--ink-3);
  }

  .issue-list {
    display: flex;
    flex-direction: column;
    gap: 10px;
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .scanning {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 44px 20px 36px;
    border: 1px solid var(--hairline);
    border-radius: var(--radius);
    background: var(--paper-card);
    text-align: center;
  }

  .scan-ring {
    width: 40px;
    height: 40px;
    border-radius: 50%;
    border: 1px solid var(--hairline-strong);
    border-top-color: var(--cinnabar);
    animation: spin 1.2s linear infinite;
    margin-bottom: 4px;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .scan-title {
    font-size: 15px;
    letter-spacing: 0.08em;
  }

  .scan-sub {
    font-family: var(--sans);
    font-size: 10.5px;
    line-height: 1.8;
    color: var(--ink-3);
    max-width: 300px;
  }

  .weaving.wide {
    width: 100%;
    max-width: 240px;
    margin: 8px 0 4px;
  }

  .scan-cancel {
    margin-top: 4px;
    color: var(--ink-3);
  }

  .report-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 10px;
  }

  .issues-foot {
    margin-top: 30px;
  }
</style>
