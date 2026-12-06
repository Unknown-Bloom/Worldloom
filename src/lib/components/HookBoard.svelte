<script lang="ts">
  import type { Hook } from '../types';
  import Empty from './Empty.svelte';

  interface Props {
    hooks: Hook[];
    currentChapter: number;
    threshold?: number;
  }
  let { hooks, currentChapter, threshold = 8 }: Props = $props();

  const columns = [
    { key: 'open', label: '未启', hint: '埋下尚未动' },
    { key: 'progressing', label: '推进中', hint: '正在生长' },
    { key: 'deferred', label: '已推迟', hint: '暂且搁笔' },
    { key: 'resolved', label: '已回收', hint: '线头收起' }
  ] as const;

  function overdue(hook: Hook): number {
    if (hook.status !== 'open' && hook.status !== 'progressing') return 0;
    const gap = currentChapter - hook.lastAdvancedChapter;
    return gap > threshold ? gap : 0;
  }

  const buckets = $derived.by(() => {
    return columns.map((column) => ({
      ...column,
      items: hooks.filter((hook) =>
        column.key === 'resolved'
          ? hook.status === 'resolved' || hook.status === 'superseded'
          : hook.status === column.key
      )
    }));
  });
</script>

<div class="board">
  {#each buckets as bucket (bucket.key)}
    <section class="column" aria-label={bucket.label}>
      <header class="column-head">
        <span class="column-label">{bucket.label}</span>
        <span class="column-count">{bucket.items.length}</span>
      </header>
      <div class="column-body">
        {#if bucket.items.length === 0}
          <p class="column-empty">{bucket.hint}</p>
        {:else}
          {#each bucket.items as hook (hook.id)}
            {@const gap = overdue(hook)}
            <article class="hook" class:overdue={gap > 0}>
              <div class="hook-kind">{hook.kind}</div>
              <h3 class="hook-title">{hook.title}</h3>
              <div class="hook-meta">
                <span>埋设 第 {hook.startChapter} 章</span>
                <span>推进 第 {hook.lastAdvancedChapter} 章</span>
              </div>
              {#if gap > 0}
                <div class="hook-alert">超期 {gap} 章 · 该收线了</div>
              {:else if hook.status === 'deferred'}
                <p class="hook-note">{hook.notes || '作者主动推迟'}</p>
              {/if}
              <p class="hook-payoff">收法：{hook.expectedPayoff}</p>
            </article>
          {/each}
        {/if}
      </div>
    </section>
  {/each}
</div>

{#if hooks.length === 0}
  <Empty line="还没有埋下的线头。" hint="写第一章时，系统会自动记下值得回收的伏笔。" />
{/if}

<style>
  .board {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
  }

  @media (min-width: 720px) {
    .board {
      grid-template-columns: repeat(4, minmax(0, 1fr));
    }
  }

  .column {
    min-width: 0;
    background: rgba(251, 248, 240, 0.55);
    border: 1px solid var(--hairline);
    border-radius: var(--radius);
    padding: 10px 8px 12px;
  }

  .column-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    padding: 0 2px 8px;
    margin-bottom: 8px;
    border-bottom: 1px solid var(--hairline);
  }

  .column-label {
    font-family: var(--sans);
    font-size: 11.5px;
    letter-spacing: 0.16em;
    color: var(--ink-2);
  }

  .column-count {
    font-family: var(--sans);
    font-size: 10.5px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .column-body {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-height: 56px;
  }

  .column-empty {
    padding: 10px 2px;
    font-size: 11.5px;
    line-height: 1.8;
    color: var(--ink-3);
    font-family: var(--sans);
  }

  .hook {
    background: var(--paper-card);
    border: 1px solid var(--hairline);
    border-radius: 2px;
    padding: 9px 9px 10px;
  }

  .hook.overdue {
    border-left: 2px solid var(--cinnabar);
    padding-left: 8px;
  }

  .hook-kind {
    font-family: var(--sans);
    font-size: 9.5px;
    letter-spacing: 0.14em;
    color: var(--ink-3);
  }

  .hook-title {
    margin: 2px 0 5px;
    font-size: 13.5px;
    line-height: 1.5;
    letter-spacing: 0.03em;
  }

  .hook-meta {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 8px;
    font-family: var(--sans);
    font-size: 9.5px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .hook-alert {
    margin-top: 6px;
    font-family: var(--sans);
    font-size: 10px;
    letter-spacing: 0.04em;
    color: var(--cinnabar);
  }

  .hook-note {
    margin-top: 6px;
    font-size: 11px;
    line-height: 1.7;
    color: var(--ink-3);
  }

  .hook-payoff {
    margin-top: 6px;
    padding-top: 6px;
    border-top: 1px dashed var(--hairline);
    font-size: 10.5px;
    line-height: 1.7;
    color: var(--ink-2);
  }
</style>
