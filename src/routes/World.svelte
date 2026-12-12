<script lang="ts">
  /** 第 0 章是导入基线，不是"序章"；显示成"第 0 章登场"只会让人困惑。 */
  function debut(idx: number): string {
    if (!idx || idx <= 0) return '导入时已在场';
    return `第 ${idx} 章登场`;
  }

  import { onMount } from 'svelte';
  import type {
    Entity,
    Fact,
    Graph,
    Hook,
    Relation,
    Settings,
    WorldDetail
  } from '../lib/types';
  import { invoke, errorText } from '../lib/bridge';
  import { navigate } from '../lib/router.svelte';
  import { rememberWorld } from '../lib/session.svelte';
  import { toast } from '../lib/toast.svelte';
  import { ENTITY_KINDS, kindLabel, fmtNum, fmtWords, relTime } from '../lib/labels';
  import TopBar from '../lib/components/TopBar.svelte';
  import Segmented from '../lib/components/Segmented.svelte';
  import Sheet from '../lib/components/Sheet.svelte';
  import EntitySheet from '../lib/components/EntitySheet.svelte';
  import FactList from '../lib/components/FactList.svelte';
  import HookBoard from '../lib/components/HookBoard.svelte';
  import RelationGraph from '../lib/components/RelationGraph.svelte';
  import Empty from '../lib/components/Empty.svelte';
  import Badge from '../lib/components/Badge.svelte';
  import Icon from '../lib/components/Icon.svelte';
  import BackupSheet from '../lib/components/BackupSheet.svelte';

  interface Props {
    worldId: string;
  }
  let { worldId }: Props = $props();

  type Tab = 'entities' | 'facts' | 'hooks' | 'relations';
  let tab = $state<Tab>('entities');
  let loading = $state(true);
  let failed = $state('');
  let world = $state<WorldDetail | null>(null);
  let entities = $state<Entity[]>([]);
  let facts = $state<Fact[]>([]);
  let hooks = $state<Hook[]>([]);
  let relations = $state<Relation[]>([]);
  let activeOnly = $state(true);
  let selected = $state<Entity | null>(null);
  let relationCenter = $state('');
  let hookThreshold = $state(8);
  let exporting = $state(false);
  let exportOpen = $state(false);
  let exportJson = $state('');
  let exportName = $state('');
  let edgeCount = $derived(relations.length);
  const displayTags = $derived(
    world ? world.tags.filter((tag) => tag !== world?.genre).slice(0, 4) : []
  );

  const graph = $derived<Graph>({
    nodes: entities.map((entity) => ({ id: entity.id, name: entity.name, kind: entity.kind })),
    edges: relations.map((relation) => ({
      id: relation.id,
      src: relation.srcId,
      dst: relation.dstId,
      label: relation.label,
      strength: relation.strength
    }))
  });

  const groups = $derived(
    ENTITY_KINDS.map((kind) => ({
      ...kind,
      items: entities.filter((entity) => entity.kind === kind.key)
    })).filter((group) => group.items.length > 0)
  );

  const visibleFacts = $derived(activeOnly ? facts.filter((fact) => fact.validUntilChapter === null) : facts);
  const selectedFacts = $derived(
    selected ? facts.filter((fact) => fact.subjectId === selected?.id) : []
  );
  const tabs = $derived([
    { value: 'entities', label: '实体', count: entities.length },
    { value: 'facts', label: '事实', count: facts.length },
    { value: 'hooks', label: '伏笔', count: hooks.length },
    { value: 'relations', label: '关系', count: relations.length }
  ]);

  onMount(() => {
    rememberWorld(worldId);
    void load();
  });

  async function load(): Promise<void> {
    loading = true;
    failed = '';
    try {
      const [detail, entityList, factList, hookList, relationList, settings] = await Promise.all([
        invoke<WorldDetail>('world_get', { id: worldId }),
        invoke<Entity[]>('entities_list', { worldId }),
        invoke<Fact[]>('facts_list', { worldId }),
        invoke<Hook[]>('hooks_list', { worldId }),
        invoke<Relation[]>('relations_list', { worldId }),
        invoke<Settings>('settings_get')
      ]);
      world = detail;
      entities = entityList;
      facts = factList;
      hooks = hookList;
      relations = relationList;
      hookThreshold = settings.audit.hookOverdueThreshold;
      relationCenter =
        entityList.find((entity) => entity.kind === 'character')?.id ?? entityList[0]?.id ?? '';
    } catch (error) {
      failed = errorText(error);
      toast(`世界读不出来：${failed}`, 'error');
    } finally {
      loading = false;
    }
  }

  function openReader(idx = 1): void {
    navigate(`/world/${worldId}/chapter/${Math.max(1, idx)}`);
  }

  async function exportWorld(): Promise<void> {
    if (exporting || !world) return;
    exporting = true;
    try {
      const bundle = await invoke<unknown>('world_export', { worldId });
      exportJson = JSON.stringify(bundle, null, 2);
      const stamp = new Date().toISOString().slice(0, 10);
      exportName = `${world.title || 'worldloom'}-${stamp}.worldloom.json`;
      exportOpen = true;
    } catch (error) {
      toast(`导出失败：${errorText(error)}`, 'error');
    } finally {
      exporting = false;
    }
  }
</script>

<div class="wrap page">
  <TopBar title={world?.title ?? '世界'} back="/">
    {#if world}
      <button
        class="btn btn-ghost btn-icon"
        type="button"
        aria-label="问题清单"
        onclick={() => navigate(`/issues/${worldId}`)}
      >
        <Icon name="alert" size={19} />
        {#if world.openIssueCount > 0}<span class="alert-dot" aria-hidden="true"></span>{/if}
      </button>
      <button
        class="btn btn-ghost btn-icon"
        type="button"
        aria-label="运行控制台"
        onclick={() => navigate(`/console/${worldId}`)}
      >
        <Icon name="terminal" size={19} />
      </button>
    {/if}
  </TopBar>

  {#if loading}
    <div class="loading-line">正在铺开世界</div>
  {:else if failed || !world}
    <Empty line="这座世界暂时合上了。" hint={failed} />
  {:else}
    <header class="world-head">
      <div class="head-meta">
        <Badge label={world.entryMode === 'import' ? '导入续写' : '从零孵化'} tone={world.entryMode} />
        <span>{world.genre || '未分类'}</span>
        {#each displayTags as tag (tag)}
          <span class="head-tag">{tag}</span>
        {/each}
        <span class="dot" aria-hidden="true"></span>
        <span>{world.tone || '未定'}</span>
      </div>
      <h1 class="world-title">{world.title}</h1>
      <p class="world-premise">{world.premise}</p>
      <div class="world-sub">
        <span>累计 {fmtWords(world.stats.words)}</span>
        <span class="dot" aria-hidden="true"></span>
        <span>更新于 {relTime(world.updatedAt)}</span>
      </div>
    </header>

    <div class="stats-row world-stats">
      <div class="stat"><div class="stat-value">{fmtNum(world.stats.entities)}</div><div class="stat-label">实体</div></div>
      <div class="stat"><div class="stat-value">{fmtNum(world.stats.facts)}</div><div class="stat-label">事实</div></div>
      <div class="stat"><div class="stat-value">{fmtNum(world.stats.hooks)}</div><div class="stat-label">伏笔</div></div>
      <div class="stat"><div class="stat-value">{fmtNum(world.stats.chapters)}</div><div class="stat-label">章节</div></div>
      <div class="stat"><div class="stat-value" class:urgent={world.stats.issues > 0}>{fmtNum(world.stats.issues)}</div><div class="stat-label">矛盾</div></div>
    </div>

    <div class="world-actions">
      {#if world.stats.chapters === 0}
        <button class="btn btn-sm" type="button" onclick={() => navigate(`/console/${worldId}`)}>
          <Icon name="quill" size={14} />
          开写第一章
        </button>
      {:else}
        <button class="btn btn-sm" type="button" onclick={() => openReader(1)}>
          <Icon name="book" size={14} />
          开始阅读
        </button>
      {/if}
      <button class="btn btn-sm" type="button" onclick={() => navigate(`/import/${worldId}`)}>
        <Icon name="upload" size={14} />
        增量导入
      </button>
      <button class="btn btn-sm" type="button" disabled={exporting} onclick={exportWorld}>
        <Icon name="download" size={14} />
        {exporting ? '正在打包' : '导出世界'}
      </button>
      <span class="spacer"></span>
      <span class="hint">{edgeCount} 条关系线</span>
    </div>

    <Segmented options={tabs} value={tab} label="世界视图" onchange={(value) => (tab = value as Tab)} />

    <section class="tab-body">
      {#if tab === 'entities'}
        {#if groups.length === 0}
          <Empty line="世界还没有长出自己的角色。" hint="点「开写第一章」时会先让 Architect 造世界；也可以导入已有稿子。" />
        {:else}
          {#each groups as group (group.key)}
            <div class="entity-group">
              <header class="group-head">
                <h2 class="section-title">{group.label}</h2>
                <span class="group-count">{group.items.length}</span>
              </header>
              <ul class="entity-list">
                {#each group.items as entity (entity.id)}
                  <li>
                    <button
                      type="button"
                      class="card card--link entity-card"
                      class:card--selected={selected?.id === entity.id}
                      aria-label={`查看${entity.name}的设定`}
                      onclick={() => (selected = entity)}
                    >
                      <div class="entity-top">
                        <h3 class="entity-name">{entity.name}</h3>
                        <span class="entity-chapter">{debut(entity.firstAppearanceChapter)}</span>
                      </div>
                      <p class="entity-line clamp-2">{entity.oneLiner}</p>
                      {#if entity.aliases.length > 0}
                        <p class="entity-alias">又名 {entity.aliases.join(' · ')}</p>
                      {/if}
                    </button>
                  </li>
                {/each}
              </ul>
            </div>
          {/each}
        {/if}
      {:else if tab === 'facts'}
        <div class="facts-toolbar">
          <span class="hint">按主语分组 · 时序化事实</span>
          <label class="switch">
            <input type="checkbox" bind:checked={activeOnly} />
            <span class="switch-track" aria-hidden="true"></span>
            仅当前有效
          </label>
        </div>
        <FactList facts={visibleFacts} grouped emptyLine="一条事实都还没有，人物还只是名字。" />
      {:else if tab === 'hooks'}
        <HookBoard hooks={hooks} currentChapter={world.stats.chapters} threshold={hookThreshold} />
      {:else}
        {#if entities.length === 0}
          <Empty line="还没有可连的线。" />
        {:else}
          <RelationGraph graph={graph} selectedId={relationCenter} onselect={(id) => (relationCenter = id)} />
        {/if}
      {/if}
    </section>

    <div class="thread-knot world-foot">WORLD · {world.id.slice(-4).toUpperCase()}</div>
  {/if}
</div>

<Sheet
  open={!!selected}
  title={selected ? kindLabel(selected.kind) : ''}
  subtitle="ENTITY"
  onclose={() => (selected = null)}
>
  {#snippet children()}
    {#if selected}
      <EntitySheet entity={selected} facts={selectedFacts} />
    {/if}
  {/snippet}
</Sheet>

<BackupSheet
  open={exportOpen}
  title="导出世界"
  filename={exportName}
  json={exportJson}
  onclose={() => (exportOpen = false)}
/>

<style>
  .alert-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--cinnabar);
    flex: none;
  }

  .world-head {
    padding: 4px 0 16px;
  }

  .head-meta {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.08em;
    color: var(--ink-3);
  }

  .dot {
    width: 2px;
    height: 2px;
    border-radius: 50%;
    background: var(--ink-3);
  }

  .head-tag {
    padding: 1px 6px;
    border: 1px solid var(--hairline);
    border-radius: 2px;
    background: rgba(27, 26, 23, 0.025);
    color: var(--ink-2);
  }

  .world-title {
    margin: 9px 0 8px;
    font-size: 30px;
    letter-spacing: 0.1em;
    line-height: 1.3;
  }

  .world-premise {
    font-size: 14px;
    line-height: 1.9;
    color: var(--ink-2);
    text-indent: 2em;
  }

  .world-sub {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 9px;
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.06em;
    color: var(--ink-3);
  }

  .world-stats {
    margin-bottom: 14px;
  }

  .world-stats .urgent {
    color: var(--cinnabar);
  }

  .world-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 16px;
  }

  .tab-body {
    padding-top: 16px;
    display: flex;
    flex-direction: column;
    gap: 20px;
  }

  .entity-group {
    display: flex;
    flex-direction: column;
    gap: 9px;
  }

  .group-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    padding-bottom: 6px;
    border-bottom: 1px solid var(--hairline);
  }

  .group-count {
    font-family: var(--sans);
    font-size: 10px;
    color: var(--ink-3);
  }

  .entity-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .entity-card {
    display: block;
    width: 100%;
    text-align: left;
    padding: 12px 14px 11px;
    color: var(--ink);
    font-family: inherit;
  }

  .entity-top {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
  }

  .entity-name {
    font-size: 16.5px;
    letter-spacing: 0.07em;
  }

  .entity-chapter {
    font-family: var(--sans);
    font-size: 9.5px;
    letter-spacing: 0.04em;
    color: var(--ink-3);
    white-space: nowrap;
  }

  .entity-line {
    margin-top: 4px;
    font-size: 12.5px;
    line-height: 1.75;
    color: var(--ink-2);
  }

  .entity-alias {
    margin-top: 5px;
    font-family: var(--sans);
    font-size: 10px;
    letter-spacing: 0.03em;
    color: var(--ink-3);
  }

  .facts-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 14px;
  }

  .world-foot {
    margin-top: 30px;
  }
</style>
