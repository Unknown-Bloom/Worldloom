<script lang="ts">
  import { onMount } from 'svelte';
  import type { EntryMode, World } from '../lib/types';
  import { invoke } from '../lib/bridge';
  import { navigate } from '../lib/router.svelte';
  import { rememberWorld } from '../lib/session.svelte';
  import { toast } from '../lib/toast.svelte';
  import { fmtNum } from '../lib/labels';
  import Icon from '../lib/components/Icon.svelte';
  import Sheet from '../lib/components/Sheet.svelte';
  import WorldCard from '../lib/components/WorldCard.svelte';
  import Empty from '../lib/components/Empty.svelte';

  let worlds = $state<World[]>([]);
  let loading = $state(true);
  let sheetOpen = $state(false);
  let creating = $state(false);

  const genres = ['悬疑 · 奇幻', '黑暗奇幻', '都市异闻', '科幻', '武侠', '历史', '言情', '其他'];
  const tones = ['冷峻克制', '低饱和 · 潮湿', '明亮轻快', '荒诞', '史诗厚重'];

  let form = $state({
    title: '',
    premise: '',
    genre: genres[0],
    tone: tones[0],
    entryMode: 'scratch' as EntryMode
  });

  const canCreate = $derived(form.title.trim().length > 0 && !creating);
  const totalChapters = $derived(worlds.reduce((sum, w) => sum + w.chapterCount, 0));

  onMount(() => {
    void load();
  });

  async function load(): Promise<void> {
    loading = true;
    try {
      worlds = await invoke<World[]>('world_list');
    } catch (error) {
      toast(`书架没能展开：${(error as Error).message}`, 'error');
    } finally {
      loading = false;
    }
  }

  function openSheet(): void {
    form = {
      title: '',
      premise: '',
      genre: genres[0],
      tone: tones[0],
      entryMode: 'scratch'
    };
    sheetOpen = true;
  }

  async function create(): Promise<void> {
    if (!canCreate) return;
    creating = true;
    const mode = form.entryMode;
    try {
      const world = await invoke<World>('world_create', {
        title: form.title.trim(),
        premise: form.premise.trim(),
        genre: form.genre,
        tone: form.tone,
        entryMode: mode
      });
      sheetOpen = false;
      rememberWorld(world.id);
      toast(mode === 'import' ? '世界已备好，接下来读懂你的稿子' : `「${world.title}」起了第一根线头`);
      navigate(mode === 'import' ? `/import/${world.id}` : `/world/${world.id}`);
    } catch (error) {
      toast(`创建失败：${(error as Error).message}`, 'error');
    } finally {
      creating = false;
    }
  }
</script>

<div class="wrap page">
  <header class="shelf-head">
    <div class="brand-block">
      <h1 class="brand">织界</h1>
      <p class="brand-sub">给世界一根线头</p>
    </div>
    <button
      class="btn btn-ghost btn-icon"
      type="button"
      aria-label="设置"
      onclick={() => navigate('/settings')}
    >
      <Icon name="settings" size={19} />
    </button>
  </header>

  <div class="shelf-note">
    <p class="shelf-tagline">不是让 AI 写小说，是养一个会自己写小说的世界。</p>
    <p class="shelf-count">
      {#if loading}正在清点线轴{:else}架上 {fmtNum(worlds.length)} 座世界 · {fmtNum(totalChapters)} 章正在生长{/if}
    </p>
  </div>

  <button class="btn btn-primary btn-block new-world" type="button" onclick={openSheet}>
    <Icon name="plus" size={16} />
    新建世界
  </button>

  {#if loading}
    <div class="loading-line">线轴转动</div>
  {:else if worlds.length === 0}
    <Empty
      line="还没有世界。给它一个念头，它会长出自己的骨肉。"
      hint="一句话前提就够了，剩下的交给织机。"
    />
  {:else}
    <ul class="world-list">
      {#each worlds as world (world.id)}
        <li>
          <WorldCard {world} />
        </li>
      {/each}
    </ul>
  {/if}

  <div class="thread-knot shelf-foot">WORLDLOOM</div>
</div>

<Sheet
  open={sheetOpen}
  title="新建世界"
  subtitle="NEW WORLD"
  onclose={() => (sheetOpen = false)}
>
  {#snippet children()}
    <div class="field">
      <label for="world-title">世界名</label>
      <input
        id="world-title"
        class="input"
        bind:value={form.title}
        placeholder="比如：记忆之城"
        maxlength="40"
        autocomplete="off"
      />
    </div>

    <div class="field">
      <label for="world-premise">一句话前提</label>
      <textarea
        id="world-premise"
        class="textarea"
        bind:value={form.premise}
        rows="3"
        maxlength="160"
        placeholder="一座靠出售记忆维持运转的城市，主角买到了自己七岁那年的死讯。"
      ></textarea>
    </div>

    <div class="field-pair">
      <div class="field">
        <label for="world-genre">类型</label>
        <select id="world-genre" class="select" bind:value={form.genre}>
          {#each genres as genre (genre)}
            <option value={genre}>{genre}</option>
          {/each}
        </select>
      </div>
      <div class="field">
        <label for="world-tone">基调</label>
        <select id="world-tone" class="select" bind:value={form.tone}>
          {#each tones as tone (tone)}
            <option value={tone}>{tone}</option>
          {/each}
        </select>
      </div>
    </div>

    <div class="field">
      <span class="field-label">入口方式</span>
      <div class="entry-options" role="radiogroup" aria-label="入口方式">
        <button
          type="button"
          class="entry-option"
          class:chosen={form.entryMode === 'scratch'}
          role="radio"
          aria-checked={form.entryMode === 'scratch'}
          onclick={() => (form.entryMode = 'scratch')}
        >
          <span class="entry-title">从零孵化</span>
          <span class="entry-desc">只有一个念头，让 Architect 生成世界骨架，自治循环开始跑。</span>
        </button>
        <button
          type="button"
          class="entry-option"
          class:chosen={form.entryMode === 'import'}
          role="radio"
          aria-checked={form.entryMode === 'import'}
          onclick={() => (form.entryMode = 'import')}
        >
          <span class="entry-title">导入已有</span>
          <span class="entry-desc">已有几章到几十万字，逆向重建状态，从末章接着写。</span>
        </button>
      </div>
    </div>
  {/snippet}

  {#snippet footer()}
    <button class="btn" type="button" onclick={() => (sheetOpen = false)}>取消</button>
    <button class="btn btn-primary" type="button" disabled={!canCreate} onclick={create}>
      {creating ? '正在起线' : '创建世界'}
    </button>
  {/snippet}
</Sheet>

<style>
  .shelf-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
    padding: calc(20px + env(safe-area-inset-top)) 0 0;
  }

  .brand-block {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .shelf-note {
    padding: 12px 0 18px;
  }

  .shelf-tagline {
    font-size: 13.5px;
    line-height: 1.9;
    color: var(--ink-2);
    text-indent: 2em;
  }

  .shelf-count {
    margin-top: 8px;
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.12em;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .new-world {
    margin-bottom: 18px;
  }

  .world-list {
    display: flex;
    flex-direction: column;
    gap: 12px;
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .shelf-foot {
    margin-top: 34px;
  }

  .field-pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }

  .field-pair .field {
    margin-bottom: 16px;
  }

  .entry-options {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }

  .entry-option {
    display: flex;
    flex-direction: column;
    gap: 5px;
    align-items: flex-start;
    text-align: left;
    padding: 12px 12px 13px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: transparent;
    cursor: pointer;
    transition:
      border-color 0.18s var(--ease),
      background-color 0.18s var(--ease);
  }

  .entry-option:hover {
    border-color: var(--ink-3);
  }

  .entry-option.chosen {
    border-left: 2px solid var(--cinnabar);
    border-color: rgba(166, 61, 47, 0.4);
    background: var(--cinnabar-soft);
    padding-left: 11px;
  }

  .entry-title {
    font-family: var(--sans);
    font-size: 13px;
    letter-spacing: 0.08em;
    color: var(--ink);
  }

  .entry-desc {
    font-size: 11px;
    line-height: 1.7;
    color: var(--ink-3);
  }

  @media (max-width: 360px) {
    .entry-options {
      grid-template-columns: 1fr;
    }
  }
</style>
