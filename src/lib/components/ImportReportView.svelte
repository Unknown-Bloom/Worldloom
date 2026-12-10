<script lang="ts">
  import type { ImportReport } from '../types';
  import { fmtNum, fmtCny } from '../labels';
  import Badge from './Badge.svelte';
  import Icon from './Icon.svelte';

  interface Props {
    report: ImportReport;
    onfinish: () => void;
  }
  let { report, onfinish }: Props = $props();

  let chosen = $state<Record<string, string>>({});
  let merged = $state<Record<string, string>>({});

  const totalEntities = $derived(report.entityStats.reduce((sum, stat) => sum + stat.added, 0));

  const options = [
    { value: 'setting', label: '以设定为准' },
    { value: 'manuscript', label: '以正文为准' },
    { value: 'rumor', label: '保留为传闻' }
  ];
</script>

<div class="report">
  <header class="report-head">
    <div>
      <span class="eyebrow">ALIGNMENT</span>
      <h2 class="report-title">对齐报告</h2>
    </div>
    <p class="report-cost">
      本次抽取花费 {fmtCny(report.costCny)}
      {#if (report.cacheHitTokens ?? 0) + (report.cacheMissTokens ?? 0) > 0}
        · 缓存命中 {fmtNum(report.cacheHitTokens ?? 0)} /
        {fmtNum((report.cacheHitTokens ?? 0) + (report.cacheMissTokens ?? 0))} 输入 tokens
      {/if}
    </p>
  </header>

  {#if report.warnings?.length}
    <ul class="notice-list" aria-label="导入告警">
      {#each report.warnings as warning}
        <li>{warning}</li>
      {/each}
    </ul>
  {/if}

  <div class="report-stats">
    <div class="stat"><div class="stat-value">{totalEntities}</div><div class="stat-label">新增实体</div></div>
    <div class="stat"><div class="stat-value">{fmtNum(report.factsAdded)}</div><div class="stat-label">抽取事实</div></div>
    <div class="stat"><div class="stat-value">{fmtNum(report.hooksFound)}</div><div class="stat-label">发现伏笔</div></div>
    <div class="stat"><div class="stat-value urgent">{report.conflicts.length}</div><div class="stat-label">待裁决</div></div>
  </div>

  <section class="entity-stats">
    {#each report.entityStats as stat (stat.kind)}
      <div class="entity-stat">
        <span class="entity-stat-label">{stat.label}</span>
        <span class="entity-stat-num">{stat.count}</span>
        <span class="entity-stat-added">+{stat.added}</span>
      </div>
    {/each}
  </section>

  <section class="block">
    <div class="block-head">
      <h3 class="section-title">冲突裁决</h3>
      <span class="hint">设定与正文不一致，须由你拍板</span>
    </div>

    {#each report.conflicts as conflict (conflict.id)}
      {@const picked = chosen[conflict.id]}
      <article class="conflict">
        <header class="conflict-head">
          <span class="conflict-entity">{conflict.entityName}</span>
          <span class="conflict-field">{conflict.field}</span>
          <span class="conflict-chapter">第 {conflict.chapterIdx} 章</span>
        </header>

        <div class="duel">
          <div class="side">
            <span class="side-label">设定</span>
            <p>{conflict.settingText}</p>
          </div>
          <div class="side side--manuscript">
            <span class="side-label">正文</span>
            <p>{conflict.manuscriptText}</p>
          </div>
        </div>

        {#if picked}
          <p class="picked">
            <Icon name="check" size={13} />
            已定为「{options.find((o) => o.value === picked)?.label}」
          </p>
        {:else}
          <div class="verdict-row" role="group" aria-label={`裁决${conflict.entityName}的${conflict.field}`}>
            {#each options as option (option.value)}
              <button
                type="button"
                class="verdict"
                class:chosen={picked === option.value}
                onclick={() => (chosen = { ...chosen, [conflict.id]: option.value })}
              >
                {option.label}
              </button>
            {/each}
          </div>
        {/if}
      </article>
    {/each}
  </section>

  <section class="block">
    <div class="block-head">
      <h3 class="section-title">疑似重名</h3>
      <span class="hint">名称精确 → 别名交集 → 编辑距离</span>
    </div>

    {#each report.duplicates as pair (pair.id)}
      {@const decision = merged[pair.id]}
      <article class="dup">
        <div class="dup-names">
          <span class="dup-name">{pair.primary.name}</span>
          <span class="dup-alias">{pair.primary.aliases.join(' · ') || '无别名'}</span>
          <span class="dup-eq" aria-hidden="true">≈</span>
          <span class="dup-name">{pair.secondary.name}</span>
          <span class="dup-alias">{pair.secondary.aliases.join(' · ') || '无别名'}</span>
        </div>
        <div class="dup-foot">
          <span class="dup-conf">置信 {Math.round(pair.confidence * 100)}%</span>
          {#if decision}
            <Badge label={decision} tone={decision === '已合并' ? 'resolved' : 'rumor'} />
          {:else}
            <div class="dup-actions">
              <button class="btn btn-ghost btn-sm" type="button" onclick={() => (merged = { ...merged, [pair.id]: '分别保留' })}>
                分别保留
              </button>
              <button class="btn btn-sm" type="button" onclick={() => (merged = { ...merged, [pair.id]: '已合并' })}>
                <Icon name="merge" size={13} />
                合并
              </button>
            </div>
          {/if}
        </div>
      </article>
    {/each}
  </section>

  <button class="btn btn-primary btn-block finish" type="button" onclick={onfinish}>
    进入世界
    <Icon name="arrow" size={16} />
  </button>
  <p class="finish-hint">导入内容已锁定为 canon；正文抽取的事实标为 derived，可随时回滚到基线。</p>
</div>

<style>
  .report {
    display: flex;
    flex-direction: column;
    gap: 18px;
  }

  .report-head {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 12px;
  }

  .report-title {
    margin-top: 3px;
    font-size: 21px;
    letter-spacing: 0.08em;
  }

  .report-cost {
    font-family: var(--sans);
    font-size: 10.5px;
    color: var(--ink-3);
  }

  .notice-list {
    list-style: none;
    margin: 0;
    padding: 9px 11px;
    border-left: 2px solid var(--ochre);
    background: rgba(138, 106, 47, 0.06);
    border-radius: 0 var(--radius) var(--radius) 0;
    font-size: 12px;
    line-height: 1.7;
    color: var(--ink-2);
  }

  .notice-list li + li {
    margin-top: 3px;
  }

  .report-stats {
    display: flex;
    border-top: 1px solid var(--hairline);
    border-bottom: 1px solid var(--hairline);
  }

  .report-stats .urgent {
    color: var(--cinnabar);
  }

  .entity-stats {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .entity-stat {
    display: inline-flex;
    align-items: baseline;
    gap: 5px;
    padding: 4px 10px;
    border: 1px solid var(--hairline);
    border-radius: 2px;
    font-family: var(--sans);
    font-size: 10.5px;
    color: var(--ink-2);
  }

  .entity-stat-num {
    font-family: var(--serif);
    font-size: 14px;
    color: var(--ink);
    font-variant-numeric: tabular-nums;
  }

  .entity-stat-added {
    color: var(--moss);
    font-size: 9.5px;
  }

  .block {
    display: flex;
    flex-direction: column;
    gap: 9px;
  }

  .block-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
    padding-bottom: 6px;
    border-bottom: 1px solid var(--hairline);
  }

  .block-head .hint {
    font-size: 10px;
    text-align: right;
  }

  .conflict {
    background: var(--paper-card);
    border: 1px solid var(--hairline);
    border-radius: var(--radius);
    padding: 12px;
  }

  .conflict-head {
    display: flex;
    align-items: baseline;
    gap: 8px;
    font-family: var(--sans);
    font-size: 11px;
    color: var(--ink-2);
  }

  .conflict-entity {
    font-family: var(--serif);
    font-size: 14px;
    color: var(--ink);
    letter-spacing: 0.05em;
  }

  .conflict-field {
    color: var(--cinnabar);
  }

  .conflict-chapter {
    margin-left: auto;
    color: var(--ink-3);
    font-size: 10px;
  }

  .duel {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
    margin: 9px 0 10px;
  }

  .side {
    padding: 8px 10px;
    background: rgba(27, 26, 23, 0.025);
    border-radius: 2px;
    border-top: 1px solid var(--hairline);
  }

  .side--manuscript {
    background: rgba(166, 61, 47, 0.04);
    border-top-color: rgba(166, 61, 47, 0.3);
  }

  .side-label {
    display: block;
    font-family: var(--sans);
    font-size: 9.5px;
    letter-spacing: 0.16em;
    color: var(--ink-3);
    margin-bottom: 3px;
  }

  .side p {
    font-size: 12px;
    line-height: 1.8;
    color: var(--ink);
  }

  .verdict-row {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .verdict {
    appearance: none;
    padding: 5px 10px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: transparent;
    font-family: var(--sans);
    font-size: 11px;
    color: var(--ink-2);
    cursor: pointer;
    transition: all 0.18s var(--ease);
  }

  .verdict:hover {
    border-color: var(--ink-2);
    color: var(--ink);
  }

  .verdict.chosen {
    color: var(--cinnabar);
    border-color: rgba(166, 61, 47, 0.5);
    background: var(--cinnabar-soft);
  }

  .picked {
    display: flex;
    align-items: center;
    gap: 5px;
    font-family: var(--sans);
    font-size: 11px;
    color: var(--moss);
  }

  .dup {
    background: var(--paper-card);
    border: 1px solid var(--hairline);
    border-radius: var(--radius);
    padding: 10px 12px;
  }

  .dup-names {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 3px 8px;
    font-size: 12.5px;
  }

  .dup-name {
    font-family: var(--serif);
    font-size: 15px;
    letter-spacing: 0.05em;
  }

  .dup-alias {
    font-family: var(--sans);
    font-size: 10px;
    color: var(--ink-3);
  }

  .dup-eq {
    font-size: 12px;
    color: var(--cinnabar);
    padding: 0 2px;
  }

  .dup-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-top: 8px;
    padding-top: 8px;
    border-top: 1px dashed var(--hairline);
  }

  .dup-conf {
    font-family: var(--sans);
    font-size: 10px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .dup-actions {
    display: flex;
    gap: 6px;
  }

  .finish {
    margin-top: 4px;
  }

  .finish-hint {
    font-family: var(--sans);
    font-size: 10.5px;
    line-height: 1.75;
    color: var(--ink-3);
    text-align: center;
  }
</style>
