<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';
  import { navigate } from '../router.svelte';

  interface Props {
    title?: string;
    back?: string;
    eyebrow?: string;
    children?: Snippet;
  }
  let { title = '', back = '', eyebrow = '', children }: Props = $props();
</script>

<header class="topbar">
  <div class="topbar-side">
    {#if back}
      <button
        class="btn btn-ghost btn-icon"
        type="button"
        aria-label="返回"
        onclick={() => navigate(back)}
      >
        <Icon name="back" size={20} />
      </button>
    {/if}
  </div>

  <div class="topbar-main">
    {#if eyebrow}<span class="eyebrow">{eyebrow}</span>{/if}
    {#if title}<h1 class="topbar-title">{title}</h1>{/if}
  </div>

  <div class="topbar-actions">
    {@render children?.()}
  </div>
</header>

<style>
  .topbar {
    display: grid;
    grid-template-columns: 40px minmax(0, 1fr) auto;
    align-items: center;
    gap: 8px;
    min-height: 52px;
    padding: 6px 0;
  }

  .topbar-side {
    display: flex;
    align-items: center;
    min-width: 40px;
  }

  .topbar-main {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 2px 0;
  }

  .topbar-title {
    font-size: 17px;
    letter-spacing: 0.06em;
    line-height: 1.35;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .topbar-actions {
    display: flex;
    align-items: center;
    gap: 2px;
  }
</style>
