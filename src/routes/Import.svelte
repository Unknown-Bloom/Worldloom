<script lang="ts">
  import { onDestroy } from 'svelte';
  import type { ImportPreview, ImportReport, JobProgressPayload } from '../lib/types';
  import { invoke, listen, type UnlistenFn } from '../lib/bridge';
  import { navigate } from '../lib/router.svelte';
  import { rememberWorld } from '../lib/session.svelte';
  import { toast } from '../lib/toast.svelte';
  import { fmtNum, fmtWords, fmtCny } from '../lib/labels';
  import TopBar from '../lib/components/TopBar.svelte';
  import ImportReportView from '../lib/components/ImportReportView.svelte';
  import Icon from '../lib/components/Icon.svelte';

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

  const steps = ['选文件', '切章预览', '对齐报告'];
  const stages = [
    { key: 'parse', label: '切章与归一化' },
    { key: 'extract', label: '抽取实体 · 事实' },
    { key: 'reconcile', label: '对齐与裁决' },
    { key: 'baseline', label: '锁定基线' },
    { key: 'prime', label: '生成续写启动包' }
  ];

  let step = $state(1);
  let preview = $state<ImportPreview | null>(null);
  let previewLoading = $state(false);
  let dragging = $state(false);
  let pattern = $state('^第[零一二三四五六七八九十百千0-9]+[章回节卷]');
  let settingsText = $state('');
  let excluded = $state<Set<number>>(new Set());
  let running = $state(false);
  let progress = $state<ProgressView | null>(null);
  let report = $state<ImportReport | null>(null);
  let jobId = '';
  let unlisten: UnlistenFn | null = null;
  let unlistenError: UnlistenFn | null = null;

  const included = $derived(
    preview ? preview.chapters.filter((chapter) => !excluded.has(chapter.idx)) : []
  );
  const totalWords = $derived(included.reduce((sum, chapter) => sum + chapter.wordCount, 0));
  const estimatedCost = $derived((totalWords / 100000) * 0.9);
  const activeStage = $derived(
    progress ? stages.findIndex((stage) => stage.key === progress?.stage) : -1
  );

  onDestroy(() => {
    unlisten?.();
    unlistenError?.();
  });

  async function handlePath(path: string): Promise<void> {
    previewLoading = true;
    try {
      const result = await invoke<ImportPreview>('import_preview', { path });
      preview = result;
      excluded = new Set();
      toast(`已识别 ${result.format} · ${result.encoding} · ${fmtWords(result.wordCount)}`);
    } catch (error) {
      toast(`读不动这个文件：${(error as Error).message}`, 'error');
    } finally {
      previewLoading = false;
    }
  }

  function onFile(event: Event): void {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (file) void handlePath(file.name);
    input.value = '';
  }

  function onDrop(event: DragEvent): void {
    event.preventDefault();
    dragging = false;
    const file = event.dataTransfer?.files?.[0];
    if (file) void handlePath(file.name);
  }

  function toggleExclude(idx: number): void {
    const next = new Set(excluded);
    if (next.has(idx)) next.delete(idx);
    else next.add(idx);
    excluded = next;
  }

  async function resplit(): Promise<void> {
    if (!preview) return;
    previewLoading = true;
    try {
      const result = await invoke<ImportPreview>('import_preview', {
        path: preview.path,
        pattern
      });
      preview = result;
      toast('已按新规则重新切分');
    } catch (error) {
      toast(`切分失败：${(error as Error).message}`, 'error');
    } finally {
      previewLoading = false;
    }
  }

  async function startImport(): Promise<void> {
    if (!preview) return;
    step = 3;
    running = true;
    report = null;
    progress = null;
    jobId = '';

    unlisten?.();
    unlisten = await listen<JobProgressPayload>('job://progress', async (payload) => {
      if (jobId && payload.jobId !== jobId) return;
      progress = {
        stage: payload.stage,
        progress: payload.progress,
        message: payload.message,
        costCny: payload.costCny
      };
      if (payload.progress >= 100) {
        running = false;
        try {
          const job = await invoke<{ report?: ImportReport }>('job_status', { jobId: payload.jobId });
          report = job.report ?? null;
          if (report) toast(`对齐完成：${report.conflicts.length} 处冲突待裁决`);
        } catch {
          toast('报告读取失败，请稍后在问题页查看', 'error');
        }
      }
    });

    unlistenError?.();
    unlistenError = await listen<{ jobId: string; message: string }>('job://error', (payload) => {
      if (jobId && payload.jobId !== jobId) return;
      running = false;
      toast(`导入失败：${payload.message}`, 'error');
    });

    try {
      const result = await invoke<{ jobId: string }>('import_run', {
        worldId,
        path: preview.path,
        pattern,
        settingsText
      });
      jobId = result.jobId;
    } catch (error) {
      running = false;
      toast(`导入未能开始：${(error as Error).message}`, 'error');
    }
  }

  function finish(): void {
    rememberWorld(worldId);
    toast('世界已接手，从末章接着写');
    navigate(`/world/${worldId}`);
  }
</script>

<div class="wrap page import-page">
  <TopBar title="导入与续写" eyebrow="IMPORT · 入口 B" back={`/world/${worldId}`} />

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
      <p class="lead">把已经写下的部分交给织机。它不重写，只读懂。</p>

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
          accept=".txt,.md,.docx,.epub"
          aria-label="选择小说文件"
          onchange={onFile}
        />
        <span class="drop-icon"><Icon name="upload" size={26} /></span>
        <span class="drop-title">{previewLoading ? '正在识别编码…' : '拖入或点击选择文件'}</span>
        <span class="drop-hint">TXT · Markdown · DOCX · EPUB，自动识别 UTF-8 / GBK</span>
      </label>

      {#if preview}
        <div class="file-card">
          <div class="file-main">
            <span class="file-name">{preview.filename}</span>
            <span class="file-meta">
              {preview.format} · {preview.encoding} · {fmtNum(preview.wordCount)} 字 · {preview.chapters.length} 章
            </span>
          </div>
          <span class="file-ok"><Icon name="check" size={15} /> 已解析</span>
        </div>
      {/if}

      <div class="field settings-field">
        <label for="import-settings">先放一段设定（可选）</label>
        <textarea
          id="import-settings"
          class="textarea"
          bind:value={settingsText}
          rows="4"
          placeholder="角色卡、世界观笔记、势力表……可以是 Markdown。系统会以它为准去对齐正文。"
        ></textarea>
        <span class="hint">{settingsText.length} 字 · 设定条目会被锁定为 canon</span>
      </div>

      <button class="btn btn-primary btn-block" type="button" disabled={!preview} onclick={() => (step = 2)}>
        下一步：切章预览
        <Icon name="arrow" size={15} />
      </button>
    </section>
  {:else if step === 2}
    {#if preview}
      <section class="panel">
        <div class="split-head">
          <div>
            <span class="eyebrow">PARSE</span>
            <h2 class="split-title">切章预览</h2>
          </div>
          <span class="split-count">{preview.chapters.length} 章</span>
        </div>

        {#if preview.warnings?.length}
          <ul class="notice-list" aria-label="切分告警">
            {#each preview.warnings as warning}
              <li class="notice">{warning}</li>
            {/each}
          </ul>
        {/if}

        <div class="field">
          <label for="split-pattern">切章正则</label>
          <div class="pattern-row">
            <input id="split-pattern" class="input mono" bind:value={pattern} spellcheck="false" />
            <button class="btn btn-sm" type="button" onclick={resplit} disabled={previewLoading}>
              重新切分
            </button>
          </div>
        </div>

        <ul class="chapter-list">
          {#each preview.chapters as chapter (chapter.idx)}
            {@const off = excluded.has(chapter.idx)}
            <li class="chapter" class:off>
              <span class="chapter-idx">{String(chapter.idx).padStart(2, '0')}</span>
              <div class="chapter-main">
                <span class="chapter-title">{chapter.title}</span>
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
        <div class="progress-block">
          <div class="progress"><div class="progress-fill" style={`width:${progress?.progress ?? 0}%`}></div></div>
          <div class="progress-meta">
            <span>{progress?.message ?? '排队中'}</span>
            <span class="mono">{progress?.progress ?? 0}%</span>
          </div>
        </div>

        <ol class="stage-list">
          {#each stages as stage, index}
            <li
              class="stage"
              class:stage-done={index < activeStage || (!running && report !== null)}
              class:stage-active={index === activeStage && running}
            >
              <span class="stage-dot" aria-hidden="true"></span>
              <span class="stage-label">{stage.label}</span>
              {#if index < activeStage}<span class="stage-tick">已完成</span>{/if}
            </li>
          {/each}
        </ol>

        {#if running}<div class="weaving" aria-hidden="true"></div>{/if}
        <p class="hint center">抽取按章记录游标，中断后可继续，不会重复计费。</p>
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
    margin: 0 0 14px;
    padding: 10px 12px;
    list-style: none;
    border-left: 2px solid var(--ochre);
    background: rgba(138, 106, 47, 0.06);
    border-radius: 0 var(--radius) var(--radius) 0;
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
    min-height: 168px;
    padding: 22px 18px;
    border: 1px dashed var(--hairline-strong);
    border-radius: var(--radius);
    background: rgba(251, 248, 240, 0.5);
    cursor: pointer;
    text-align: center;
    transition:
      border-color 0.18s var(--ease),
      background-color 0.18s var(--ease);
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

  .file-card {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 10px 12px;
    border: 1px solid var(--hairline);
    border-left: 2px solid var(--moss);
    border-radius: 2px;
    background: var(--paper-card);
  }

  .file-main {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .file-name {
    font-size: 13.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .file-meta {
    font-family: var(--sans);
    font-size: 10px;
    color: var(--ink-3);
  }

  .file-ok {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-family: var(--sans);
    font-size: 10.5px;
    color: var(--moss);
    white-space: nowrap;
  }

  .settings-field {
    margin-bottom: 0;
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
