<script lang="ts">
  import type { Graph, GraphNode } from '../types';
  import { kindLabel } from '../labels';
  import Empty from './Empty.svelte';

  interface Props {
    graph: Graph;
    selectedId: string;
    onselect: (id: string) => void;
  }
  let { graph, selectedId, onselect }: Props = $props();

  interface Neighbor {
    node: GraphNode;
    label: string;
    strength: number;
    outgoing: boolean;
  }

  interface Layout {
    center: GraphNode;
    neighbors: (Neighbor & { x: number; y: number; labelX: number; labelY: number })[];
  }

  const W = 360;
  const H = 340;
  const CX = W / 2;
  const CY = 156;
  const R = 108;

  const layout = $derived.by<Layout | null>(() => {
    if (graph.nodes.length === 0) return null;
    const center = graph.nodes.find((n) => n.id === selectedId) ?? graph.nodes[0];
    const byId = new Map(graph.nodes.map((n) => [n.id, n]));
    const merged = new Map<string, Neighbor>();

    for (const edge of graph.edges) {
      const outgoing = edge.src === center.id;
      if (!outgoing && edge.dst !== center.id) continue;
      const otherId = outgoing ? edge.dst : edge.src;
      const node = byId.get(otherId);
      if (!node || node.id === center.id) continue;
      const existing = merged.get(otherId);
      if (existing) {
        existing.strength = Math.max(existing.strength, edge.strength);
        if (!existing.label.includes(edge.label)) existing.label += ` / ${edge.label}`;
      } else {
        merged.set(otherId, { node, label: edge.label, strength: edge.strength, outgoing });
      }
    }

    const list = [...merged.values()].slice(0, 12);
    const step = (Math.PI * 2) / Math.max(list.length, 1);
    const startAngle = -Math.PI / 2 - Math.PI / Math.max(list.length, 2);
    const positioned = list.map((item, i) => {
      const angle = startAngle + step * i;
      const x = CX + Math.cos(angle) * R;
      const y = CY + Math.sin(angle) * R * 0.92;
      return {
        ...item,
        x,
        y,
        labelX: (CX + x) / 2,
        labelY: (CY + y) / 2 - 4
      };
    });

    return { center, neighbors: positioned };
  });

  function short(name: string): string {
    return name.length > 4 ? `${name.slice(0, 4)}…` : name;
  }

  function activate(event: KeyboardEvent, id: string): void {
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      onselect(id);
    }
  }
</script>

{#if !layout}
  <Empty line="还没有可连的线。" hint="给两个角色建立一段关系，这里就会长出一张网。" />
{:else}
  <div class="graph-wrap">
    <div class="stage">
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`以${layout.center.name}为中心的关系图`}>
        <g class="edges">
          {#each layout.neighbors as item (item.node.id)}
            <line
              x1={CX}
              y1={CY}
              x2={item.x}
              y2={item.y}
              stroke="rgba(27,26,23,.28)"
              stroke-width={1 + item.strength * 2.6}
              stroke-linecap="round"
            />
            <text
              x={item.labelX}
              y={item.labelY}
              class="edge-label"
              text-anchor="middle"
              style="paint-order:stroke"
            >{item.label}</text>
          {/each}
        </g>

        <g class="node node--center">
          <circle cx={CX} cy={CY} r="30" fill="#FBF8F0" stroke="#1B1A17" stroke-width="1.4" />
          <circle cx={CX} cy={CY} r="24" fill="none" stroke="rgba(27,26,23,.14)" stroke-width="1" />
          <text x={CX} y={CY + 1} class="node-name node-name--center" text-anchor="middle">
            {short(layout.center.name)}
          </text>
          <text x={CX} y={CY + 43} class="node-kind" text-anchor="middle">
            {kindLabel(layout.center.kind)}
          </text>
        </g>

        <g class="neighbors">
          {#each layout.neighbors as item (item.node.id)}
            <g
              class="node node--link"
              role="button"
              tabindex="0"
              aria-label={`切换到${item.node.name}，关系：${item.label}`}
              onclick={() => onselect(item.node.id)}
              onkeydown={(event) => activate(event, item.node.id)}
            >
              <circle cx={item.x} cy={item.y} r="19" fill="#FBF8F0" stroke="rgba(27,26,23,.5)" stroke-width="1" />
              <text x={item.x} y={item.y + 1} class="node-name" text-anchor="middle">
                {short(item.node.name)}
              </text>
              <text x={item.x} y={item.y + 32} class="node-kind" text-anchor="middle">
                {kindLabel(item.node.kind)}
              </text>
            </g>
          {/each}
        </g>
      </svg>
    </div>

    <p class="graph-hint">线宽表示关系强度 · 点击邻居换中心</p>

    <ul class="neighbor-list">
      {#each layout.neighbors as item (item.node.id)}
        <li>
          <button
            type="button"
            class="neighbor"
            onclick={() => onselect(item.node.id)}
            aria-label={`以${item.node.name}为中心`}
          >
            <span class="neighbor-name">{item.node.name}</span>
            <span class="neighbor-label">{item.outgoing ? '→' : '←'} {item.label}</span>
            <span class="strength" aria-hidden="true">
              <span class="strength-bar" style={`width:${Math.round(item.strength * 100)}%`}></span>
            </span>
          </button>
        </li>
      {/each}
    </ul>
  </div>
{/if}

<style>
  .graph-wrap {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .stage {
    background: var(--paper-card);
    border: 1px solid var(--hairline);
    border-radius: var(--radius);
    padding: 4px;
    overflow: hidden;
  }

  svg {
    width: 100%;
    height: auto;
  }

  .node-name {
    font-family: var(--serif);
    font-size: 11px;
    fill: var(--ink);
    letter-spacing: 0.04em;
    dominant-baseline: middle;
  }

  .node-name--center {
    font-size: 12.5px;
    font-weight: 600;
  }

  .node-kind {
    font-family: var(--sans);
    font-size: 8px;
    fill: var(--ink-3);
    letter-spacing: 0.14em;
  }

  .edge-label {
    font-family: var(--sans);
    font-size: 8.5px;
    fill: var(--ink-2);
    stroke: var(--paper-card);
    stroke-width: 3px;
    letter-spacing: 0.04em;
  }

  .node--link {
    cursor: pointer;
  }

  .node--link circle {
    transition: stroke 0.18s var(--ease), fill 0.18s var(--ease);
  }

  .node--link:hover circle {
    stroke: var(--cinnabar);
    fill: #fffdf7;
  }

  .node--link:focus-visible {
    outline: none;
  }

  .node--link:focus-visible circle {
    stroke: var(--indigo);
    stroke-width: 2;
  }

  .graph-hint {
    font-family: var(--sans);
    font-size: 10.5px;
    letter-spacing: 0.06em;
    color: var(--ink-3);
    text-align: center;
  }

  .neighbor-list {
    display: flex;
    flex-direction: column;
    gap: 0;
    list-style: none;
    margin: 4px 0 0;
    padding: 0;
    border-top: 1px solid var(--hairline);
  }

  .neighbor-list li {
    border-bottom: 1px solid var(--hairline);
  }

  .neighbor {
    width: 100%;
    display: grid;
    grid-template-columns: minmax(0, auto) minmax(0, 1fr) 54px;
    align-items: center;
    gap: 10px;
    padding: 9px 4px;
    background: none;
    border: 0;
    text-align: left;
    font-family: var(--sans);
    font-size: 12px;
    color: var(--ink);
    cursor: pointer;
    transition: background-color 0.18s var(--ease);
  }

  .neighbor:hover {
    background: rgba(27, 26, 23, 0.03);
  }

  .neighbor-name {
    font-family: var(--serif);
    font-size: 14px;
    letter-spacing: 0.05em;
  }

  .neighbor-label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 10.5px;
    color: var(--ink-3);
    letter-spacing: 0.03em;
  }

  .strength {
    height: 2px;
    background: rgba(27, 26, 23, 0.08);
    display: block;
  }

  .strength-bar {
    display: block;
    height: 100%;
    background: var(--indigo);
  }
</style>
