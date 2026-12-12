<script lang="ts">
  import { onMount } from 'svelte';
  import type { EntryMode, World } from '../lib/types';
  import { invoke, errorText } from '../lib/bridge';
  import { navigate } from '../lib/router.svelte';
  import { rememberWorld, forgetWorld } from '../lib/session.svelte';
  import { toast } from '../lib/toast.svelte';
  import { fmtNum } from '../lib/labels';
  import {
    filesToPayload,
    isAndroidApp,
    parseTags,
    pickAndroidFolder,
    stashPendingImport,
    type PendingFile
  } from '../lib/pending';
  import Icon from '../lib/components/Icon.svelte';
  import Sheet from '../lib/components/Sheet.svelte';
  import WorldCard from '../lib/components/WorldCard.svelte';
  import Empty from '../lib/components/Empty.svelte';
  import ImportWorldSheet from '../lib/components/ImportWorldSheet.svelte';

  let worlds = $state<World[]>([]);
  let loading = $state(true);
  let sheetOpen = $state(false);
  let importOpen = $state(false);
  let creating = $state(false);
  let readingFiles = $state(false);
  let pendingFiles = $state<PendingFile[]>([]);
  let deleteTarget = $state<World | null>(null);
  let deleting = $state(false);
  const androidApp = isAndroidApp();

  const genres = [
    '科幻',
    '硬科幻',
    '赛博朋克',
    '悬疑',
    '奇幻',
    '黑暗奇幻',
    '都市异闻',
    '武侠',
    '历史',
    '言情',
    'BL',
    '群像',
    '末世',
    '其他'
  ];
  const tones = ['冷峻克制', '低饱和 · 潮湿', '明亮轻快', '荒诞', '史诗厚重'];

  let form = $state({
    title: '',
    premise: '',
    genre: '',
    tags: '',
    tone: '',
    hint: '',
    entryMode: 'scratch' as EntryMode
  });

  const canCreate = $derived(
    !creating &&
      !readingFiles &&
      (form.title.trim().length > 0 ||
        (form.entryMode === 'import' && pendingFiles.length > 0))
  );
  const totalChapters = $derived(worlds.reduce((sum, w) => sum + w.chapterCount, 0));
  const tagPreview = $derived(parseTags(form.tags));

  onMount(() => {
    void load();
  });

  async function load(): Promise<void> {
    loading = true;
    try {
      worlds = await invoke<World[]>('world_list');
    } catch (error) {
      toast(`书架没能展开：${errorText(error)}`, 'error');
    } finally {
      loading = false;
    }
  }

  function openSheet(): void {
    form = {
      title: '',
      premise: '',
      genre: '',
      tags: '',
      tone: '',
      hint: '',
      entryMode: 'scratch'
    };
    pendingFiles = [];
    sheetOpen = true;
  }

  async function usePayload(payload: PendingFile[]): Promise<void> {
    pendingFiles = payload;
    if (payload.length === 0) {
      toast('这些文件都不是 txt / md / docx / epub', 'error');
    } else {
      toast(`已读入 ${payload.length} 个文件，创建后由 Agent 规划`);
    }
  }

  async function readFiles(list: FileList | null): Promise<void> {
    if (!list || list.length === 0) return;
    readingFiles = true;
    try {
      await usePayload(await filesToPayload(list));
    } catch (error) {
      toast(`读不动文件：${errorText(error)}`, 'error');
    } finally {
      readingFiles = false;
    }
  }

  /** Android 走系统目录选择器（SAF），WebView 不支持 webkitdirectory。 */
  async function chooseAndroidFolder(): Promise<void> {
    if (readingFiles) return;
    readingFiles = true;
    try {
      const payload = await pickAndroidFolder();
      if (payload) await usePayload(payload);
    } catch (error) {
      toast(`读取文件夹失败：${errorText(error)}`, 'error');
    } finally {
      readingFiles = false;
    }
  }

  function onFolder(event: Event): void {
    const input = event.currentTarget as HTMLInputElement;
    void readFiles(input.files);
    input.value = '';
  }

  function onFiles(event: Event): void {
    const input = event.currentTarget as HTMLInputElement;
    void readFiles(input.files);
    input.value = '';
  }

  async function create(): Promise<void> {
    if (!canCreate) return;
    creating = true;
    const mode = form.entryMode;
    try {
      const files = mode === 'import' ? pendingFiles : [];
      // 导入时留空书名也合法：先落一个占位名，Agent 读完稿子会改成它总结的书名。
      const title = form.title.trim() || (files.length > 0 ? '未命名世界' : '');
      if (!title) {
        toast('给世界起个名字，或者先选一摞稿子', 'error');
        return;
      }
      const world = await invoke<World>('world_create', {
        title,
        premise: form.premise.trim(),
        genre: form.genre.trim(),
        tags: parseTags(form.tags),
        tone: form.tone.trim(),
        entryMode: mode
      });
      if (mode === 'import' && files.length > 0) {
        stashPendingImport(world.id, files, form.hint.trim());
      }
      sheetOpen = false;
      pendingFiles = [];
      rememberWorld(world.id);
      toast(
        mode === 'import'
          ? files.length > 0
            ? '世界已备好，Agent 正在读你的稿子'
            : '世界已备好，接下来读懂你的稿子'
          : `「${world.title}」起了第一根线头`
      );
      navigate(mode === 'import' ? `/import/${world.id}` : `/world/${world.id}`);
    } catch (error) {
      toast(`创建失败：${errorText(error)}`, 'error');
    } finally {
      creating = false;
    }
  }

  function askDelete(world: World): void {
    deleteTarget = world;
  }

  function onImported(imported: World[]): void {
    void load();
    if (imported.length === 1) {
      rememberWorld(imported[0].id);
      navigate(`/world/${imported[0].id}`);
    }
  }

  async function confirmDelete(): Promise<void> {
    if (!deleteTarget || deleting) return;
    const target = deleteTarget;
    deleting = true;
    try {
      await invoke('world_delete', { id: target.id });
      worlds = worlds.filter((world) => world.id !== target.id);
      forgetWorld(target.id);
      deleteTarget = null;
      toast(`「${target.title}」已从书架撤下，稿子也一并清掉了`);
    } catch (error) {
      toast(`删除失败：${errorText(error)}`, 'error');
    } finally {
      deleting = false;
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

  <div class="shelf-actions">
    <button class="btn btn-primary" type="button" onclick={openSheet}>
      <Icon name="plus" size={16} />
      新建世界
    </button>
    <button class="btn btn-ghost" type="button" onclick={() => (importOpen = true)}>
      <Icon name="upload" size={16} />
      导入世界
    </button>
  </div>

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
          <WorldCard {world} onlongpress={askDelete} />
        </li>
      {/each}
    </ul>
    <p class="longpress-hint">长按世界卡片，或点卡片右上角的删除图标</p>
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
        placeholder={form.entryMode === 'import'
          ? '可留空，让 Agent 从稿子里取名'
          : '比如：记忆之城'}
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
        placeholder="可留空；导入时会由 Agent 从正文里总结。"
      ></textarea>
    </div>

    <div class="field-pair">
      <div class="field">
        <label for="world-genre">主类型</label>
        <input
          id="world-genre"
          class="input"
          bind:value={form.genre}
          list="genre-suggestions"
          placeholder="硬科幻"
          maxlength="16"
          autocomplete="off"
        />
        <datalist id="genre-suggestions">
          {#each genres as genre (genre)}
            <option value={genre}></option>
          {/each}
        </datalist>
      </div>
      <div class="field">
        <label for="world-tone">基调</label>
        <input
          id="world-tone"
          class="input"
          bind:value={form.tone}
          list="tone-suggestions"
          placeholder="冷峻克制"
          maxlength="16"
          autocomplete="off"
        />
        <datalist id="tone-suggestions">
          {#each tones as tone (tone)}
            <option value={tone}></option>
          {/each}
        </datalist>
      </div>
    </div>

    <div class="field">
      <label for="world-tags">标签（可多选）</label>
      <input
        id="world-tags"
        class="input"
        bind:value={form.tags}
        placeholder="硬科幻 + BL + 群像（用 + / 、 / 空格分隔）"
        maxlength="80"
        autocomplete="off"
      />
      {#if tagPreview.length > 0}
        <span class="tag-preview">
          {#each tagPreview as tag (tag)}<span class="tag-chip">{tag}</span>{/each}
        </span>
      {:else}
        <span class="hint">类型不必只选一个；留空则导入时由 Agent 总结。</span>
      {/if}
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
          <span class="entry-desc">文件夹也行：设定集、正文、编辑区草稿交给 Agent 自己分。</span>
        </button>
      </div>
    </div>

    {#if form.entryMode === 'import'}
      <div class="import-pick">
        <div class="import-actions">
          {#if androidApp}
            <button
              class="pick-btn"
              type="button"
              disabled={readingFiles}
              onclick={chooseAndroidFolder}
            >
              <Icon name="folder" size={15} />
              {readingFiles ? '正在读取文件夹…' : '选择小说文件夹'}
            </button>
          {:else}
            <label class="pick-btn">
              <input
                class="file-input"
                type="file"
                multiple
                webkitdirectory
                onchange={onFolder}
                aria-label="选择小说文件夹"
              />
              <Icon name="folder" size={15} />
              选择小说文件夹
            </label>
          {/if}
          <label class="pick-btn">
            <input
              class="file-input"
              type="file"
              multiple
              accept=".txt,.md,.markdown,.docx,.epub"
              onchange={onFiles}
              aria-label="选择多个稿子文件"
            />
            <Icon name="upload" size={15} />
            选择多个文件
          </label>
        </div>

        {#if readingFiles}
          <p class="pick-state">正在读入文件…</p>
        {:else if pendingFiles.length > 0}
          <div class="pick-summary">
            <span class="pick-count">{pendingFiles.length} 个文件</span>
            <span class="pick-names">
              {pendingFiles
                .slice(0, 3)
                .map((file) => file.relativePath)
                .join('、')}{pendingFiles.length > 3 ? '…' : ''}
            </span>
            <button
              class="btn btn-ghost btn-sm"
              type="button"
              onclick={() => (pendingFiles = [])}
            >
              清空
            </button>
          </div>
          <input
            class="input hint-input"
            bind:value={form.hint}
            placeholder="补充一句：这是本什么书？（可留空）"
            maxlength="120"
            autocomplete="off"
          />
          <p class="hint">创建后进入导入页：Agent 会先分文件、取书名、总结标签，再由你确认。</p>
        {:else}
          <p class="hint">还没有选稿子。也可以先建空世界，稍后在世界页「增量导入」。</p>
        {/if}
      </div>
    {/if}
  {/snippet}

  {#snippet footer()}
    <button class="btn" type="button" onclick={() => (sheetOpen = false)}>取消</button>
    <button class="btn btn-primary" type="button" disabled={!canCreate} onclick={create}>
      {creating ? '正在起线' : form.entryMode === 'import' && pendingFiles.length > 0 ? '创建并交给 Agent' : '创建世界'}
    </button>
  {/snippet}
</Sheet>

<Sheet
  open={!!deleteTarget}
  title="删除世界"
  subtitle="DELETE"
  onclose={() => (deleteTarget = null)}
>
  {#snippet children()}
    {#if deleteTarget}
      <p class="delete-lead">
        要把「{deleteTarget.title}」从书架上撤下吗？
      </p>
      <p class="delete-warn">
        这座世界的章节、实体、事实、伏笔与运行记录会一并删除，无法撤销。
      </p>
    {/if}
  {/snippet}

  {#snippet footer()}
    <button class="btn" type="button" onclick={() => (deleteTarget = null)}>再想想</button>
    <button class="btn btn-danger" type="button" disabled={deleting} onclick={confirmDelete}>
      {deleting ? '正在撤下' : '删除世界'}
    </button>
  {/snippet}
</Sheet>

<ImportWorldSheet
  open={importOpen}
  onclose={() => (importOpen = false)}
  onimported={onImported}
/>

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

  .shelf-actions {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 8px;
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

  .longpress-hint {
    margin-top: 12px;
    text-align: center;
    font-family: var(--sans);
    font-size: 10px;
    letter-spacing: 0.08em;
    color: var(--ink-3);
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

  .tag-preview {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    margin-top: 7px;
  }

  .tag-chip {
    padding: 2px 8px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.04em;
    color: var(--ink-2);
    background: var(--paper-card);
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

  .import-pick {
    display: flex;
    flex-direction: column;
    gap: 9px;
    padding: 12px;
    border: 1px dashed var(--hairline-strong);
    border-radius: var(--radius);
    background: rgba(251, 248, 240, 0.5);
  }

  .import-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .pick-btn {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 7px 11px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: var(--paper-card);
    font-family: var(--sans);
    font-size: 11.5px;
    letter-spacing: 0.04em;
    color: var(--ink-2);
    cursor: pointer;
    overflow: hidden;
  }

  .pick-btn:hover {
    border-color: var(--ink-3);
    color: var(--ink);
  }

  .file-input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: pointer;
  }

  .pick-state {
    font-family: var(--sans);
    font-size: 11px;
    color: var(--ink-3);
  }

  .pick-summary {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    padding: 8px 10px;
    background: var(--paper-card);
    border: 1px solid var(--hairline);
    border-left: 2px solid var(--moss);
    border-radius: 2px;
  }

  .pick-count {
    font-family: var(--sans);
    font-size: 11px;
    color: var(--moss);
    white-space: nowrap;
  }

  .pick-names {
    flex: 1;
    min-width: 0;
    font-size: 11px;
    color: var(--ink-3);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .hint-input {
    font-size: 12px;
    min-height: 36px;
  }

  .delete-lead {
    font-size: 15px;
    line-height: 1.9;
    color: var(--ink);
  }

  .delete-warn {
    margin-top: 8px;
    font-size: 12px;
    line-height: 1.8;
    color: var(--cinnabar);
  }

  @media (max-width: 360px) {
    .entry-options {
      grid-template-columns: 1fr;
    }
  }
</style>
