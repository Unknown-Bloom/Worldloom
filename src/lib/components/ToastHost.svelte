<script lang="ts">
  import { toastState } from '../toast.svelte';
</script>

{#if toastState.items.length > 0}
  <div class="toast-host" role="status" aria-live="polite">
    {#each toastState.items as item (item.id)}
      <div class="toast {item.tone === 'error' ? 'toast--error' : ''}">{item.text}</div>
    {/each}
  </div>
{/if}
