<script lang="ts">
  import Sheet from './Sheet.svelte';
  import Icon from './Icon.svelte';
  import { toast } from '../toast.svelte';

  interface Props {
    open: boolean;
    title: string;
    filename: string;
    json: string;
    onclose: () => void;
  }
  let { open, title, filename, json, onclose }: Props = $props();

  const PREVIEW_CHARS = 6000;
  const preview = $derived(
    json.length > PREVIEW_CHARS
      ? `${json.slice(0, PREVIEW_CHARS)}\n\n…（预览只显示开头，复制与下载都是完整内容）`
      : json
  );
  const sizeLabel = $derived(formatSize(json));

  function formatSize(text: string): string {
    const bytes = new TextEncoder().encode(text).length;
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / 1024 / 1024).toFixed(2)} MB`;
  }

  async function copy(): Promise<void> {
    try {
      await navigator.clipboard.writeText(json);
      toast('备份 JSON 已复制到剪贴板');
      return;
    } catch {
      /* WebView 可能没给剪贴板权限，退回 execCommand */
    }
    const area = document.createElement('textarea');
    area.value = json;
    area.style.position = 'fixed';
    area.style.opacity = '0';
    document.body.appendChild(area);
    area.select();
    let ok = false;
    try {
      ok = document.execCommand('copy');
    } catch {
      ok = false;
    }
    area.remove();
    toast(ok ? '备份 JSON 已复制到剪贴板' : '复制失败，请手动全选', ok ? 'ink' : 'error');
  }

  function download(): void {
    const blob = new Blob([json], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = filename;
    document.body.appendChild(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 2000);
    toast('已生成下载文件；若被拦截，请用「复制 JSON」');
  }
</script>

<Sheet {open} {title} subtitle="EXPORT" {onclose}>
  {#snippet children()}
    <p class="backup-note">
      这份文件包含世界、章节、实体、事实、伏笔、问题清单、对话与运行记录。
      导入时会新建一座世界，不会覆盖现有数据。
    </p>
    <div class="backup-meta">
      <span class="backup-file">{filename}</span>
      <span class="backup-size">{sizeLabel}</span>
    </div>
    <textarea class="backup-json" readonly rows="10" value={preview}></textarea>
  {/snippet}

  {#snippet footer()}
    <button class="btn" type="button" onclick={onclose}>关闭</button>
    <button class="btn" type="button" onclick={copy}>复制 JSON</button>
    <button class="btn btn-primary" type="button" onclick={download}>
      <Icon name="download" size={14} />
      下载文件
    </button>
  {/snippet}
</Sheet>

<style>
  .backup-note {
    margin: 0 0 12px;
    font-size: 12px;
    line-height: 1.85;
    color: var(--ink-2);
  }

  .backup-meta {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 8px;
    font-family: var(--mono);
    font-size: 10.5px;
    color: var(--ink-3);
  }

  .backup-file {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .backup-size {
    flex: none;
    font-variant-numeric: tabular-nums;
  }

  .backup-json {
    width: 100%;
    box-sizing: border-box;
    padding: 10px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: rgba(27, 26, 23, 0.03);
    color: var(--ink-2);
    font-family: var(--mono);
    font-size: 10px;
    line-height: 1.65;
    resize: vertical;
  }
</style>
