<script lang="ts">
  import type { World } from '../types';
  import { invoke, errorText } from '../bridge';
  import { toast } from '../toast.svelte';
  import Sheet from './Sheet.svelte';
  import Icon from './Icon.svelte';

  interface Props {
    open: boolean;
    onclose: () => void;
    onimported: (worlds: World[]) => void;
  }
  let { open, onclose, onimported }: Props = $props();

  let text = $state('');
  let fileName = $state('');
  let importing = $state(false);
  let error = $state('');

  function reset(): void {
    text = '';
    fileName = '';
    error = '';
  }

  async function onFile(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    try {
      text = await file.text();
      fileName = file.name;
      error = '';
    } catch (e) {
      error = `读不动这个文件：${errorText(e)}`;
    }
  }

  async function run(): Promise<void> {
    if (importing) return;
    error = '';
    if (!text.trim()) {
      error = '先选一个备份文件，或者把 JSON 粘进来';
      return;
    }
    let bundle: unknown;
    try {
      bundle = JSON.parse(text);
    } catch {
      error = '这不是合法的 JSON——请确认选的是织界导出的 .json 文件';
      return;
    }
    importing = true;
    try {
      const worlds = await invoke<World[]>('world_import', { bundle });
      toast(
        worlds.length === 1
          ? `「${worlds[0].title}」已放回书架`
          : `已导入 ${worlds.length} 座世界`
      );
      reset();
      onimported(worlds);
      onclose();
    } catch (e) {
      error = errorText(e);
    } finally {
      importing = false;
    }
  }

  function close(): void {
    if (importing) return;
    reset();
    onclose();
  }
</script>

<Sheet {open} title="导入世界" subtitle="IMPORT" onclose={close}>
  {#snippet children()}
    <p class="import-note">
      选择织界导出的 <code>.json</code> 备份。导入会新建世界，不会覆盖书架上的同名世界。
    </p>

    <div class="import-actions">
      <label class="pick-btn">
        <input
          class="file-input"
          type="file"
          accept=".json,application/json"
          onchange={onFile}
          aria-label="选择世界备份文件"
        />
        <Icon name="upload" size={15} />
        选择备份文件
      </label>
      {#if fileName}
        <span class="file-name">{fileName}</span>
      {/if}
    </div>

    <div class="field">
      <label for="import-json">或者粘贴备份 JSON</label>
      <textarea
        id="import-json"
        class="import-json"
        rows="8"
        spellcheck="false"
        bind:value={text}
        placeholder={'{\n  "format": "worldloom.backup",\n  "version": 1,\n  …\n}'}
      ></textarea>
    </div>

    {#if error}
      <p class="import-error" role="alert">{error}</p>
    {/if}
  {/snippet}

  {#snippet footer()}
    <button class="btn" type="button" disabled={importing} onclick={close}>取消</button>
    <button class="btn btn-primary" type="button" disabled={importing || !text.trim()} onclick={run}>
      {importing ? '正在导入' : '导入世界'}
    </button>
  {/snippet}
</Sheet>

<style>
  .import-note {
    margin: 0 0 12px;
    font-size: 12px;
    line-height: 1.85;
    color: var(--ink-2);
  }

  .import-note code {
    font-family: var(--mono);
    font-size: 10.5px;
    color: var(--ink);
  }

  .import-actions {
    display: flex;
    align-items: center;
    gap: 9px;
    flex-wrap: wrap;
    margin-bottom: 14px;
  }

  .pick-btn {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 8px 12px;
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

  .file-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: var(--mono);
    font-size: 10.5px;
    color: var(--moss);
  }

  .import-json {
    width: 100%;
    box-sizing: border-box;
    padding: 10px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: var(--paper-card);
    color: var(--ink);
    font-family: var(--mono);
    font-size: 10px;
    line-height: 1.65;
    resize: vertical;
  }

  .import-json:focus {
    outline: none;
    border-color: rgba(166, 61, 47, 0.5);
  }

  .import-error {
    margin: 10px 0 0;
    padding: 8px 10px;
    border-left: 2px solid var(--cinnabar);
    background: var(--cinnabar-soft);
    font-size: 11.5px;
    line-height: 1.7;
    color: var(--cinnabar);
    word-break: break-word;
  }
</style>
