<script lang="ts">
  import type { Autonomy, Chapter, ChapterMeta } from '../lib/types';
  import { invoke, errorText } from '../lib/bridge';
  import { navigate } from '../lib/router.svelte';
  import { rememberWorld } from '../lib/session.svelte';
  import { toast } from '../lib/toast.svelte';
  import { chapterStatusLabel, fmtNum } from '../lib/labels';
  import TopBar from '../lib/components/TopBar.svelte';
  import Sheet from '../lib/components/Sheet.svelte';
  import Empty from '../lib/components/Empty.svelte';
  import Icon from '../lib/components/Icon.svelte';

  interface Props {
    worldId: string;
    idx: number;
  }
  let { worldId, idx }: Props = $props();

  let chapters = $state<ChapterMeta[]>([]);
  let chapter = $state<Chapter | null>(null);
  let loading = $state(true);
  let missing = $state(false);
  let editing = $state(false);
  let draft = $state('');
  let saving = $state(false);
  let savedFlash = $state(false);
  let tocOpen = $state(false);
  let streaming = $state(false);
  let shown = $state('');
  let streamTimer: ReturnType<typeof setInterval> | null = null;
  let flashTimer: ReturnType<typeof setTimeout> | null = null;

  let resumeOpen = $state(false);
  let autonomy = $state<Autonomy>('semi');
  let starting = $state(false);

  const paragraphs = $derived(
    (streaming ? shown : (chapter?.bodyMd ?? ''))
      .split(/\n{2,}/)
      .map((part) => part.trim())
      .filter(Boolean)
  );

  const position = $derived(chapters.findIndex((item) => item.id === chapter?.id));
  const prev = $derived(position > 0 ? chapters[position - 1] : null);
  const next = $derived(position >= 0 && position < chapters.length - 1 ? chapters[position + 1] : null);
  const autonomyOptions = [
    { value: 'confirm', label: '逐章确认' },
    { value: 'semi', label: '半自动' },
    { value: 'auto', label: '全自动' }
  ] as const;

  $effect(() => {
    const world = worldId;
    const target = idx;
    void load(world, target);
    return () => stopStream();
  });

  $effect(() => {
    if (!tocOpen) return;
    const previous = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    const onkey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') tocOpen = false;
    };
    window.addEventListener('keydown', onkey);
    return () => {
      document.body.style.overflow = previous;
      window.removeEventListener('keydown', onkey);
    };
  });

  function stopStream(): void {
    if (streamTimer) clearInterval(streamTimer);
    streamTimer = null;
  }

  function startStream(full: string): void {
    stopStream();
    const reduce =
      typeof window !== 'undefined' &&
      window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    if (reduce) {
      streaming = false;
      shown = '';
      if (chapter) chapter = { ...chapter, status: 'final' };
      return;
    }
    const chars = [...full];
    shown = '';
    streaming = true;
    let cursor = 0;
    streamTimer = setInterval(() => {
      cursor = Math.min(chars.length, cursor + 2);
      shown = chars.slice(0, cursor).join('');
      if (cursor >= chars.length) {
        stopStream();
        streaming = false;
        shown = '';
        if (chapter) chapter = { ...chapter, status: 'final' };
      }
    }, 38);
  }

  async function load(world: string, target: number): Promise<void> {
    loading = true;
    missing = false;
    editing = false;
    tocOpen = false;
    stopStream();
    streaming = false;
    shown = '';
    rememberWorld(world);
    try {
      const list = await invoke<ChapterMeta[]>('chapters_list', { worldId: world });
      chapters = list;
      const meta = list.find((item) => item.idx === target) ?? list[0];
      if (!meta) {
        missing = true;
        chapter = null;
        return;
      }
      if (meta.idx !== target) {
        navigate(`/world/${world}/chapter/${meta.idx}`, { replace: true });
        return;
      }
      const loaded = await invoke<Chapter>('chapter_get', { id: meta.id });
      chapter = loaded;
      draft = loaded.bodyMd;
      if (loaded.status === 'generating') startStream(loaded.bodyMd);
    } catch (error) {
      toast(`这一章翻不开：${errorText(error)}`, 'error');
      missing = true;
    } finally {
      loading = false;
    }
  }

  function goTo(target: number): void {
    navigate(`/world/${worldId}/chapter/${target}`);
  }

  function beginEdit(): void {
    if (!chapter) return;
    draft = chapter.bodyMd;
    editing = true;
  }

  function cancelEdit(): void {
    draft = chapter?.bodyMd ?? '';
    editing = false;
  }

  async function save(): Promise<void> {
    if (!chapter || saving) return;
    saving = true;
    try {
      const saved = await invoke<Chapter>('chapter_save', { id: chapter.id, bodyMd: draft });
      chapter = saved;
      draft = saved.bodyMd;
      editing = false;
      savedFlash = true;
      if (flashTimer) clearTimeout(flashTimer);
      flashTimer = setTimeout(() => (savedFlash = false), 3600);
    } catch (error) {
      toast(`保存失败：${errorText(error)}`, 'error');
    } finally {
      saving = false;
    }
  }

  async function startResume(): Promise<void> {
    if (starting) return;
    starting = true;
    try {
      const result = await invoke<{ jobId: string }>('generate_start', {
        worldId,
        chapters: 1,
        autonomyMode: autonomy
      });
      resumeOpen = false;
      toast(`已开织新一章 · 任务 ${result.jobId.slice(-4)}`);
      navigate(`/console/${worldId}`);
    } catch (error) {
      toast(`没能开织：${errorText(error)}`, 'error');
    } finally {
      starting = false;
    }
  }
</script>

<div class="wrap reader page--flush">
  <div class="reader-top">
    <TopBar back={`/world/${worldId}`} title={chapter?.title ?? '阅读'}>
      {#if chapter && !streaming}
        <button
          class="btn btn-ghost btn-icon"
          type="button"
          aria-label={editing ? '退出编辑' : '编辑本章'}
          onclick={editing ? cancelEdit : beginEdit}
        >
          <Icon name={editing ? 'close' : 'edit'} size={18} />
        </button>
      {/if}
      <button
        class="btn btn-ghost btn-icon"
        type="button"
        aria-label="目录"
        onclick={() => (tocOpen = true)}
      >
        <Icon name="list" size={19} />
      </button>
    </TopBar>
  </div>

  {#if loading}
    <div class="loading-line">正在翻页</div>
  {:else if missing || !chapter}
    <Empty line="这一章还不存在，或许它只是还没被写下。" hint="回控制台按下开始，让世界接着长。" />
    <div class="missing-action">
      <button class="btn btn-sm" type="button" onclick={() => navigate(`/console/${worldId}`)}>
        去控制台
      </button>
    </div>
  {:else}
    <div class="chapter-head">
      <span class="chapter-no">第 {chapter.idx} 章</span>
      <span class="chapter-meta">
        {fmtNum(chapter.wordCount)} 字 · {chapterStatusLabel(streaming ? 'generating' : chapter.status)}
      </span>
    </div>

    {#if savedFlash}
      <div class="realign" role="status">
        <Icon name="check" size={14} />
        已重对齐 · 状态与下游引用已复核
      </div>
    {/if}

    {#if editing}
      <div class="editor-wrap">
        <textarea
          class="editor"
          bind:value={draft}
          spellcheck="false"
          aria-label="编辑章节正文"
        ></textarea>
        <div class="editor-actions">
          <button class="btn" type="button" onclick={cancelEdit}>取消</button>
          <button class="btn btn-primary" type="button" disabled={saving || draft.trim().length === 0} onclick={save}>
            {saving ? '正在对齐' : '保存并重对齐'}
          </button>
        </div>
        <p class="hint editor-hint">保存后系统会重新抽取本章事实，并检查下游引用是否冲突。</p>
      </div>
    {:else}
      {#if streaming}
        <div class="writing-note" role="status">
          <span class="writing-dot" aria-hidden="true"></span>
          正在写 · 这一章还带着温度
        </div>
        <div class="weaving" aria-hidden="true"></div>
      {/if}

      <article class="prose chapter-prose">
        {#each paragraphs as paragraph, index (index)}
          <p class:latest={streaming && index === paragraphs.length - 1}>{paragraph}</p>
        {/each}
        {#if streaming}<span class="caret" aria-hidden="true"></span>{/if}
      </article>

      {#if !streaming}
        <div class="chapter-end thread-knot">本章终 · 下一章仍在生长</div>
      {/if}

      <nav class="chapter-nav" aria-label="章节切换">
        {#if prev}
          <button class="nav-btn nav-btn--prev" type="button" onclick={() => goTo(prev.idx)}>
            <span class="nav-label">← 上一章</span>
            <span class="nav-title">{prev.title}</span>
          </button>
        {:else}
          <span class="nav-empty">已是开篇</span>
        {/if}
        {#if next}
          <button class="nav-btn nav-btn--next" type="button" onclick={() => goTo(next.idx)}>
            <span class="nav-label">下一章 →</span>
            <span class="nav-title">{next.title}</span>
          </button>
        {:else}
          <span class="nav-empty">尚未有下一章</span>
        {/if}
      </nav>
    {/if}
  {/if}
</div>

{#if chapter}
  <button class="resume-fab" type="button" aria-label="续写下一章" onclick={() => (resumeOpen = true)}>
    <Icon name="quill" size={17} />
    续写
  </button>
{/if}

{#if tocOpen}
  <div class="overlay toc-veil" role="presentation" onclick={() => (tocOpen = false)}></div>
  <div class="toc-panel" role="dialog" aria-modal="true" aria-label="目录" tabindex="-1">
    <header class="toc-head">
      <div class="toc-heading">
        <span class="eyebrow">CHAPTERS · {chapters.length}</span>
        <h2 class="toc-head-title">目录</h2>
      </div>
      <button class="btn btn-ghost btn-icon" type="button" aria-label="关闭目录" onclick={() => (tocOpen = false)}>
        <Icon name="close" size={18} />
      </button>
    </header>
    <div class="toc-body">
      <ul class="toc-list">
        {#each chapters as item (item.id)}
          <li>
            <button
              type="button"
              class="toc-item"
              class:current={item.id === chapter?.id}
              onclick={() => {
                tocOpen = false;
                goTo(item.idx);
              }}
            >
              <span class="toc-dot toc-dot--{item.status}" aria-hidden="true"></span>
              <span class="toc-idx">{String(item.idx).padStart(2, '0')}</span>
              <span class="toc-title">{item.title}</span>
              <span class="toc-words">{fmtNum(item.wordCount)}</span>
            </button>
          </li>
        {/each}
      </ul>
    </div>
  </div>
{/if}
<Sheet
  open={resumeOpen}
  title="续写"
  subtitle={`FROM CHAPTER ${chapter?.idx ?? 1}`}
  onclose={() => (resumeOpen = false)}
>
  {#snippet children()}
    <p class="resume-lead">
      织机将沿着第 {chapter?.idx ?? 1} 章的悬置点往下写。它会先读懂，再落笔。
    </p>
    <div class="field">
      <span class="field-label">自治档位</span>
      <div class="autonomy">
        {#each autonomyOptions as option (option.value)}
          <button
            type="button"
            class="autonomy-btn"
            class:chosen={autonomy === option.value}
            aria-pressed={autonomy === option.value}
            onclick={() => (autonomy = option.value)}
          >
            {option.label}
          </button>
        {/each}
      </div>
    </div>
    <p class="hint">半自动会在每章落笔后停下，等你看过再继续。</p>
  {/snippet}
  {#snippet footer()}
    <button class="btn" type="button" onclick={() => (resumeOpen = false)}>再想想</button>
    <button class="btn btn-primary" type="button" disabled={starting} onclick={startResume}>
      {starting ? '正在开织' : '开始续写'}
    </button>
  {/snippet}
</Sheet>

<style>
  .reader {
    min-height: 100dvh;
    padding-bottom: calc(96px + env(safe-area-inset-bottom));
  }

  .reader-top {
    position: sticky;
    top: 0;
    z-index: 30;
    margin: 0 -20px;
    padding: 0 20px;
    background: rgba(244, 239, 228, 0.96);
    backdrop-filter: blur(8px);
    -webkit-backdrop-filter: blur(8px);
    border-bottom: 1px solid var(--hairline);
  }

  .chapter-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
    padding: 18px 0 14px;
    border-bottom: 1px solid var(--hairline);
    margin-bottom: 22px;
  }

  .chapter-no {
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.2em;
    color: var(--ink-3);
  }

  .chapter-meta {
    font-family: var(--sans);
    font-size: 10px;
    letter-spacing: 0.08em;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .realign {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 16px;
    padding: 8px 11px;
    border: 1px solid rgba(93, 107, 74, 0.3);
    background: var(--moss-soft);
    color: var(--moss);
    border-radius: 2px;
    font-family: var(--sans);
    font-size: 11.5px;
    letter-spacing: 0.04em;
    animation: fade-in 0.2s var(--ease) both;
  }

  @keyframes fade-in {
    from {
      opacity: 0;
      transform: translateY(-3px);
    }
  }

  .chapter-prose {
    padding-bottom: 6px;
  }

  .chapter-prose .latest {
    animation: ink-in 0.3s var(--ease) both;
  }

  @keyframes ink-in {
    from {
      opacity: 0.4;
    }
  }

  .caret {
    display: inline-block;
    width: 7px;
    height: 15px;
    margin-left: 2px;
    background: var(--cinnabar);
    vertical-align: -2px;
    animation: blink 1s steps(2, start) infinite;
  }

  @keyframes blink {
    to {
      visibility: hidden;
    }
  }

  .writing-note {
    display: flex;
    align-items: center;
    gap: 7px;
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.1em;
    color: var(--cinnabar);
    margin-bottom: 2px;
  }

  .writing-dot {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: var(--cinnabar);
    animation: pulse 1.1s ease-in-out infinite alternate;
  }

  @keyframes pulse {
    from {
      opacity: 0.35;
    }
    to {
      opacity: 1;
    }
  }

  .chapter-end {
    margin-top: 26px;
  }

  .chapter-nav {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
    margin-top: 22px;
  }

  .nav-btn {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 12px 13px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: var(--paper-card);
    text-align: left;
    cursor: pointer;
    min-width: 0;
    transition: border-color 0.18s var(--ease);
  }

  .nav-btn:hover {
    border-color: var(--ink-2);
  }

  .nav-btn--next {
    text-align: right;
    align-items: flex-end;
  }

  .nav-label {
    font-family: var(--sans);
    font-size: 10px;
    letter-spacing: 0.1em;
    color: var(--ink-3);
  }

  .nav-title {
    max-width: 100%;
    font-size: 13px;
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .nav-empty {
    display: flex;
    align-items: center;
    justify-content: center;
    min-height: 58px;
    border: 1px dashed var(--hairline);
    border-radius: 2px;
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.1em;
    color: var(--ink-3);
    opacity: 0.7;
  }

  .editor-wrap {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .editor {
    width: 100%;
    min-height: 56dvh;
    padding: 14px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: #fffdf7;
    font-family: var(--serif);
    font-size: 16px;
    line-height: 1.9;
    resize: vertical;
  }

  .editor:focus {
    outline: none;
    border-color: var(--indigo);
    box-shadow: 0 0 0 2px rgba(44, 74, 99, 0.1);
  }

  .editor-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  .editor-hint {
    font-size: 10.5px;
  }

  .missing-action {
    display: flex;
    justify-content: center;
    padding-bottom: 20px;
  }

  .resume-fab {
    position: fixed;
    right: max(20px, calc((100vw - var(--maxw)) / 2 + 20px));
    bottom: calc(22px + env(safe-area-inset-bottom));
    z-index: 38;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 12px 18px;
    border: 1px solid var(--ink);
    border-radius: 2px;
    background: var(--ink);
    color: #f8f3e8;
    font-family: var(--sans);
    font-size: 12.5px;
    letter-spacing: 0.14em;
    box-shadow: 0 6px 22px rgba(27, 26, 23, 0.22);
    cursor: pointer;
    transition: background-color 0.18s var(--ease);
  }

  .resume-fab:hover {
    background: #35332c;
  }

  .resume-fab:focus-visible {
    outline: 2px solid var(--cinnabar);
    outline-offset: 3px;
  }

  .toc-veil {
    z-index: 60;
  }

  .toc-panel {
    position: fixed;
    top: 0;
    right: 0;
    bottom: 0;
    z-index: 61;
    width: min(86vw, 340px);
    display: flex;
    flex-direction: column;
    background: var(--paper);
    border-left: 1px solid var(--hairline-strong);
    box-shadow: -12px 0 40px rgba(27, 26, 23, 0.14);
    animation: toc-in 0.2s var(--ease) both;
  }

  @keyframes toc-in {
    from {
      transform: translateX(100%);
    }
  }

  .toc-head {
    flex: none;
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 10px;
    padding: calc(16px + env(safe-area-inset-top)) 14px 12px 18px;
    border-bottom: 1px solid var(--hairline);
  }

  .toc-heading {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .toc-head-title {
    font-size: 20px;
    letter-spacing: 0.12em;
  }

  .toc-body {
    flex: 1;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 0 14px calc(20px + env(safe-area-inset-bottom)) 18px;
  }

  .toc-list {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: 0;
  }

  .toc-item {
    width: 100%;
    display: grid;
    grid-template-columns: 8px 24px minmax(0, 1fr) auto;
    align-items: center;
    gap: 8px;
    padding: 10px 4px;
    border: 0;
    border-bottom: 1px solid var(--hairline);
    background: none;
    text-align: left;
    cursor: pointer;
    color: var(--ink);
    font-family: var(--serif);
    font-size: 13.5px;
  }

  .toc-item:hover {
    background: rgba(27, 26, 23, 0.03);
  }

  .toc-item.current {
    border-left: 2px solid var(--cinnabar);
    padding-left: 8px;
    background: rgba(166, 61, 47, 0.04);
  }

  .toc-dot {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: var(--ink-3);
    justify-self: center;
  }

  .toc-dot--final {
    background: var(--moss);
  }

  .toc-dot--imported {
    background: var(--indigo);
  }

  .toc-dot--generating {
    background: var(--cinnabar);
    animation: pulse 1.1s ease-in-out infinite alternate;
  }

  .toc-idx {
    font-family: var(--mono);
    font-size: 9.5px;
    color: var(--ink-3);
  }

  .toc-title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    letter-spacing: 0.03em;
  }

  .toc-words {
    font-family: var(--sans);
    font-size: 9.5px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .resume-lead {
    font-size: 13.5px;
    line-height: 1.9;
    color: var(--ink-2);
    text-indent: 2em;
    margin-bottom: 16px;
  }

  .autonomy {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 8px;
  }

  .autonomy-btn {
    padding: 10px 6px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: transparent;
    font-family: var(--sans);
    font-size: 11.5px;
    letter-spacing: 0.04em;
    color: var(--ink-2);
    cursor: pointer;
    transition: all 0.18s var(--ease);
  }

  .autonomy-btn.chosen {
    border-color: rgba(166, 61, 47, 0.5);
    background: var(--cinnabar-soft);
    color: var(--cinnabar);
  }

  @media (max-width: 360px) {
    .reader-top {
      margin: 0 -16px;
      padding: 0 16px;
    }
  }
</style>
