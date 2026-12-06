<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';

  interface Props {
    open: boolean;
    title?: string;
    subtitle?: string;
    onclose?: () => void;
    children?: Snippet;
    footer?: Snippet;
  }
  let { open, title = '', subtitle = '', onclose = () => {}, children, footer }: Props = $props();

  let panel = $state<HTMLDivElement | null>(null);

  $effect(() => {
    if (!open) return;
    const previous = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    const t = setTimeout(() => panel?.focus(), 40);
    return () => {
      document.body.style.overflow = previous;
      clearTimeout(t);
    };
  });

  function onkeydown(event: KeyboardEvent): void {
    if (event.key === 'Escape') {
      event.stopPropagation();
      onclose();
    }
  }
</script>

{#if open}
  <div class="overlay" role="presentation" onclick={onclose}></div>
  <div
    class="sheet"
    role="dialog"
    aria-modal="true"
    aria-label={title || '面板'}
    tabindex="-1"
    bind:this={panel}
    onkeydown={onkeydown}
  >
    <div class="sheet-handle" aria-hidden="true"></div>
    <div class="sheet-head">
      <div class="sheet-heading">
        {#if subtitle}<span class="eyebrow">{subtitle}</span>{/if}
        <h2 class="sheet-title">{title}</h2>
      </div>
      <button class="btn btn-ghost btn-icon" type="button" aria-label="关闭" onclick={onclose}>
        <Icon name="close" size={18} />
      </button>
    </div>
    <div class="sheet-body">
      {@render children?.()}
    </div>
    {#if footer}
      <div class="sheet-footer">
        {@render footer()}
      </div>
    {/if}
  </div>
{/if}

<style>
  .sheet-heading {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .sheet-title {
    font-size: 19px;
    letter-spacing: 0.05em;
    line-height: 1.4;
  }

  .sheet-footer {
    flex: none;
    display: flex;
    gap: 10px;
    padding: 12px 20px calc(16px + env(safe-area-inset-bottom));
    border-top: 1px solid var(--hairline);
    background: var(--paper);
  }

  .sheet-footer :global(.btn) {
    flex: 1;
  }
</style>
