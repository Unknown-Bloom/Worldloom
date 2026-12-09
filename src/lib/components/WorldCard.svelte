<script lang="ts">
  import type { World } from '../types';
  import { href } from '../router.svelte';
  import { relTime } from '../labels';
  import Badge from './Badge.svelte';
  import Icon from './Icon.svelte';

  interface Props {
    world: World;
    /** 长按（约 550ms）回调；用于打开删除确认。 */
    onlongpress?: (world: World) => void;
  }
  let { world, onlongpress }: Props = $props();

  const entryLabel = $derived(world.entryMode === 'import' ? '导入续写' : '从零孵化');
  const tags = $derived((world.tags ?? []).filter((tag) => tag !== world.genre).slice(0, 3));

  let timer: ReturnType<typeof setTimeout> | null = null;
  let longPressed = false;
  let origin = { x: 0, y: 0 };

  function clearTimer(): void {
    if (timer) clearTimeout(timer);
    timer = null;
  }

  function ondown(event: PointerEvent): void {
    if (event.pointerType === 'mouse' && event.button !== 0) return;
    longPressed = false;
    origin = { x: event.clientX, y: event.clientY };
    clearTimer();
    timer = setTimeout(() => {
      timer = null;
      longPressed = true;
      if (typeof navigator !== 'undefined' && 'vibrate' in navigator) navigator.vibrate?.(12);
      onlongpress?.(world);
    }, 550);
  }

  function onmove(event: PointerEvent): void {
    if (!timer) return;
    if (Math.abs(event.clientX - origin.x) > 10 || Math.abs(event.clientY - origin.y) > 10) {
      clearTimer();
    }
  }

  function onclick(event: MouseEvent): void {
    if (!longPressed) return;
    event.preventDefault();
    event.stopPropagation();
    longPressed = false;
  }
</script>

<a
  class="card card--link world"
  href={href(`/world/${world.id}`)}
  aria-label={`进入世界：${world.title}；长按可删除`}
  onpointerdown={ondown}
  onpointermove={onmove}
  onpointerup={clearTimer}
  onpointercancel={clearTimer}
  onpointerleave={clearTimer}
  onclick={onclick}
  oncontextmenu={(event) => event.preventDefault()}
>
  <div class="world-head">
    <div class="world-titles">
      <div class="world-meta">
        <Badge label={entryLabel} tone={world.entryMode} />
        <span class="world-genre">{world.genre || '未分类'}</span>
        {#if tags.length > 0}
          <span class="world-tags">
            {#each tags as tag (tag)}<span class="world-tag">{tag}</span>{/each}
          </span>
        {/if}
      </div>
      <h2 class="world-title">{world.title}</h2>
    </div>
    <Icon name="chevron" size={18} />
  </div>

  <p class="world-premise clamp-2">{world.premise || '尚未写下前提，世界还只是一粒种子。'}</p>

  <div class="world-foot">
    <span class="world-nums">
      <span>{world.chapterCount} 章</span>
      <i aria-hidden="true"></i>
      <span>{world.entityCount} 实体</span>
      <i aria-hidden="true"></i>
      <span class:urgent={world.openIssueCount > 0}>{world.openIssueCount} 未决</span>
    </span>
    <span class="world-time">{relTime(world.updatedAt)}</span>
  </div>
</a>

<style>
  .world {
    display: block;
    padding: 16px 16px 14px;
    color: var(--ink);
    text-decoration: none;
    user-select: none;
    -webkit-user-select: none;
    -webkit-touch-callout: none;
  }

  .world-head {
    display: flex;
    align-items: flex-start;
    gap: 10px;
  }

  .world-titles {
    flex: 1;
    min-width: 0;
  }

  .world-meta {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 8px;
    margin-bottom: 6px;
  }

  .world-tags {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px;
  }

  .world-tag {
    padding: 1px 6px;
    border: 1px solid var(--hairline);
    border-radius: 2px;
    font-family: var(--sans);
    font-size: 9.5px;
    letter-spacing: 0.04em;
    color: var(--ink-2);
    background: rgba(27, 26, 23, 0.025);
  }

  .world-genre {
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.1em;
    color: var(--ink-3);
  }

  .world-title {
    font-size: 20px;
    letter-spacing: 0.08em;
    line-height: 1.35;
  }

  .world-head :global(svg) {
    margin-top: 22px;
    color: var(--ink-3);
    flex: none;
  }

  .world-premise {
    margin: 9px 0 13px;
    font-size: 13.5px;
    line-height: 1.85;
    color: var(--ink-2);
  }

  .world-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding-top: 10px;
    border-top: 1px solid var(--hairline);
    font-family: var(--sans);
    font-size: 11px;
    letter-spacing: 0.04em;
    color: var(--ink-3);
  }

  .world-nums {
    display: flex;
    align-items: center;
    gap: 7px;
    font-variant-numeric: tabular-nums;
  }

  .world-nums i {
    width: 2px;
    height: 2px;
    border-radius: 50%;
    background: var(--ink-3);
    opacity: 0.6;
  }

  .world-nums .urgent {
    color: var(--cinnabar);
  }

  .world-time {
    white-space: nowrap;
  }
</style>
