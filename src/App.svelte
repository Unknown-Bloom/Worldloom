<script lang="ts">
  import { nav } from './lib/router.svelte';
  import TabBar from './lib/components/TabBar.svelte';
  import ToastHost from './lib/components/ToastHost.svelte';
  import Shelf from './routes/Shelf.svelte';
  import Import from './routes/Import.svelte';
  import World from './routes/World.svelte';
  import Reader from './routes/Reader.svelte';
  import Issues from './routes/Issues.svelte';
  import Console from './routes/Console.svelte';
  import Settings from './routes/Settings.svelte';

  const route = $derived(nav.route);
  const showTabs = $derived(route.name !== 'reader');
</script>

<main class="app-shell">
  {#if route.name === 'shelf'}
    <Shelf />
  {:else if route.name === 'import' && route.id}
    <Import worldId={route.id} />
  {:else if route.name === 'world' && route.id}
    <World worldId={route.id} />
  {:else if route.name === 'reader' && route.id}
    <Reader worldId={route.id} idx={route.idx ?? 1} />
  {:else if route.name === 'issues' && route.id}
    <Issues worldId={route.id} />
  {:else if route.name === 'console' && route.id}
    <Console worldId={route.id} />
  {:else if route.name === 'settings'}
    <Settings />
  {:else}
    <Shelf />
  {/if}
</main>

{#if showTabs}
  <TabBar />
{/if}
<ToastHost />
