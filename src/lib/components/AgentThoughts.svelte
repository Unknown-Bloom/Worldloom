<script lang="ts">
  import type { ThoughtPayload } from '../types';

  interface Props {
    lines: ThoughtPayload[];
    active?: boolean;
    empty?: string;
    maxHeight?: number;
    title?: string;
    /** 是否显示按 Agent 过滤的胶囊；Agent 多于一个时才出现。 */
    filterable?: boolean;
  }

  let {
    lines,
    active = false,
    empty = 'Agent 还没有发出任何动静。',
    maxHeight = 300,
    title = 'Agent 工作记录',
    filterable = false
  }: Props = $props();

  let box = $state<HTMLDivElement | null>(null);
  /** 用户往上翻时暂停自动跟随，免得新思考把正在看的内容顶走。 */
  let stick = $state(true);
  let selected = $state('');

  const agents = $derived.by(() => {
    const counts = new Map<string, number>();
    for (const line of lines) {
      counts.set(line.agent, (counts.get(line.agent) ?? 0) + 1);
    }
    return [...counts.entries()].map(([name, count]) => ({ name, count }));
  });
  const shown = $derived(selected ? lines.filter((line) => line.agent === selected) : lines);

  $effect(() => {
    if (selected && !lines.some((line) => line.agent === selected)) {
      selected = '';
    }
  });

  $effect(() => {
    void shown.length;
    void shown[shown.length - 1]?.detail.length;
    const node = box;
    if (!node || !stick) return;
    const raf = requestAnimationFrame(() => {
      node.scrollTop = node.scrollHeight;
    });
    return () => cancelAnimationFrame(raf);
  });

  function onScroll(): void {
    const node = box;
    if (!node) return;
    stick = node.scrollHeight - node.scrollTop - node.clientHeight < 28;
  }

  function toBottom(): void {
    stick = true;
    const node = box;
    if (node) node.scrollTop = node.scrollHeight;
  }

  const kinds: Record<string, string> = {
    thinking: '请求模型',
    reasoning: '推理',
    reasoning_delta: '思考中',
    cache: '缓存',
    thought: '思考',
    action: '动作',
    observation: '观察',
    heartbeat: '心跳',
    notice: '提示',
    done: '完成',
    error: '失败'
  };

  function kindLabel(kind: string): string {
    return kinds[kind] ?? kind;
  }

  function longDetail(text: string): boolean {
    return text.length > 180 || text.includes('\n');
  }
</script>

<div class="thoughts">
  <div class="thought-head">
    <span class="thought-title">{title}</span>
    {#if active}<span class="live"><i aria-hidden="true"></i>进行中</span>{/if}
    {#if !stick}
      <button class="follow" type="button" onclick={toBottom}>回到底部</button>
    {/if}
    <span class="thought-count">{shown.length} 条</span>
  </div>
  {#if filterable && agents.length > 1}
    <div class="agent-filter" role="group" aria-label="按 Agent 过滤">
      <button
        type="button"
        class="chip"
        aria-pressed={!selected}
        onclick={() => (selected = '')}
      >
        全部<span>{lines.length}</span>
      </button>
      {#each agents as agent (agent.name)}
        <button
          type="button"
          class="chip"
          aria-pressed={selected === agent.name}
          onclick={() => (selected = agent.name)}
        >
          {agent.name}<span>{agent.count}</span>
        </button>
      {/each}
    </div>
  {/if}
  <div
    class="box"
    style={`max-height:${maxHeight}px`}
    bind:this={box}
    onscroll={onScroll}
    role="log"
    aria-live="polite"
  >
    {#if shown.length === 0}
      <p class="empty">{empty}</p>
    {:else}
      {#each shown as line, index (index)}
        <div class="row" class:error={line.kind === 'error'}>
          <span class="t">{line.ts}</span>
          <div class="main">
            <div class="meta">
              <span class="agent">{line.agent}</span>
              <span class="kind" class:heartbeat={line.kind === 'heartbeat'} class:error={line.kind === 'error'}>
                {kindLabel(line.kind)}
              </span>
              {#if line.step && line.step > 0}<span class="step">#{line.step}</span>{/if}
              <span class="title">{line.title}</span>
            </div>
            {#if line.detail}
              {#if longDetail(line.detail)}
                <details class="detail-box">
                  <summary>{line.detail.replace(/\s+/g, ' ').slice(0, 120)}…</summary>
                  <pre>{line.detail}</pre>
                </details>
              {:else}
                <p class="detail">{line.detail}</p>
              {/if}
            {/if}
          </div>
        </div>
      {/each}
    {/if}
  </div>
</div>

<style>
  .thoughts {
    margin-top: 12px;
    border: 1px solid var(--hairline);
    border-radius: var(--radius);
    overflow: hidden;
    background: #1b1a17;
  }

  .thought-head {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    border-bottom: 1px solid rgba(244, 239, 228, 0.12);
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.08em;
    color: rgba(244, 239, 228, 0.72);
    background: rgba(255, 255, 255, 0.03);
  }

  .thought-title {
    flex: 1;
    min-width: 0;
  }

  .thought-count {
    color: rgba(244, 239, 228, 0.38);
    font-variant-numeric: tabular-nums;
  }

  .follow {
    padding: 0 5px;
    border: 1px solid rgba(169, 180, 147, 0.42);
    border-radius: 2px;
    background: transparent;
    color: #a9b493;
    font-family: var(--sans);
    font-size: 9px;
    letter-spacing: 0.04em;
    cursor: pointer;
  }

  .follow:hover {
    background: rgba(169, 180, 147, 0.12);
  }

  .agent-filter {
    display: flex;
    gap: 5px;
    padding: 7px 12px 0;
    overflow-x: auto;
    scrollbar-width: none;
  }

  .agent-filter::-webkit-scrollbar {
    display: none;
  }

  .chip {
    flex: none;
    padding: 2px 7px;
    border: 1px solid rgba(244, 239, 228, 0.18);
    border-radius: 2px;
    background: transparent;
    color: rgba(244, 239, 228, 0.55);
    font-family: var(--sans);
    font-size: 9px;
    letter-spacing: 0.03em;
    cursor: pointer;
    white-space: nowrap;
  }

  .chip span {
    margin-left: 4px;
    color: rgba(244, 239, 228, 0.32);
    font-variant-numeric: tabular-nums;
  }

  .chip[aria-pressed='true'] {
    border-color: rgba(169, 180, 147, 0.5);
    background: rgba(169, 180, 147, 0.12);
    color: #a9b493;
  }

  .chip[aria-pressed='true'] span {
    color: rgba(169, 180, 147, 0.72);
  }

  .live {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    color: #a9b493;
    font-size: 10px;
  }

  .live i {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: #a9b493;
    animation: pulse 1.4s ease-in-out infinite;
  }

  @keyframes pulse {
    0%,
    100% {
      opacity: 0.3;
    }
    50% {
      opacity: 1;
    }
  }

  .box {
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 8px 12px 10px;
    scrollbar-width: thin;
    scrollbar-color: rgba(244, 239, 228, 0.22) transparent;
  }

  .box::-webkit-scrollbar {
    width: 3px;
  }

  .box::-webkit-scrollbar-thumb {
    background: rgba(244, 239, 228, 0.22);
  }

  .empty {
    padding: 16px 2px;
    font-family: var(--sans);
    font-size: 11.5px;
    color: rgba(244, 239, 228, 0.42);
    text-align: center;
  }

  .row {
    display: grid;
    grid-template-columns: 52px minmax(0, 1fr);
    gap: 8px;
    padding: 5px 0;
    font-family: var(--mono);
    font-size: 10px;
    line-height: 1.65;
    color: rgba(244, 239, 228, 0.82);
    border-bottom: 1px dashed rgba(244, 239, 228, 0.08);
  }

  .row:last-child {
    border-bottom: none;
  }

  .row.error .title {
    color: #d98d7a;
  }

  .t {
    color: rgba(244, 239, 228, 0.38);
    font-variant-numeric: tabular-nums;
  }

  .main {
    min-width: 0;
  }

  .meta {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 5px 7px;
  }

  .agent {
    color: #a9b493;
    white-space: nowrap;
  }

  .kind {
    padding: 0 4px;
    border: 1px solid rgba(244, 239, 228, 0.22);
    border-radius: 2px;
    font-size: 8.5px;
    letter-spacing: 0.04em;
    color: rgba(244, 239, 228, 0.58);
  }

  .kind.heartbeat {
    border-color: rgba(201, 164, 92, 0.42);
    color: #c9a45c;
  }

  .kind.error {
    border-color: rgba(217, 141, 122, 0.5);
    color: #d98d7a;
  }

  .step {
    color: rgba(244, 239, 228, 0.35);
  }

  .title {
    color: rgba(244, 239, 228, 0.92);
  }

  .detail {
    margin: 2px 0 0;
    color: rgba(244, 239, 228, 0.52);
    overflow-wrap: anywhere;
  }

  .detail-box {
    margin-top: 3px;
  }

  .detail-box summary {
    cursor: pointer;
    color: rgba(244, 239, 228, 0.52);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .detail-box pre {
    margin: 5px 0 2px;
    max-height: 240px;
    overflow: auto;
    padding: 7px 9px;
    border-left: 2px solid rgba(169, 180, 147, 0.4);
    background: rgba(255, 255, 255, 0.03);
    color: rgba(244, 239, 228, 0.66);
    font-size: 10px;
    line-height: 1.7;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
