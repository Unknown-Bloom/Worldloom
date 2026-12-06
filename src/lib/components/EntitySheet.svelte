<script lang="ts">
  import type { Entity, Fact } from '../types';
  import Badge from './Badge.svelte';
  import FactList from './FactList.svelte';

  interface Props {
    entity: Entity;
    facts: Fact[];
  }
  let { entity, facts }: Props = $props();

  const statusLabel: Record<string, string> = {
    active: '在场',
    dead: '已死亡',
    missing: '失踪',
    sealed: '封存'
  };

  const sheetEntries = $derived(
    Object.entries(entity.sheet).map(([key, value]) => ({
      key,
      value: Array.isArray(value) ? value.join('、') : String(value)
    }))
  );
</script>

<div class="entity-sheet">
  <div class="entity-head">
    <div class="entity-name-row">
      <h2 class="entity-name">{entity.name}</h2>
      <Badge label={statusLabel[entity.status] ?? entity.status} tone={entity.status === 'active' ? 'canon' : 'rumor'} />
    </div>
    <p class="entity-line">{entity.oneLiner}</p>
  </div>

  <div class="entity-meta">
    <div>
      <span class="meta-label">别名</span>
      <span class="meta-value">{entity.aliases.length ? entity.aliases.join(' · ') : '无'}</span>
    </div>
    <div>
      <span class="meta-label">首次登场</span>
      <span class="meta-value">
        {entity.firstAppearanceChapter > 0 ? `第 ${entity.firstAppearanceChapter} 章` : '导入基线'}
      </span>
    </div>
    <div>
      <span class="meta-label">来源</span>
      <span class="meta-value">{entity.origin === 'imported' ? '导入' : '推导'}</span>
    </div>
  </div>

  <hr class="thread" />

  <section class="sheet-section">
    <h3 class="section-title">角色档</h3>
    {#if sheetEntries.length === 0}
      <p class="hint">这张卡还空着，等待正文里的第一次描摹。</p>
    {:else}
      <dl class="sheet-table">
        {#each sheetEntries as entry (entry.key)}
          <div class="sheet-row">
            <dt>{entry.key}</dt>
            <dd>{entry.value}</dd>
          </div>
        {/each}
      </dl>
    {/if}
  </section>

  <section class="sheet-section">
    <h3 class="section-title">相关事实 · 时间线</h3>
    <FactList facts={facts} emptyLine="关于此人，还没有被记下的事实。" />
  </section>
</div>

<style>
  .entity-head {
    padding-bottom: 12px;
  }

  .entity-name-row {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 5px 0 7px;
  }

  .entity-name {
    font-size: 26px;
    letter-spacing: 0.1em;
    line-height: 1.3;
  }

  .entity-line {
    font-size: 14px;
    line-height: 1.85;
    color: var(--ink-2);
    text-indent: 2em;
  }

  .entity-meta {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 12px 0;
    border-top: 1px solid var(--hairline);
    border-bottom: 1px solid var(--hairline);
  }

  .entity-meta > div {
    display: flex;
    gap: 12px;
    font-size: 12.5px;
  }

  .meta-label {
    width: 58px;
    flex: none;
    font-family: var(--sans);
    font-size: 11px;
    letter-spacing: 0.1em;
    color: var(--ink-3);
    padding-top: 1px;
  }

  .meta-value {
    color: var(--ink-2);
    line-height: 1.7;
  }

  .thread {
    margin: 0;
  }

  .sheet-section {
    padding-top: 16px;
  }

  .sheet-section .section-title {
    margin-bottom: 10px;
  }

  .sheet-table {
    margin: 0;
    border-top: 1px solid var(--hairline);
  }

  .sheet-row {
    display: grid;
    grid-template-columns: 72px 1fr;
    gap: 12px;
    padding: 8px 0;
    border-bottom: 1px solid var(--hairline);
  }

  .sheet-row dt {
    font-family: var(--sans);
    font-size: 11.5px;
    letter-spacing: 0.08em;
    color: var(--ink-3);
    padding-top: 2px;
  }

  .sheet-row dd {
    margin: 0;
    font-size: 13.5px;
    line-height: 1.8;
    color: var(--ink);
  }
</style>
