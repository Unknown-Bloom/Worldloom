<script lang="ts">
  import type { Hook, Issue, StyleMetrics } from '../types';
  import { fmtNum } from '../labels';

  interface Props {
    issues: Issue[];
    hooks: Hook[];
    style: StyleMetrics | null;
    chapterCount: number;
    threshold?: number;
  }
  let { issues, hooks, style, chapterCount, threshold = 8 }: Props = $props();

  const chapterCounts = $derived.by(() => {
    const counts = new Map<number, number>();
    for (const issue of issues) {
      counts.set(issue.chapterIdx, (counts.get(issue.chapterIdx) ?? 0) + 1);
    }
    return counts;
  });

  const chapters = $derived(
    Array.from({ length: Math.max(chapterCount, 1) }, (_, i) => ({
      idx: i + 1,
      count: chapterCounts.get(i + 1) ?? 0
    }))
  );
  const maxCount = $derived(Math.max(1, ...chapters.map((c) => c.count)));

  const totalHooks = $derived(hooks.length);
  const resolvedHooks = $derived(hooks.filter((h) => h.status === 'resolved').length);
  const rate = $derived(totalHooks === 0 ? 0 : resolvedHooks / totalHooks);
  const C = 2 * Math.PI * 52;

  const overdue = $derived(
    hooks.filter(
      (hook) =>
        (hook.status === 'open' || hook.status === 'progressing') &&
        chapterCount - hook.lastAdvancedChapter > threshold
    )
  );

  function alpha(count: number): number {
    if (count === 0) return 0;
    return 0.1 + Math.min(count / maxCount, 1) * 0.6;
  }
</script>

<div class="audit">
  <section class="card-block">
    <div class="block-head">
      <h2 class="section-title">矛盾热力图</h2>
      <span class="hint">按章统计问题密度</span>
    </div>
    <div class="heatmap" role="list" aria-label="各章问题数">
      {#each chapters as chapter (chapter.idx)}
        <div
          class="heat-cell"
          class:heat-cell--empty={chapter.count === 0}
          style={chapter.count > 0 ? `background:rgba(166,61,47,${alpha(chapter.count).toFixed(2)})` : ''}
          role="listitem"
          aria-label={`第${chapter.idx}章 ${chapter.count} 个问题`}
          title={`第 ${chapter.idx} 章 · ${chapter.count} 个问题`}
        >
          <span class="heat-idx">{chapter.idx}</span>
          {#if chapter.count > 0}<span class="heat-count">{chapter.count}</span>{/if}
        </div>
      {/each}
    </div>
    <div class="heat-legend">
      <span>疏</span>
      <span class="heat-gradient" aria-hidden="true"></span>
      <span>密</span>
      <span class="legend-note">{fmtNum(issues.length)} 个问题 · {fmtNum(chapters.length)} 章</span>
    </div>
  </section>

  <section class="card-block recovery">
    <div class="block-head">
      <h2 class="section-title">伏笔回收率</h2>
      <span class="hint">已收 / 已埋</span>
    </div>
    <div class="ring-row">
      <svg viewBox="0 0 132 132" class="ring" role="img" aria-label={`伏笔回收率 ${Math.round(rate * 100)}%`}>
        <circle cx="66" cy="66" r="52" fill="none" stroke="rgba(27,26,23,.1)" stroke-width="5" />
        <circle
          cx="66"
          cy="66"
          r="52"
          fill="none"
          stroke="var(--moss)"
          stroke-width="5"
          stroke-linecap="butt"
          stroke-dasharray={`${(rate * C).toFixed(1)} ${C.toFixed(1)}`}
          transform="rotate(-90 66 66)"
        />
        <text x="66" y="64" text-anchor="middle" class="ring-value">{Math.round(rate * 100)}%</text>
        <text x="66" y="82" text-anchor="middle" class="ring-label">回收率</text>
      </svg>
      <div class="ring-side">
        <div class="ring-stat"><span class="ring-num">{resolvedHooks}</span><span>已收线</span></div>
        <div class="ring-stat"><span class="ring-num">{totalHooks - resolvedHooks}</span><span>仍悬着</span></div>
        {#if overdue.length > 0}
          <p class="overdue-note">其中 {overdue.length} 条已超期未动</p>
        {/if}
      </div>
    </div>

    {#if overdue.length > 0}
      <ul class="overdue-list">
        {#each overdue as hook (hook.id)}
          <li>
            <span class="overdue-title">{hook.title}</span>
            <span class="overdue-meta">第 {hook.lastAdvancedChapter} 章后未推进</span>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  <section class="card-block">
    <div class="block-head">
      <h2 class="section-title">文风漂移</h2>
      <span class="hint">{style?.baselineLabel ?? '尚无基线'} → {style?.currentLabel ?? '当前'}</span>
    </div>

    {#if style && style.metrics.length > 0}
      <div class="metrics">
        {#each style.metrics as metric (metric.key)}
          {@const delta = metric.current - metric.baseline}
          <div class="metric">
            <span class="metric-label">{metric.label}</span>
            <span class="metric-values">
              {metric.baseline}<span class="metric-unit">{metric.unit}</span>
              <span class="metric-arrow" aria-hidden="true">→</span>
              <strong>{metric.current}<span class="metric-unit">{metric.unit}</span></strong>
            </span>
            <span class="metric-delta" class:up={delta > 0} class:down={delta < 0}>
              {delta > 0 ? '+' : ''}{Number.isInteger(delta) ? delta : delta.toFixed(1)}
            </span>
          </div>
        {/each}
      </div>
    {/if}

    <ul class="drift-list">
      {#each style?.drift ?? [] as item (item.label)}
        <li class="drift drift--{item.level}">
          <span class="drift-dot" aria-hidden="true"></span>
          <div>
            <p class="drift-label">{item.label}</p>
            <p class="drift-note">{item.note}</p>
          </div>
        </li>
      {/each}
    </ul>
  </section>
</div>

<style>
  .audit {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .card-block {
    background: var(--paper-card);
    border: 1px solid var(--hairline);
    border-radius: var(--radius);
    padding: 14px;
  }

  .block-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
    padding-bottom: 9px;
    border-bottom: 1px solid var(--hairline);
    margin-bottom: 11px;
  }

  .block-head .hint {
    font-size: 9.5px;
    text-align: right;
  }

  .heatmap {
    display: grid;
    grid-template-columns: repeat(6, 1fr);
    gap: 4px;
  }

  .heat-cell {
    position: relative;
    aspect-ratio: 1;
    border-radius: 1px;
    display: flex;
    align-items: center;
    justify-content: center;
    min-height: 30px;
  }

  .heat-cell--empty {
    background: rgba(27, 26, 23, 0.04);
  }

  .heat-idx {
    font-family: var(--mono);
    font-size: 9px;
    color: rgba(27, 26, 23, 0.5);
  }

  .heat-cell:not(.heat-cell--empty) .heat-idx {
    color: rgba(251, 248, 240, 0.85);
  }

  .heat-count {
    position: absolute;
    top: 2px;
    right: 3px;
    font-family: var(--sans);
    font-size: 8px;
    color: rgba(251, 248, 240, 0.9);
  }

  .heat-legend {
    display: flex;
    align-items: center;
    gap: 7px;
    margin-top: 10px;
    font-family: var(--sans);
    font-size: 9.5px;
    color: var(--ink-3);
  }

  .heat-gradient {
    width: 70px;
    height: 4px;
    background: linear-gradient(90deg, rgba(166, 61, 47, 0.1), rgba(166, 61, 47, 0.7));
  }

  .legend-note {
    margin-left: auto;
    font-variant-numeric: tabular-nums;
  }

  .ring-row {
    display: flex;
    align-items: center;
    gap: 16px;
  }

  .ring {
    width: 116px;
    height: 116px;
    flex: none;
  }

  .ring-value {
    font-family: var(--serif);
    font-size: 24px;
    fill: var(--ink);
    font-variant-numeric: tabular-nums;
  }

  .ring-label {
    font-family: var(--sans);
    font-size: 8.5px;
    letter-spacing: 0.18em;
    fill: var(--ink-3);
  }

  .ring-side {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .ring-stat {
    display: flex;
    align-items: baseline;
    gap: 7px;
    font-family: var(--sans);
    font-size: 11px;
    color: var(--ink-2);
  }

  .ring-num {
    font-family: var(--serif);
    font-size: 19px;
    color: var(--ink);
    font-variant-numeric: tabular-nums;
  }

  .overdue-note {
    font-family: var(--sans);
    font-size: 10px;
    color: var(--cinnabar);
  }

  .overdue-list {
    margin-top: 12px;
    padding-top: 9px;
    border-top: 1px dashed var(--hairline);
    display: flex;
    flex-direction: column;
    gap: 6px;
    list-style: none;
  }

  .overdue-list li {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
  }

  .overdue-title {
    font-size: 12px;
    color: var(--ink);
  }

  .overdue-meta {
    font-family: var(--sans);
    font-size: 9.5px;
    color: var(--cinnabar);
    white-space: nowrap;
  }

  .metrics {
    display: flex;
    flex-direction: column;
    gap: 0;
    margin-bottom: 12px;
  }

  .metric {
    display: grid;
    grid-template-columns: 1fr auto 40px;
    align-items: baseline;
    gap: 10px;
    padding: 7px 0;
    border-bottom: 1px solid var(--hairline);
  }

  .metric-label {
    font-family: var(--sans);
    font-size: 11.5px;
    color: var(--ink-2);
  }

  .metric-values {
    font-family: var(--sans);
    font-size: 11px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
    display: inline-flex;
    align-items: baseline;
    gap: 5px;
  }

  .metric-values strong {
    color: var(--ink);
    font-size: 13px;
    font-weight: 600;
  }

  .metric-unit {
    font-size: 8.5px;
    opacity: 0.7;
    margin-left: 1px;
  }

  .metric-arrow {
    color: var(--ink-3);
    font-size: 9px;
  }

  .metric-delta {
    font-family: var(--sans);
    font-size: 10px;
    color: var(--ink-3);
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .metric-delta.up {
    color: var(--cinnabar);
  }

  .metric-delta.down {
    color: var(--moss);
  }

  .drift-list {
    display: flex;
    flex-direction: column;
    gap: 9px;
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .drift {
    display: flex;
    gap: 9px;
    align-items: flex-start;
  }

  .drift-dot {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    margin-top: 6px;
    flex: none;
    background: var(--ink-3);
  }

  .drift--stable .drift-dot {
    background: var(--moss);
  }

  .drift--drift .drift-dot {
    background: var(--ochre);
  }

  .drift--alert .drift-dot {
    background: var(--cinnabar);
  }

  .drift-label {
    font-size: 12.5px;
    color: var(--ink);
    line-height: 1.6;
  }

  .drift-note {
    font-size: 11px;
    color: var(--ink-3);
    line-height: 1.65;
  }
</style>
