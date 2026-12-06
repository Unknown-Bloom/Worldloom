<script lang="ts">
  import Icon from './Icon.svelte';
  import { nav, href } from '../router.svelte';
  import { session } from '../session.svelte';

  const fallbackWorld = 'w-memory';

  const tabs = $derived.by(() => {
    const worldId = session.lastWorldId ?? fallbackWorld;
    return [
      { key: 'shelf', label: '书架', icon: 'book', to: href('/'), match: ['shelf'] },
      {
        key: 'world',
        label: '世界',
        icon: 'globe',
        to: href(`/world/${worldId}`),
        match: ['world', 'reader', 'import']
      },
      {
        key: 'issues',
        label: '问题',
        icon: 'alert',
        to: href(`/issues/${worldId}`),
        match: ['issues']
      },
      {
        key: 'console',
        label: '控制台',
        icon: 'terminal',
        to: href(`/console/${worldId}`),
        match: ['console']
      }
    ];
  });

  const activeKey = $derived.by(() => {
    const name = nav.route.name;
    if (name === 'settings') return '';
    return tabs.find((t) => t.match.includes(name))?.key ?? '';
  });
</script>

<nav class="tabbar" aria-label="主导航">
  <div class="tabbar-inner">
    {#each tabs as tab (tab.key)}
      <a
        class="tab"
        href={tab.to}
        aria-current={activeKey === tab.key ? 'page' : undefined}
        aria-label={tab.label}
      >
        <Icon name={tab.icon} size={19} stroke={1.5} />
        <span>{tab.label}</span>
      </a>
    {/each}
  </div>
</nav>

<style>
  .tabbar {
    position: fixed;
    left: 0;
    right: 0;
    bottom: 0;
    z-index: 40;
    background: rgba(244, 239, 228, 0.94);
    backdrop-filter: blur(8px);
    -webkit-backdrop-filter: blur(8px);
    border-top: 1px solid var(--hairline);
    padding-bottom: env(safe-area-inset-bottom);
  }

  .tabbar-inner {
    max-width: var(--maxw);
    margin: 0 auto;
    display: grid;
    grid-template-columns: repeat(4, 1fr);
  }

  .tab {
    position: relative;
    height: 58px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 3px;
    color: var(--ink-3);
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.16em;
    text-decoration: none;
    -webkit-tap-highlight-color: transparent;
    transition: color 0.18s var(--ease);
  }

  .tab::before {
    content: '';
    position: absolute;
    top: 0;
    width: 22px;
    height: 2px;
    background: var(--cinnabar);
    opacity: 0;
    transition: opacity 0.18s var(--ease);
  }

  .tab[aria-current='page'] {
    color: var(--ink);
  }

  .tab[aria-current='page']::before {
    opacity: 1;
  }

  .tab:focus-visible {
    outline: 2px solid var(--indigo);
    outline-offset: -4px;
  }
</style>
