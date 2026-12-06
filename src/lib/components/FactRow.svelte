<script lang="ts">
  import type { Fact } from '../types';
  import { factRange, factTypeLabel } from '../labels';
  import Badge from './Badge.svelte';

  interface Props {
    fact: Fact;
    showSubject?: boolean;
  }
  let { fact, showSubject = false }: Props = $props();
</script>

<li class="fact-row">
  <span class="fact-dot" aria-hidden="true"></span>
  <div class="fact-main">
    <div class="fact-line">
      {#if showSubject}<span class="fact-subject-inline">{fact.subjectName}</span>{/if}
      <span class="fact-pred">{fact.predicate}</span>
      <span class="fact-arrow" aria-hidden="true">→</span>
      <span class="fact-obj">{fact.objectText}</span>
      <Badge label={factTypeLabel(fact.factType)} tone={fact.factType} />
    </div>
    <div class="fact-meta">
      <span>{factRange(fact.validFromChapter, fact.validUntilChapter)}</span>
      <span class="fact-source">源自第 {fact.sourceChapter} 章</span>
      <span class="fact-confidence">置信 {fact.confidence.toFixed(2)}</span>
    </div>
  </div>
</li>

<style>
  .fact-row {
    position: relative;
    display: flex;
    gap: 14px;
    padding: 11px 0 10px;
  }

  .fact-dot {
    flex: none;
    width: 7px;
    height: 7px;
    margin-top: 7px;
    border-radius: 50%;
    background: var(--paper);
    border: 1px solid var(--ink-2);
    box-shadow: 0 0 0 3px var(--paper);
    z-index: 1;
  }

  .fact-main {
    min-width: 0;
    flex: 1;
  }

  .fact-line {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    font-size: 14.5px;
    line-height: 1.7;
  }

  .fact-subject-inline {
    font-weight: 600;
  }

  .fact-pred {
    color: var(--ink-2);
    font-size: 13px;
    letter-spacing: 0.04em;
  }

  .fact-arrow {
    color: var(--ink-3);
    font-size: 12px;
  }

  .fact-obj {
    color: var(--ink);
  }

  .fact-meta {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
    margin-top: 3px;
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.03em;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .fact-confidence {
    color: var(--ink-3);
    opacity: 0.85;
  }
</style>
