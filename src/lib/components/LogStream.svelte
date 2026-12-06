<script lang="ts">
  import type { LogLine } from '../types';
  import { agentName } from '../labels';

  interface Props {
    logs: LogLine[];
    maxHeight?: number;
  }
  let { logs, maxHeight = 268 }: Props = $props();

  let box = $state<HTMLDivElement | null>(null);

  $effect(() => {
    void logs.length;
    const node = box;
    if (!node) return;
    const raf = requestAnimationFrame(() => {
      node.scrollTop = node.scrollHeight;
    });
    return () => cancelAnimationFrame(raf);
  });

  function clock(iso: string): string {
    // 后端日志直接给 "HH:MM:SS"，别拿它去 new Date 赌浏览器的宽容解析。
    if (/^\d{2}:\d{2}:\d{2}$/.test(iso)) return iso;
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return '--:--:--';
    return d.toLocaleTimeString('zh-CN', { hour12: false });
  }
</script>

<div class="logbox" style={`max-height:${maxHeight}px`} bind:this={box} role="log" aria-label="运行日志">
  {#if logs.length === 0}
    <p class="log-empty">还没有一丝动静。按下「开始」，让世界跑起来。</p>
  {:else}
    {#each logs as line, index (index)}
      <div class="log">
        <span class="t">{clock(line.ts)}</span>
        <span class="a">{agentName(line.agent)}</span>
        <span class="act" title={line.action}>{line.action}</span>
        <span class="n mono">{line.tokens}t · {line.ms}ms</span>
      </div>
    {/each}
  {/if}
</div>

<style>
  .logbox {
    overflow-y: auto;
    overflow-x: hidden;
    overscroll-behavior: contain;
    background: #1b1a17;
    border: 1px solid #1b1a17;
    border-radius: var(--radius);
    padding: 10px 12px;
    scrollbar-width: thin;
    scrollbar-color: rgba(244, 239, 228, 0.25) transparent;
  }

  .logbox::-webkit-scrollbar {
    width: 3px;
  }

  .logbox::-webkit-scrollbar-thumb {
    background: rgba(244, 239, 228, 0.22);
  }

  .log {
    display: grid;
    grid-template-columns: 52px 74px minmax(0, 1fr) 54px;
    gap: 8px;
    align-items: baseline;
    padding: 3px 0;
    font-family: var(--mono);
    font-size: 10px;
    line-height: 1.65;
    color: rgba(244, 239, 228, 0.82);
  }

  .t {
    color: rgba(244, 239, 228, 0.4);
    font-variant-numeric: tabular-nums;
  }

  .a {
    color: #a9b493;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .act {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .n {
    color: rgba(244, 239, 228, 0.38);
    font-size: 9px;
    white-space: nowrap;
    overflow: hidden;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .log-empty {
    padding: 22px 4px;
    font-family: var(--sans);
    font-size: 11.5px;
    line-height: 1.8;
    color: rgba(244, 239, 228, 0.45);
    text-align: center;
  }

  @media (max-width: 360px) {
    .log {
      grid-template-columns: 46px 64px minmax(0, 1fr);
    }

    .n {
      display: none;
    }
  }
</style>
