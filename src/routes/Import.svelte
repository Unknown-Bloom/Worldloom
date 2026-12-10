<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import type {
    ImportFileRole,
    ImportMeta,
    ImportPlan,
    ImportPlanFile,
    ImportReport,
    JobHeartbeatPayload,
    JobProgressPayload,
    Settings,
    ThoughtPayload,
    WorldDetail
  } from '../lib/types';
  import { invoke, listen, type UnlistenFn, errorText } from '../lib/bridge';
  import { navigate } from '../lib/router.svelte';
  import { rememberWorld } from '../lib/session.svelte';
  import { toast } from '../lib/toast.svelte';
  import { fmtNum, fmtWords, fmtCny } from '../lib/labels';
  import {
    filesToPayload,
    isAndroidApp,
    parseTags,
    pickAndroidFolder,
    takePendingImport,
    textToPendingFile,
    type PendingFile
  } from '../lib/pending';
  import TopBar from '../lib/components/TopBar.svelte';
  import ImportReportView from '../lib/components/ImportReportView.svelte';
  import AgentThoughts from '../lib/components/AgentThoughts.svelte';
  import Icon from '../lib/components/Icon.svelte';
  import Badge from '../lib/components/Badge.svelte';

  interface Props {
    worldId: string;
  }
  let { worldId }: Props = $props();

  interface ProgressView {
    stage: string;
    progress: number;
    message: string;
    costCny: number;
  }

  const steps = ['选稿', '切章预览', '对齐报告'];
  const stages = [
    { key: 'parse', label: '整理章节与设定' },
    { key: 'extract', label: '抽取实体 · 事实' },
    { key: 'reconcile', label: '对齐与裁决' },
    { key: 'baseline', label: '锁定基线' },
    { key: 'done', label: '完成' }
  ];
  const roles: { value: ImportFileRole; label: string }[] = [
    { value: 'settings', label: '设定集' },
    { value: 'manuscript', label: '正文' },
    { value: 'draft', label: '编辑区草稿' },
    { value: 'ignore', label: '忽略' }
  ];

  let step = $state(1);
  let world = $state<WorldDetail | null>(null);
  let plan = $state<ImportPlan | null>(null);
  let planning = $state(false);
  let readingFolder = $state(false);
  let refreshing = $state(false);
  let planError = $state('');
  let hint = $state('');
  let selectedFiles = $state<PendingFile[]>([]);
  let editingText = $state('');
  let editingBusy = $state(false);
  let dragging = $state(false);
  let pattern = $state('^第[零一二三四五六七八九十百千0-9]+[章回节卷幕篇部集折话日]');
  let splitMode = $state<'agent' | 'regex'>('agent');
  let settingsText = $state('');
  let extraSettings = $state('');
  let settingsOpen = $state(false);
  let tagsText = $state('');
  let excluded = $state<Set<number>>(new Set());
  let running = $state(false);
  let completed = $state(false);
  let jobError = $state('');
  let jobResumable = $state(false);
  let progress = $state<ProgressView | null>(null);
  let report = $state<ImportReport | null>(null);
  let planThoughts = $state<ThoughtPayload[]>([]);
  let runThoughts = $state<ThoughtPayload[]>([]);
  let clock = $state(Date.now());
  let lastRunActivity = $state(0);
  let heartbeat = $state<{ elapsed: number; message: string } | null>(null);
  let thinkingEnabled = $state(true);
  let jobId = $state('');
  let unlisten: UnlistenFn | null = null;
  let unlistenError: UnlistenFn | null = null;
  let unlistenPlanThought: UnlistenFn | null = null;
  let unlistenJobThought: UnlistenFn | null = null;
  let unlistenHeartbeat: UnlistenFn | null = null;
  const androidApp = isAndroidApp();

  let meta = $state<ImportMeta>({
    title: '',
    premise: '',
    genre: '',
    tags: [],
    tone: ''
  });

  const included = $derived(
    plan ? plan.chapters.filter((chapter) => !excluded.has(chapter.idx)) : []
  );
  const totalWords = $derived(included.reduce((sum, chapter) => sum + chapter.wordCount, 0));
  const estimatedCost = $derived((totalWords / 100000) * 0.9);
  const activeStage = $derived(
    progress ? stages.findIndex((stage) => stage.key === progress?.stage) : -1
  );
  const idleSeconds = $derived(
    lastRunActivity ? Math.max(0, Math.floor((clock - lastRunActivity) / 1000)) : 0
  );
  const tagPreview = $derived(parseTags(tagsText));
  const draftCount = $derived(plan ? plan.chapters.filter((c) => c.draft).length : 0);
  const includedDrafts = $derived(included.filter((c) => c.draft).length);
  const fileCounts = $derived({
    settings: plan ? plan.files.filter((f) => f.role === 'settings').length : 0,
    manuscript: plan ? plan.files.filter((f) => f.role === 'manuscript').length : 0,
    draft: plan ? plan.files.filter((f) => f.role === 'draft').length : 0,
    ignore: plan ? plan.files.filter((f) => f.role === 'ignore').length : 0
  });

  onMount(() => {
    void boot();
    void listenPlanThoughts();
    const tick = setInterval(() => {
      clock = Date.now();
    }, 1000);
    return () => clearInterval(tick);
  });

  onDestroy(() => {
    unlisten?.();
    unlistenError?.();
    unlistenPlanThought?.();
    unlistenJobThought?.();
    unlistenHeartbeat?.();
  });

  async function listenPlanThoughts(): Promise<void> {
    unlistenPlanThought?.();
    try {
      unlistenPlanThought = await listen<ThoughtPayload>('import://thought', (payload) => {
        planThoughts = appendThought(planThoughts, payload);
      });
    } catch {
      /* 浏览器演示模式没有事件通道，忽略即可 */
    }
  }

  /** 连续 reasoning_delta 合并成一条，避免每个 token 刷一行。 */
  function appendThought(list: ThoughtPayload[], payload: ThoughtPayload): ThoughtPayload[] {
    if (payload.kind === 'reasoning_delta') {
      const last = list[list.length - 1];
      if (last && last.kind === 'reasoning_delta' && last.agent === payload.agent) {
        return [
          ...list.slice(0, -1),
          { ...last, ts: payload.ts, detail: last.detail + payload.detail }
        ];
      }
    }
    return [...list.slice(-299), payload];
  }

  async function boot(): Promise<void> {
    try {
      world = await invoke<WorldDetail>('world_get', { id: worldId });
    } catch {
      /* 世界信息读不到不影响导入，顶栏显示默认名 */
    }
    try {
      const settings = await invoke<Settings>('settings_get');
      thinkingEnabled = settings.import.showThinking;
    } catch {
      /* 演示模式没有设置接口，默认按开启处理 */
    }
    const carried = takePendingImport(worldId);
    if (carried && carried.files.length > 0) {
      hint = carried.hint;
      selectedFiles = carried.files;
      await planFiles(carried.files, carried.hint);
    }
  }

  async function planFiles(files: PendingFile[], extraHint = hint): Promise<void> {
    planning = true;
    planError = '';
    planThoughts = [];
    try {
      const result = await invoke<ImportPlan>('import_plan', {
        files,
        hint: extraHint,
        useAgent: true
      });
      applyPlan(result);
      toast(
        result.usedAgent
          ? `Agent 已理清 ${result.files.length} 个文件`
          : `已按本地规则理清 ${result.files.length} 个文件`
      );
    } catch (error) {
      planError = errorText(error);
      toast(`规划失败：${planError}`, 'error');
    } finally {
      planning = false;
    }
  }

  function applyPlan(result: ImportPlan): void {
    plan = result;
    // 用户在新建世界里手填过的元信息优先；占位值则让 Agent 的书名/类型接管。
    const existing = world;
    const usable = (value: string | undefined, placeholder: string[]) => {
      const text = (value ?? '').trim();
      return text && !placeholder.includes(text) ? text : '';
    };
    meta = {
      title: usable(existing?.title, ['未命名世界']) || result.title,
      premise: usable(existing?.premise, []) || result.premise,
      genre: usable(existing?.genre, ['未分类', '未定']) || result.genre,
      tags: result.tags,
      tone: usable(existing?.tone, ['未定']) || result.tone
    };
    const merged = [...(existing?.tags ?? []), ...result.tags];
    tagsText = [...new Set(merged)].join(' + ');
    settingsText = result.settingsText;
    splitMode = result.agentSplit ? 'agent' : 'regex';
    excluded = new Set();
    step = 1;
  }

  async function refreshPreview(): Promise<void> {
    if (!plan) return;
    refreshing = true;
    try {
      const result = await invoke<ImportPlan>('import_resplit', {
        sessionId: plan.sessionId,
        pattern: splitMode === 'agent' ? '' : pattern,
        roles: plan.files.map((file) => ({ path: file.path, role: file.role }))
      });
      // 保留用户在元信息上的修改，只刷新文件归类的后果。
      plan = { ...plan, ...result, title: plan.title, premise: plan.premise, genre: plan.genre, tags: plan.tags, tone: plan.tone };
      settingsText = result.settingsText;
      excluded = new Set();
    } catch (error) {
      toast(`重新切分失败：${errorText(error)}`, 'error');
    } finally {
      refreshing = false;
    }
  }

  async function changeRole(file: ImportPlanFile, role: ImportFileRole): Promise<void> {
    if (!plan) return;
    file.role = role;
    await refreshPreview();
  }

  async function onFolder(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const files = input.files;
    input.value = '';
    if (!files || files.length === 0) return;
    await selectFiles(files);
  }

  async function onFiles(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const files = input.files;
    input.value = '';
    if (!files || files.length === 0) return;
    await selectFiles(files);
  }

  async function selectFiles(files: FileList): Promise<void> {
    planning = true;
    planError = '';
    try {
      const payload = await filesToPayload(files);
      if (payload.length === 0) {
        toast('这些文件都不是 txt / md / docx / epub', 'error');
        planning = false;
        return;
      }
      selectedFiles = payload;
      await planFiles(payload);
    } catch (error) {
      planning = false;
      planError = errorText(error);
      toast(`读不动这些文件：${planError}`, 'error');
    }
  }

  /** Android 系统目录选择器：官方的 file input 不支持选文件夹。 */
  async function chooseAndroidFolder(): Promise<void> {
    if (planning || readingFolder) return;
    readingFolder = true;
    planError = '';
    try {
      const payload = await pickAndroidFolder();
      if (!payload) return;
      selectedFiles = payload;
      await planFiles(payload);
    } catch (error) {
      planError = errorText(error);
      toast(`读取文件夹失败：${planError}`, 'error');
    } finally {
      readingFolder = false;
    }
  }

  /** 编辑区里还没并进正文的片段：包成虚拟草稿文件，与文件夹里的稿子一起规划。 */
  async function addEditingDraft(): Promise<void> {
    const text = editingText.trim();
    if (!text || editingBusy) return;
    editingBusy = true;
    try {
      const count = selectedFiles.filter((file) =>
        file.relativePath.startsWith('编辑区草稿/')
      ).length;
      const draft = textToPendingFile(`编辑区片段_${count + 1}.txt`, text);
      const files = [...selectedFiles, draft];
      selectedFiles = files;
      editingText = '';
      await planFiles(files);
      toast('编辑区草稿已并入规划，会接在正文末尾并标记为草稿');
    } finally {
      editingBusy = false;
    }
  }

  function onDrop(event: DragEvent): void {
    event.preventDefault();
    dragging = false;
    const files = event.dataTransfer?.files;
    if (files && files.length > 0) void selectFiles(files);
  }

  function toggleExclude(idx: number): void {
    const next = new Set(excluded);
    if (next.has(idx)) next.delete(idx);
    else next.add(idx);
    excluded = next;
  }

  async function startImport(): Promise<void> {
    if (!plan) return;
    step = 3;
    running = true;
    completed = false;
    jobError = '';
    jobResumable = false;
    report = null;
    progress = null;
    runThoughts = [];
    lastRunActivity = Date.now();
    heartbeat = null;
    jobId = '';

    unlisten?.();
    unlisten = await listen<JobProgressPayload>('job://progress', (payload) => {
      if (jobId && payload.jobId !== jobId) return;
      lastRunActivity = Date.now();
      progress = {
        stage: payload.stage,
        progress: payload.progress,
        message: payload.message,
        costCny: payload.costCny
      };
      if (payload.progress >= 1 || payload.stage === 'done') {
        running = false;
        completed = true;
        void fetchReport(payload.jobId);
      }
    });

    unlistenError?.();
    unlistenError = await listen<{ jobId: string; message: string; resumable?: boolean }>(
      'job://error',
      (payload) => {
        if (jobId && payload.jobId !== jobId) return;
        running = false;
        jobError = payload.message;
        jobResumable = payload.resumable ?? true;
        toast(`导入失败：${payload.message}`, 'error');
      }
    );

    unlistenJobThought?.();
    unlistenJobThought = await listen<ThoughtPayload>('job://thought', (payload) => {
      if (jobId && payload.jobId !== jobId) return;
      runThoughts = appendThought(runThoughts, payload);
      lastRunActivity = Date.now();
    });

    // 心跳只说明模型仍在生成，不是新内容事件，不能拿来刷新「最后活动」。
    unlistenHeartbeat?.();
    unlistenHeartbeat = await listen<JobHeartbeatPayload>('job://heartbeat', (payload) => {
      if (jobId && payload.jobId !== jobId) return;
      heartbeat = { elapsed: payload.elapsedSecs, message: payload.message };
    });

    try {
      const result = await invoke<{ jobId: string }>('import_run_plan', {
        worldId,
        sessionId: plan.sessionId,
        pattern: splitMode === 'agent' ? '' : pattern,
        settingsText: [settingsText, extraSettings]
          .map((text) => text.trim())
          .filter(Boolean)
          .join('\n\n'),
        roles: plan.files.map((file) => ({ path: file.path, role: file.role })),
        exclude: [...excluded],
        meta: {
          title: meta.title,
          premise: meta.premise,
          genre: meta.genre,
          tags: parseTags(tagsText),
          tone: meta.tone
        }
      });
      jobId = result.jobId;
    } catch (error) {
      running = false;
      step = 2;
      toast(`导入未能开始：${errorText(error)}`, 'error');
    }
  }

  /** 请求停止：当前批次结束后返回，已完成的批次留在断点里。 */
  async function cancelImport(): Promise<void> {
    if (!jobId) return;
    try {
      await invoke<boolean>('job_cancel', { jobId });
      toast('已请求停止；当前批次结束后会保留断点，可随时继续');
    } catch (error) {
      toast(`停止失败：${errorText(error)}`, 'error');
    }
  }

  /** 进度 100% 时后端可能刚写完报告；短轮询几次，避免报告页空白。 */
  async function fetchReport(id: string, tries = 8): Promise<void> {
    for (let i = 0; i < tries; i += 1) {
      try {
        const job = await invoke<{ report?: ImportReport }>('job_status', { jobId: id });
        if (job.report) {
          report = job.report;
          toast(`对齐完成：${job.report.conflicts.length} 处冲突待裁决`);
          return;
        }
      } catch {
        /* 任务可能还在收尾，继续等 */
      }
      await new Promise((resolve) => setTimeout(resolve, 250));
    }
  }

  function finish(): void {
    rememberWorld(worldId);
    toast('世界已接手，从末章接着写');
    navigate(`/world/${worldId}`);
  }

  function roleLabel(role: ImportFileRole): string {
    return roles.find((r) => r.value === role)?.label ?? role;
  }
</script>

<div class="wrap page import-page">
  <TopBar title={world?.title ? `${world.title} · 导入` : '导入与续写'} eyebrow="IMPORT · 入口 B" back={`/world/${worldId}`} />

  <ol class="steps" aria-label="导入步骤">
    {#each steps as label, index}
      <li class="step" class:active={step === index + 1} class:done={step > index + 1}>
        <span class="step-num">{step > index + 1 ? '✓' : index + 1}</span>
        <span class="step-label">{label}</span>
        {#if index < steps.length - 1}<span class="step-thread" aria-hidden="true"></span>{/if}
      </li>
    {/each}
  </ol>

  {#if step === 1}
    <section class="panel">
      <p class="lead">
        把已经写下的部分交给织机。整个文件夹也行：Agent 会先分清设定集、正文和编辑区里的草稿，
        再从稿子里取名、总结标签。
      </p>

      {#if !plan}
        {#if androidApp}
          <button
            class="drop"
            type="button"
            disabled={planning || readingFolder}
            onclick={chooseAndroidFolder}
          >
            <span class="drop-icon"><Icon name="folder" size={26} /></span>
            <span class="drop-title">
              {readingFolder ? '正在读取文件夹…' : planning ? 'Agent 正在读你的稿子…' : '选择小说文件夹'}
            </span>
            <span class="drop-hint">系统目录选择器 · 会递归读取子文件夹</span>
          </button>
        {:else}
          <label
            class="drop"
            class:dragging
            ondragover={(event) => {
              event.preventDefault();
              dragging = true;
            }}
            ondragleave={() => (dragging = false)}
            ondrop={onDrop}
          >
            <input
              class="file-input"
              type="file"
              multiple
              webkitdirectory
              aria-label="选择小说文件夹"
              onchange={onFolder}
            />
            <span class="drop-icon"><Icon name="folder" size={26} /></span>
            <span class="drop-title">{planning ? 'Agent 正在读你的稿子…' : '选择小说文件夹'}</span>
            <span class="drop-hint">TXT · Markdown · DOCX · EPUB，自动识别 UTF-8 / GBK</span>
          </label>
        {/if}

        {#if planning || planThoughts.length > 0}
          <AgentThoughts
            lines={planThoughts}
            active={planning}
            title="Agent 规划与切章"
            empty={planning ? '正在请求模型，第一轮思考马上到…' : '还没有记录。'}
            maxHeight={340}
          />
        {/if}

        <div class="pick-row">
          <label class="pick-file">
            <input
              class="file-input"
              type="file"
              multiple
              accept=".txt,.md,.markdown,.docx,.epub"
              onchange={onFiles}
            />
            <Icon name="upload" size={14} />
            也可以只选多个文件
          </label>
          <span class="pick-tip">设定集与正文可以放在不同文件里</span>
        </div>

        <div class="field">
          <label for="import-hint">补充一句（可选）</label>
          <input
            id="import-hint"
            class="input"
            bind:value={hint}
            placeholder="比如：这是硬科幻 + BL，设定集在 /设定，编辑区里还有半章没并进正文"
            maxlength="160"
            autocomplete="off"
          />
        </div>

        {#if planError}
          <p class="error-line">{planError}</p>
        {/if}
      {:else}
        <div class="plan-head">
          <div>
            <span class="eyebrow">PLAN</span>
            <h2 class="plan-title">Agent 的导入规划</h2>
          </div>
          <div class="plan-badges">
            <Badge label={plan.usedAgent ? 'Agent 规划' : '本地规则'} tone={plan.usedAgent ? 'import' : 'scratch'} />
            <Badge label={plan.agentSplit ? 'Agent 切章' : '正则切章'} tone={plan.agentSplit ? 'canon' : 'scratch'} />
            {#if plan.planCost > 0}
              <span class="plan-cost">规划已花 {fmtCny(plan.planCost)}</span>
            {/if}
          </div>
        </div>

        {#if plan.notes}
          <p class="plan-notes">{plan.notes}</p>
        {/if}

        <div class="file-summary">
          <span><b>{fileCounts.manuscript}</b> 正文</span>
          <span><b>{fileCounts.settings}</b> 设定集</span>
          <span><b>{fileCounts.draft}</b> 编辑区</span>
          {#if fileCounts.ignore > 0}<span><b>{fileCounts.ignore}</b> 忽略</span>{/if}
          <span class="file-total">{fmtWords(plan.totalWords)}</span>
        </div>

        <div class="meta-grid">
          <div class="field">
            <label for="plan-title">书名</label>
            <input id="plan-title" class="input" bind:value={meta.title} maxlength="120" autocomplete="off" />
          </div>
          <div class="field">
            <label for="plan-genre">主类型</label>
            <input id="plan-genre" class="input" bind:value={meta.genre} maxlength="16" autocomplete="off" />
          </div>
        </div>

        <div class="field">
          <label for="plan-premise">一句话前提</label>
          <textarea id="plan-premise" class="textarea" bind:value={meta.premise} rows="4"></textarea>
        </div>

        <div class="field">
          <label for="plan-tags">标签</label>
          <input
            id="plan-tags"
            class="input"
            bind:value={tagsText}
            placeholder="硬科幻 + BL + 群像"
            maxlength="100"
            autocomplete="off"
          />
          {#if tagPreview.length > 0}
            <span class="tag-preview">
              {#each tagPreview as tag (tag)}<span class="tag-chip">{tag}</span>{/each}
            </span>
          {/if}
        </div>

        <div class="field">
          <label for="plan-tone">基调</label>
          <input id="plan-tone" class="input" bind:value={meta.tone} maxlength="24" autocomplete="off" />
        </div>

        <div class="file-block">
          <div class="block-head">
            <h3 class="section-title">文件归类</h3>
            <span class="hint">{plan.files.length} 个文件 · 可改</span>
          </div>
          <ul class="file-list">
            {#each plan.files as file (file.path)}
              <li class="file-row" class:file-off={file.role === 'ignore'}>
                <div class="file-main">
                  <span class="file-name">{file.relativePath || file.name}</span>
                  <span class="file-meta">
                    {file.format} · {fmtNum(file.wordCount)} 字 · {file.reason}
                  </span>
                </div>
                <select
                  class="role-select"
                  class:role-settings={file.role === 'settings'}
                  class:role-manuscript={file.role === 'manuscript'}
                  class:role-draft={file.role === 'draft'}
                  class:role-ignore={file.role === 'ignore'}
                  value={file.role}
                  aria-label={`${file.name}的归类`}
                  onchange={(event) =>
                    changeRole(file, (event.currentTarget as HTMLSelectElement).value as ImportFileRole)}
                >
                  {#each roles as role (role.value)}
                    <option value={role.value}>{role.label}</option>
                  {/each}
                </select>
              </li>
            {/each}
          </ul>
        </div>

        {#if settingsText}
          <div class="settings-block">
            <button class="settings-toggle" type="button" onclick={() => (settingsOpen = !settingsOpen)}>
              <span>设定集合并 · {fmtNum(settingsText.length)} 字</span>
              <span class="toggle-mark">{settingsOpen ? '收起' : '展开'}</span>
            </button>
            {#if settingsOpen}
              <textarea class="textarea settings-area" bind:value={settingsText} rows="10"></textarea>
              <p class="hint">这些内容会被锁为 canon，用来对齐正文；可直接修改。</p>
            {/if}
          </div>
        {/if}

        {#if plan.warnings.length > 0}
          <ul class="notice-list" aria-label="导入提醒">
            {#each plan.warnings as warning}
              <li class="notice">{warning}</li>
            {/each}
          </ul>
        {/if}

        <div class="plan-actions">
          <button
            class="btn btn-sm"
            type="button"
            onclick={() => {
              plan = null;
              selectedFiles = [];
            }}
          >
            重新选文件
          </button>
          <button
            class="btn btn-sm"
            type="button"
            disabled={refreshing}
            onclick={refreshPreview}
          >
            {refreshing ? '重排中' : '重新识别'}
          </button>
        </div>

        <button
          class="btn btn-primary btn-block"
          type="button"
          disabled={!plan.chapters.length || refreshing}
          onclick={() => (step = 2)}
        >
          下一步：切章预览
          <Icon name="arrow" size={15} />
        </button>
        {#if plan.chapters.length > 0}
          <button
            class="btn btn-ghost btn-block"
            type="button"
            disabled={refreshing}
            onclick={startImport}
          >
            跳过预览，直接按这份规划导入
          </button>
        {/if}
        {#if plan.chapters.length === 0}
          <p class="hint center">还没有识别到正文或草稿：检查文件归类，至少留一个「正文」或「编辑区草稿」。</p>
        {/if}
      {/if}

      <details class="edit-draft">
        <summary>补充设定（可选）：人物卡、世界观笔记、势力表……</summary>
        <textarea
          class="textarea"
          bind:value={extraSettings}
          rows="4"
          placeholder="没有设定文件时，可以直接把设定贴在这里；会和文件里的设定合并，锁为 canon。"
        ></textarea>
      </details>

      <details class="edit-draft">
        <summary>编辑区里还有没并进正文的片段？</summary>
        <textarea
          class="textarea"
          bind:value={editingText}
          rows="4"
          placeholder="把还没并进正文的段落贴在这里；导入后会接在正文末尾，标记为草稿。"
        ></textarea>
        <button
          class="btn btn-sm"
          type="button"
          disabled={!editingText.trim() || editingBusy || planning}
          onclick={addEditingDraft}
        >
          {editingBusy ? '并入中' : '并入导入规划'}
        </button>
      </details>
    </section>
  {:else if step === 2}
    {#if plan}
      <section class="panel">
        <div class="split-head">
          <div>
            <span class="eyebrow">PARSE</span>
            <h2 class="split-title">切章预览</h2>
          </div>
          <span class="split-count">{plan.chapters.length} 章</span>
        </div>

        {#if draftCount > 0}
          <p class="draft-note">
            {draftCount} 章来自编辑区草稿，会接在正文末尾并标记为「草稿」，不会冒充定稿。
          </p>
        {/if}

        <div class="split-mode">
          <div class="mode-tabs" role="group" aria-label="切章方式">
            <button
              type="button"
              class="mode-tab"
              class:chosen={splitMode === 'agent'}
              disabled={!plan.agentSplit}
              onclick={() => {
                splitMode = 'agent';
                void refreshPreview();
              }}
            >
              Agent 切章
            </button>
            <button
              type="button"
              class="mode-tab"
              class:chosen={splitMode === 'regex'}
              onclick={() => {
                splitMode = 'regex';
                void refreshPreview();
              }}
            >
              正则切章
            </button>
          </div>
          <p class="hint">
            {splitMode === 'agent'
              ? '按原书结构切章：Agent 会自己读全文、搜索标题、决定导入单元的层级与范围；书名、目录等前置内容会跳过。'
              : '用正则重新切分，适合章节标题非常规整的书。'}
          </p>
        </div>

        {#if planThoughts.length > 0}
          <AgentThoughts
            lines={planThoughts}
            title="切章过程 · Agent 读到了什么"
            maxHeight={220}
          />
        {/if}

        {#if splitMode === 'regex'}
          <div class="field">
            <label for="split-pattern">切章正则</label>
            <div class="pattern-row">
              <input id="split-pattern" class="input mono" bind:value={pattern} spellcheck="false" />
              <button class="btn btn-sm" type="button" onclick={refreshPreview} disabled={refreshing}>
                {refreshing ? '重切中' : '重新切分'}
              </button>
            </div>
          </div>
        {/if}

        <ul class="chapter-list">
          {#each plan.chapters as chapter (chapter.idx)}
            {@const off = excluded.has(chapter.idx)}
            <li class="chapter" class:off>
              <span class="chapter-idx">{String(chapter.idx).padStart(2, '0')}</span>
              <div class="chapter-main">
                <span class="chapter-title">{chapter.title}</span>
                {#if chapter.draft}<span class="draft-badge">草稿</span>{/if}
                <span class="chapter-source">{chapter.sourceFile}</span>
                <span class="chapter-words">{fmtNum(chapter.wordCount)} 字</span>
              </div>
              <label class="switch chapter-toggle">
                <input
                  type="checkbox"
                  checked={!off}
                  aria-label={`纳入${chapter.title}`}
                  onchange={() => toggleExclude(chapter.idx)}
                />
                <span class="switch-track" aria-hidden="true"></span>
                <span class="toggle-text">{off ? '排除' : '纳入'}</span>
              </label>
            </li>
          {/each}
        </ul>

        <div class="summary">
          <div class="summary-nums">
            <div>
              <span class="summary-label">总字数</span>
              <span class="summary-value">{fmtNum(totalWords)}</span>
            </div>
            <div>
              <span class="summary-label">纳入章节</span>
              <span class="summary-value">{included.length}</span>
            </div>
            <div>
              <span class="summary-label">预计费用</span>
              <span class="summary-value">{fmtCny(estimatedCost)}</span>
            </div>
          </div>
          {#if includedDrafts > 0}
            <p class="hint summary-hint">其中 {includedDrafts} 章为编辑区草稿，导入后标记为草稿。</p>
          {/if}
          <p class="hint summary-hint">按 10 万字约 ¥0.4–1.2 估算；抽取可中断续跑。</p>
          <button class="btn btn-primary btn-block" type="button" onclick={startImport}>
            开始抽取
            <Icon name="arrow" size={15} />
          </button>
        </div>

        <button class="btn btn-ghost btn-block back-btn" type="button" onclick={() => (step = 1)}>
          上一步
        </button>
      </section>
    {/if}
  {:else}
    <section class="panel">
      {#if !report}
        <div class="split-head">
          <div>
            <span class="eyebrow">EXTRACT</span>
            <h2 class="split-title">正在读懂你的世界</h2>
          </div>
          <span class="split-cost">{fmtCny(progress?.costCny ?? 0)}</span>
        </div>
      {/if}

      {#if !report}
        <p class="thought-state">
          思考过程：{thinkingEnabled ? '已开启' : '已关闭'}
          <span class="thought-hint">· 设置 → 导入可调整</span>
        </p>
      {/if}

      {#if !report}
        {#if jobError}
          <div class="done-block">
            <p class="done-title">导入中断</p>
            <p class="error-line">{jobError}</p>
            <p class="hint">
              已完成的批次都已经写进断点文件；继续时会跳过这些批次，不会重复计费。
            </p>
            {#if jobResumable}
              <button class="btn btn-primary btn-block" type="button" onclick={startImport}>
                从中断处继续
                <Icon name="arrow" size={15} />
              </button>
              <button
                class="btn btn-ghost btn-block"
                type="button"
                onclick={() => {
                  jobError = '';
                  step = 2;
                }}
              >
                返回切章预览
              </button>
            {:else}
              <button
                class="btn btn-primary btn-block"
                type="button"
                onclick={() => {
                  jobError = '';
                  step = 2;
                }}
              >
                返回切章预览重试
              </button>
            {/if}
            {#if runThoughts.length > 0}
              <AgentThoughts
                lines={runThoughts}
                title="中断前的 Agent 记录"
                maxHeight={260}
              />
            {/if}
          </div>
        {:else if running || !completed}
          <div class="progress-block">
            <div class="progress"><div class="progress-fill" style={`width:${(progress?.progress ?? 0) * 100}%`}></div></div>
            <div class="progress-meta">
              <span>{progress?.message ?? '排队中'}</span>
              <span class="mono">{Math.round((progress?.progress ?? 0) * 100)}%</span>
            </div>
          </div>

          <ol class="stage-list">
            {#each stages as stage, index}
              <li
                class="stage"
                class:stage-done={index < activeStage || completed}
                class:stage-active={index === activeStage && running}
              >
                <span class="stage-dot" aria-hidden="true"></span>
                <span class="stage-label">{stage.label}</span>
                {#if index < activeStage}<span class="stage-tick">已完成</span>{/if}
              </li>
            {/each}
          </ol>

          {#if running}
            <p class="activity">
              {#if heartbeat}
                模型仍在生成 · 已等待 {heartbeat.elapsed}s
                <span class="activity-note">心跳正常，说明没有卡死；中断后会保留断点。</span>
              {:else if idleSeconds >= 20}
                最后事件：{idleSeconds}s 前
                <span class="activity-note">可能卡住，可停止并保留断点后继续。</span>
              {:else}
                最后事件：{idleSeconds}s 前
                <span class="activity-note">抽取按批记录游标，中断后可继续，不会重复计费。</span>
              {/if}
            </p>
            <button
              class="btn btn-ghost btn-sm stop-btn"
              type="button"
              disabled={!jobId}
              onclick={cancelImport}
            >
              停止并保留断点
            </button>
          {/if}
          {#if running}<div class="weaving" aria-hidden="true"></div>{/if}
          <AgentThoughts
            lines={runThoughts}
            active={running}
            title="抽取过程 · Agent 思考与心跳"
            empty={running
              ? '第一批正在请求模型；收到 reasoning 后会显示在这里。心跳正常说明没有卡死。'
              : '还没有记录。'}
            maxHeight={340}
          />
        {:else}
          <div class="done-block">
            <p class="done-title">导入已完成</p>
            <p class="hint">报告暂时没取到，但章节与基线已经落库，可以直接进入世界查看。</p>
            <button class="btn btn-primary btn-block" type="button" onclick={finish}>
              进入世界
              <Icon name="arrow" size={15} />
            </button>
          </div>
        {/if}
      {:else}
        <ImportReportView {report} onfinish={finish} />
      {/if}
    </section>
  {/if}
</div>

<style>
  .import-page {
    padding-bottom: calc(84px + env(safe-area-inset-bottom));
  }

  /* 切分告警：赭色细边，不用红色——这是"提醒你我怎么处理的"，不是错误 */
  .notice-list {
    margin: 0;
    padding: 10px 12px;
    list-style: none;
    border-left: 2px solid var(--ochre);
    background: rgba(138, 106, 47, 0.06);
    border-radius: 0 var(--radius) var(--radius) 0;
    max-height: 150px;
    overflow-y: auto;
  }

  .notice {
    font-size: 12.5px;
    line-height: 1.6;
    color: var(--ink-2);
  }

  .notice + .notice {
    margin-top: 4px;
  }

  .steps {
    display: flex;
    align-items: center;
    gap: 0;
    margin: 2px 0 18px;
    list-style: none;
    padding: 0;
  }

  .step {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.06em;
    color: var(--ink-3);
  }

  .step.active {
    color: var(--ink);
  }

  .step.done {
    color: var(--moss);
  }

  .step-num {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 18px;
    border: 1px solid var(--hairline-strong);
    border-radius: 50%;
    font-size: 9.5px;
    font-variant-numeric: tabular-nums;
  }

  .step.active .step-num {
    border-color: var(--cinnabar);
    color: var(--cinnabar);
  }

  .step.done .step-num {
    border-color: var(--moss);
    background: var(--moss);
    color: var(--paper);
  }

  .step-thread {
    flex: 1;
    min-width: 14px;
    height: 1px;
    background: var(--hairline);
    margin: 0 7px;
  }

  .panel {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .lead {
    font-size: 13.5px;
    line-height: 1.9;
    color: var(--ink-2);
    text-indent: 2em;
  }

  .drop {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 7px;
    width: 100%;
    min-height: 168px;
    padding: 22px 18px;
    border: 1px dashed var(--hairline-strong);
    border-radius: var(--radius);
    background: rgba(251, 248, 240, 0.5);
    color: inherit;
    font-family: inherit;
    cursor: pointer;
    text-align: center;
    appearance: none;
    transition:
      border-color 0.18s var(--ease),
      background-color 0.18s var(--ease);
  }

  .drop:disabled {
    opacity: 0.7;
    cursor: default;
  }

  .drop:hover,
  .drop.dragging {
    border-color: var(--cinnabar);
    background: var(--cinnabar-soft);
  }

  .drop:focus-within {
    outline: 2px solid var(--indigo);
    outline-offset: 2px;
  }

  .file-input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: pointer;
  }

  .drop-icon {
    color: var(--ink-2);
  }

  .drop-title {
    font-size: 14.5px;
    letter-spacing: 0.05em;
  }

  .drop-hint {
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.03em;
    color: var(--ink-3);
  }

  .pick-row {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }

  .pick-file {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 5px 9px;
    border: 1px solid var(--hairline);
    border-radius: 2px;
    font-family: var(--sans);
    font-size: 10.5px;
    color: var(--ink-2);
    cursor: pointer;
    overflow: hidden;
  }

  .pick-tip {
    font-family: var(--sans);
    font-size: 10px;
    color: var(--ink-3);
  }

  .error-line {
    font-size: 12.5px;
    line-height: 1.7;
    color: var(--cinnabar);
  }

  .plan-head {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 10px;
  }

  .plan-badges {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 5px;
  }

  .plan-cost {
    font-family: var(--sans);
    font-size: 10px;
    letter-spacing: 0.04em;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .plan-title {
    margin-top: 3px;
    font-size: 20px;
    letter-spacing: 0.06em;
  }

  .plan-notes {
    padding: 9px 11px;
    border-left: 2px solid var(--indigo);
    background: rgba(47, 72, 88, 0.05);
    font-size: 12px;
    line-height: 1.8;
    color: var(--ink-2);
  }

  .file-summary {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    padding: 9px 11px;
    border-top: 1px solid var(--hairline);
    border-bottom: 1px solid var(--hairline);
    font-family: var(--sans);
    font-size: 11px;
    color: var(--ink-2);
  }

  .file-summary b {
    font-family: var(--serif);
    font-size: 15px;
    font-weight: 400;
    color: var(--ink);
  }

  .file-total {
    margin-left: auto;
    color: var(--ink-3);
  }

  .meta-grid {
    display: grid;
    grid-template-columns: 1.6fr 1fr;
    gap: 12px;
  }

  .meta-grid .field {
    margin-bottom: 0;
  }

  .tag-preview {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    margin-top: 7px;
  }

  .tag-chip {
    padding: 2px 8px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.04em;
    color: var(--ink-2);
    background: var(--paper-card);
  }

  .file-block {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .block-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
  }

  .block-head .hint {
    font-size: 10px;
  }

  .file-list {
    display: flex;
    flex-direction: column;
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: 1px solid var(--hairline);
    max-height: 260px;
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  .file-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 2px;
    border-bottom: 1px solid var(--hairline);
  }

  .file-row.file-off {
    opacity: 0.5;
  }

  .file-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .file-name {
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .file-off .file-name {
    text-decoration: line-through;
  }

  .file-meta {
    font-family: var(--sans);
    font-size: 9.5px;
    line-height: 1.5;
    color: var(--ink-3);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .role-select {
    flex: none;
    width: 92px;
    padding: 5px 6px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: var(--paper-card);
    font-family: var(--sans);
    font-size: 10.5px;
    color: var(--ink-2);
  }

  .role-settings {
    border-color: rgba(138, 106, 47, 0.5);
    color: var(--ochre);
  }

  .role-manuscript {
    border-color: rgba(74, 96, 72, 0.5);
    color: var(--moss);
  }

  .role-draft {
    border-color: rgba(47, 72, 88, 0.5);
    color: var(--indigo);
  }

  .settings-block {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .settings-toggle {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 0;
    border: 0;
    border-top: 1px solid var(--hairline);
    border-bottom: 1px solid var(--hairline);
    background: transparent;
    font-family: var(--sans);
    font-size: 11.5px;
    letter-spacing: 0.03em;
    color: var(--ink-2);
    cursor: pointer;
  }

  .toggle-mark {
    font-size: 10px;
    color: var(--ink-3);
  }

  .settings-area {
    font-family: var(--mono);
    font-size: 11px;
    line-height: 1.7;
  }

  .plan-actions {
    display: flex;
    gap: 8px;
  }

  .edit-draft {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
    border: 1px dashed var(--hairline);
    border-radius: var(--radius);
  }

  .edit-draft summary {
    font-family: var(--sans);
    font-size: 11.5px;
    letter-spacing: 0.03em;
    color: var(--ink-2);
    cursor: pointer;
  }

  .edit-draft .btn {
    align-self: flex-start;
  }

  .split-head {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 10px;
  }

  .split-title {
    margin-top: 3px;
    font-size: 20px;
    letter-spacing: 0.06em;
  }

  .split-count,
  .split-cost {
    font-family: var(--sans);
    font-size: 11px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .draft-note {
    padding: 8px 11px;
    border-left: 2px solid var(--indigo);
    background: rgba(47, 72, 88, 0.05);
    font-size: 12px;
    line-height: 1.7;
    color: var(--ink-2);
  }

  .split-mode {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .mode-tabs {
    display: flex;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    overflow: hidden;
    width: fit-content;
  }

  .mode-tab {
    appearance: none;
    padding: 6px 12px;
    border: 0;
    background: transparent;
    font-family: var(--sans);
    font-size: 11px;
    letter-spacing: 0.04em;
    color: var(--ink-2);
    cursor: pointer;
  }

  .mode-tab + .mode-tab {
    border-left: 1px solid var(--hairline);
  }

  .mode-tab.chosen {
    background: var(--cinnabar-soft);
    color: var(--cinnabar);
  }

  .mode-tab:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }

  .pattern-row {
    display: flex;
    gap: 8px;
    align-items: stretch;
  }

  .pattern-row .input {
    flex: 1;
    min-width: 0;
    width: auto;
    font-size: 12px;
    min-height: 38px;
    padding: 6px 10px;
  }

  .pattern-row .btn {
    flex: none;
    white-space: nowrap;
    padding-inline: 12px;
  }

  .chapter-list {
    display: flex;
    flex-direction: column;
    border-top: 1px solid var(--hairline);
    max-height: 46dvh;
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  .chapter {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 2px;
    border-bottom: 1px solid var(--hairline);
  }

  .chapter.off {
    opacity: 0.45;
  }

  .chapter-idx {
    font-family: var(--mono);
    font-size: 10px;
    color: var(--ink-3);
    width: 18px;
    flex: none;
  }

  .chapter-main {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: 8px;
  }

  .chapter-title {
    font-size: 13.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .chapter.off .chapter-title {
    text-decoration: line-through;
  }

  .draft-badge {
    flex: none;
    padding: 1px 5px;
    border: 1px solid rgba(47, 72, 88, 0.4);
    border-radius: 2px;
    font-family: var(--sans);
    font-size: 9px;
    color: var(--indigo);
  }

  .chapter-source {
    font-family: var(--sans);
    font-size: 9px;
    color: var(--ink-3);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 32%;
  }

  .chapter-words {
    margin-left: auto;
    font-family: var(--sans);
    font-size: 9.5px;
    color: var(--ink-3);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }

  .chapter-toggle {
    flex: none;
    gap: 5px;
  }

  .toggle-text {
    font-size: 9.5px;
    letter-spacing: 0.06em;
    color: var(--ink-3);
    width: 22px;
  }

  .summary {
    margin-top: 4px;
    padding: 12px 13px 13px;
    background: var(--paper-card);
    border: 1px solid var(--hairline);
    border-radius: var(--radius);
    display: flex;
    flex-direction: column;
    gap: 9px;
  }

  .summary-nums {
    display: flex;
  }

  .summary-nums > div {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding-left: 10px;
    border-left: 1px solid var(--hairline);
  }

  .summary-nums > div:first-child {
    padding-left: 0;
    border-left: 0;
  }

  .summary-label {
    font-family: var(--sans);
    font-size: 9.5px;
    letter-spacing: 0.1em;
    color: var(--ink-3);
  }

  .summary-value {
    font-family: var(--serif);
    font-size: 17px;
    font-variant-numeric: tabular-nums;
  }

  .summary-hint {
    font-size: 10px;
  }

  .back-btn {
    color: var(--ink-3);
  }

  .progress-block {
    display: flex;
    flex-direction: column;
    gap: 7px;
  }

  .progress-meta {
    display: flex;
    justify-content: space-between;
    font-family: var(--sans);
    font-size: 11px;
    color: var(--ink-2);
  }

  .activity {
    margin: 10px 0 0;
    font-family: var(--sans);
    font-size: 10.5px;
    line-height: 1.7;
    color: var(--ink-3);
  }

  .activity-note {
    display: block;
    color: var(--ink-2);
  }

  .thought-state {
    margin: 8px 0 0;
    font-family: var(--sans);
    font-size: 10.5px;
    color: var(--ink-3);
  }

  .thought-hint {
    opacity: 0.75;
  }

  .stop-btn {
    align-self: flex-start;
    margin-top: 6px;
    color: var(--ink-3);
  }

  .stage-list {
    display: flex;
    flex-direction: column;
    gap: 0;
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: 1px solid var(--hairline);
  }

  .stage {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 9px 2px;
    border-bottom: 1px solid var(--hairline);
    font-family: var(--sans);
    font-size: 12px;
    color: var(--ink-3);
  }

  .stage-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    border: 1px solid var(--ink-3);
    flex: none;
  }

  .stage-active {
    color: var(--ink);
  }

  .stage-active .stage-dot {
    background: var(--cinnabar);
    border-color: var(--cinnabar);
    animation: pulse 1.2s ease-in-out infinite alternate;
  }

  .stage-done {
    color: var(--moss);
  }

  .stage-done .stage-dot {
    background: var(--moss);
    border-color: var(--moss);
  }

  .stage-tick {
    margin-left: auto;
    font-size: 9.5px;
    letter-spacing: 0.08em;
  }

  .done-block {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 18px 0;
  }

  .done-title {
    font-size: 20px;
    letter-spacing: 0.08em;
  }

  @keyframes pulse {
    from {
      opacity: 0.4;
      transform: scale(0.85);
    }
    to {
      opacity: 1;
      transform: scale(1.1);
    }
  }

  .center {
    text-align: center;
  }
</style>
