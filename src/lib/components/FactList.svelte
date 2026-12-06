<script lang="ts">
  import type { Fact } from '../types';
  import FactRow from './FactRow.svelte';
  import Empty from './Empty.svelte';

  interface Props {
    facts: Fact[];
    grouped?: boolean;
    showSubject?: boolean;
    emptyLine?: string;
  }
  let {
    facts,
    grouped = false,
    showSubject = true,
    emptyLine = '还没有落进名册的事实，世界仍在口耳之间。'
  }: Props = $props();

  interface Group {
    subjectId: string;
    subjectName: string;
    facts: Fact[];
  }

  const groups = $derived.by<Group[]>(() => {
    if (!grouped) return [];
    const map = new Map<string, Group>();
    for (const fact of facts) {
      const group = map.get(fact.subjectId);
      if (group) group.facts.push(fact);
      else
        map.set(fact.subjectId, {
          subjectId: fact.subjectId,
          subjectName: fact.subjectName,
          facts: [fact]
        });
    }
    return [...map.values()];
  });

  const ordered = $derived(
    [...facts].sort(
      (a, b) => a.validFromChapter - b.validFromChapter || a.sourceChapter - b.sourceChapter
    )
  );
</script>

{#if facts.length === 0}
  <Empty line={emptyLine} />
{:else if grouped}
  <div class="fact-groups">
    {#each groups as group (group.subjectId)}
      <section class="fact-group">
        <header class="fact-group-head">
          <h3 class="fact-subject">{group.subjectName}</h3>
          <span class="fact-count">{group.facts.length} 条</span>
        </header>
        <ul class="fact-list">
          {#each group.facts as fact (fact.id)}
            <FactRow {fact} />
          {/each}
        </ul>
      </section>
    {/each}
  </div>
{:else}
  <ul class="fact-list">
    {#each ordered as fact (fact.id)}
      <FactRow {fact} {showSubject} />
    {/each}
  </ul>
{/if}

<style>
  .fact-groups {
    display: flex;
    flex-direction: column;
    gap: 24px;
  }

  .fact-group-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
    padding-bottom: 6px;
    border-bottom: 1px solid var(--hairline);
  }

  .fact-subject {
    font-size: 15px;
    letter-spacing: 0.08em;
  }

  .fact-count {
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.1em;
    color: var(--ink-3);
  }

  .fact-list {
    position: relative;
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .fact-list::before {
    content: '';
    position: absolute;
    left: 3px;
    top: 8px;
    bottom: 8px;
    width: 1px;
    background: var(--hairline);
  }
</style>
