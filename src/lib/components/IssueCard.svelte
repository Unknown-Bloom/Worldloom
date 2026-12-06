<script lang="ts">
  /** 引文由宿主从原文切片，未必落在句末；补一个省略号，避免看起来像整句。 */
  function clipped(quote: string): boolean {
    const t = quote.trim();
    return t.length > 0 && !/[。！？…”」』.!?"]$/.test(t);
  }

  import type { Issue } from '../types';
  import { severityLabel } from '../labels';
  import Badge from './Badge.svelte';

  interface Props {
    issue: Issue;
    onaction: (action: 'dismiss' | 'resolve' | 'rewrite') => void;
  }
  let { issue, onaction }: Props = $props();

  const statusLabel: Record<string, string> = {
    open: '待处理',
    auto_fixed: '已由 AI 重写',
    human_pending: '待人工确认',
    dismissed: '已忽略',
    resolved: '已修复'
  };

  const actionable = $derived(issue.status === 'open' || issue.status === 'human_pending');
  const typeLabel = $derived(issue.type);
</script>

<article class="issue" class:issue--done={!actionable}>
  <span class="severity-bar severity-bar--{issue.severity}" aria-hidden="true"></span>

  <div class="issue-body">
    <header class="issue-head">
      <div class="issue-tags">
        <Badge label={severityLabel(issue.severity)} tone={issue.severity} />
        <span class="issue-type">{typeLabel}</span>
        <span class="issue-chapter">第 {issue.chapterIdx} 章</span>
      </div>
      {#if !actionable}
        <Badge label={statusLabel[issue.status]} tone={issue.status === 'resolved' || issue.status === 'auto_fixed' ? 'resolved' : 'rumor'} />
      {/if}
    </header>

    <p class="issue-expl">{issue.explanation}</p>

    {#if issue.evidence.length > 0}
      <div class="evidence">
        {#each issue.evidence as ref, index (index)}
          <blockquote class="quote">
            {ref.quote}{clipped(ref.quote) ? '…' : ''}
            <cite class="quote-cite">
              第 {ref.chapterIdx} 章 ·
              {ref.lineStart === ref.lineEnd
                ? `第 ${ref.lineStart} 行`
                : `第 ${ref.lineStart}–${ref.lineEnd} 行`}
            </cite>
          </blockquote>
        {/each}
      </div>
    {/if}

    {#if issue.conflictingFactIds.length > 0}
      <p class="conflict-facts">
        冲突事实
        <span class="mono">{issue.conflictingFactIds.join(' · ')}</span>
      </p>
    {/if}

    <div class="fix">
      <span class="fix-label">建议</span>
      <span>{issue.suggestedFix}</span>
    </div>

    <footer class="issue-foot">
      <span class="confidence">置信 {issue.confidence.toFixed(2)} · <span class="mono">{issue.code}</span></span>
      {#if actionable}
        <div class="issue-actions">
          <button class="btn btn-ghost btn-sm" type="button" onclick={() => onaction('dismiss')}>
            忽略
          </button>
          <button class="btn btn-sm" type="button" onclick={() => onaction('resolve')}>
            标记已修
          </button>
          <button class="btn btn-primary btn-sm" type="button" onclick={() => onaction('rewrite')}>
            让 AI 重写
          </button>
        </div>
      {/if}
    </footer>
  </div>
</article>

<style>
  .issue {
    position: relative;
    display: flex;
    gap: 12px;
    background: var(--paper-card);
    border: 1px solid var(--hairline);
    border-radius: var(--radius);
    padding: 14px 14px 13px 12px;
  }

  .issue--done {
    background: rgba(251, 248, 240, 0.55);
  }

  .severity-bar {
    flex: none;
    width: 3px;
    border-radius: 1px;
    align-self: stretch;
  }

  .severity-bar--blocker {
    background: var(--cinnabar);
  }

  .severity-bar--major {
    background: #b4712f;
  }

  .severity-bar--minor {
    background: #b39a55;
  }

  .severity-bar--pending {
    background: var(--ink-3);
  }

  .issue-body {
    flex: 1;
    min-width: 0;
  }

  .issue-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
  }

  .issue-tags {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 7px;
  }

  .issue-type {
    font-size: 13px;
    letter-spacing: 0.04em;
  }

  .issue-chapter {
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.06em;
    color: var(--ink-3);
  }

  .issue-expl {
    margin: 9px 0 10px;
    font-size: 13.5px;
    line-height: 1.85;
    color: var(--ink);
  }

  .evidence {
    display: flex;
    flex-direction: column;
    gap: 7px;
    margin-bottom: 10px;
  }

  .conflict-facts {
    margin: 0 0 9px;
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.04em;
    color: var(--ink-3);
    display: flex;
    gap: 8px;
    align-items: baseline;
  }

  .conflict-facts .mono {
    font-size: 10px;
    color: var(--ink-2);
  }

  .fix {
    display: flex;
    gap: 8px;
    padding: 8px 10px;
    background: rgba(44, 74, 99, 0.045);
    border: 1px solid rgba(44, 74, 99, 0.14);
    border-radius: 2px;
    font-size: 12px;
    line-height: 1.75;
    color: var(--ink-2);
  }

  .fix-label {
    flex: none;
    font-family: var(--sans);
    font-size: 10px;
    letter-spacing: 0.14em;
    color: var(--indigo);
    padding-top: 2px;
  }

  .issue-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    margin-top: 11px;
  }

  .confidence {
    font-family: var(--sans);
    font-size: 10px;
    letter-spacing: 0.02em;
    color: var(--ink-3);
  }

  .confidence .mono {
    font-size: 9.5px;
    opacity: 0.8;
  }

  .issue-actions {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }

  @media (max-width: 380px) {
    .issue {
      padding-right: 11px;
    }

    .issue-actions {
      width: 100%;
    }

    .issue-actions :global(.btn) {
      flex: 1;
    }
  }
</style>
