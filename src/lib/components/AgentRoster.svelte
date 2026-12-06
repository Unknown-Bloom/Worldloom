<script lang="ts">
  import type { AgentState } from '../types';
  import Icon from './Icon.svelte';

  interface Props {
    agents: AgentState[];
  }
  let { agents }: Props = $props();

  let expanded = $state<string | null>(null);

  const statusText: Record<AgentState['status'], string> = {
    idle: '待命',
    running: '运行',
    done: '完成'
  };

  function toggle(key: string): void {
    expanded = expanded === key ? null : key;
  }
</script>

<ul class="roster">
  {#each agents as agent (agent.key)}
    <li class="agent" class:agent--open={expanded === agent.key}>
      <button
        type="button"
        class="agent-row"
        aria-expanded={expanded === agent.key}
        onclick={() => toggle(agent.key)}
      >
        <span class="lamp lamp--{agent.status}" aria-hidden="true"></span>
        <span class="agent-name">{agent.name}</span>
        <span class="agent-role">{agent.role}</span>
        <span class="agent-status">{statusText[agent.status]}</span>
        <span class="agent-chevron" class:rotated={expanded === agent.key}>
          <Icon name="chevron" size={14} />
        </span>
      </button>
      {#if expanded === agent.key}
        <p class="agent-output">
          {agent.lastOutput || '这一轮还没有输出。'}
        </p>
      {/if}
    </li>
  {/each}
</ul>

<style>
  .roster {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: 1px solid var(--hairline);
  }

  .agent {
    border-bottom: 1px solid var(--hairline);
  }

  .agent-row {
    width: 100%;
    display: grid;
    grid-template-columns: 12px minmax(0, 1fr) auto auto 18px;
    align-items: center;
    gap: 8px;
    padding: 9px 2px;
    background: none;
    border: 0;
    text-align: left;
    cursor: pointer;
    font-family: var(--sans);
    color: var(--ink);
  }

  .agent-row:hover {
    background: rgba(27, 26, 23, 0.02);
  }

  .lamp {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    justify-self: center;
  }

  .lamp--idle {
    border: 1px solid var(--ink-3);
    background: transparent;
  }

  .lamp--running {
    background: var(--cinnabar);
    box-shadow: 0 0 0 3px rgba(166, 61, 47, 0.14);
    animation: lamp 1.2s ease-in-out infinite alternate;
  }

  .lamp--done {
    background: var(--moss);
  }

  @keyframes lamp {
    from {
      opacity: 0.45;
    }
    to {
      opacity: 1;
    }
  }

  .agent-name {
    font-family: var(--serif);
    font-size: 14px;
    letter-spacing: 0.05em;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .agent-role {
    font-size: 10px;
    letter-spacing: 0.12em;
    color: var(--ink-3);
  }

  .agent-status {
    font-size: 10px;
    letter-spacing: 0.1em;
    color: var(--ink-2);
    font-variant-numeric: tabular-nums;
  }

  .agent-chevron {
    color: var(--ink-3);
    display: flex;
    transition: transform 0.18s var(--ease);
  }

  .agent-chevron.rotated {
    transform: rotate(90deg);
  }

  .agent-output {
    margin: 0;
    padding: 0 12px 11px 22px;
    font-size: 12.5px;
    line-height: 1.8;
    color: var(--ink-2);
    border-left: 2px solid rgba(166, 61, 47, 0.35);
    margin-left: 6px;
  }
</style>
