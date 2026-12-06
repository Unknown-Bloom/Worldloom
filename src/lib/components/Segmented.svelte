<script lang="ts">
  interface Option {
    value: string;
    label: string;
    count?: number;
  }
  interface Props {
    options: Option[];
    value: string;
    label?: string;
    onchange?: (value: string) => void;
  }
  let { options, value, label = '视图切换', onchange = () => {} }: Props = $props();
</script>

<div class="segmented" role="tablist" aria-label={label}>
  {#each options as option (option.value)}
    <button
      type="button"
      role="tab"
      class="seg"
      aria-selected={value === option.value}
      onclick={() => onchange(option.value)}
    >
      <span>{option.label}</span>
      {#if option.count !== undefined}
        <span class="seg-count">{option.count}</span>
      {/if}
    </button>
  {/each}
</div>

<style>
  .segmented {
    display: flex;
    border-bottom: 1px solid var(--hairline);
    overflow-x: auto;
    scrollbar-width: none;
  }

  .segmented::-webkit-scrollbar {
    display: none;
  }

  .seg {
    appearance: none;
    position: relative;
    flex: 1;
    min-width: max-content;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 11px 10px 10px;
    border: 0;
    background: none;
    color: var(--ink-3);
    font-family: var(--sans);
    font-size: 13px;
    letter-spacing: 0.08em;
    cursor: pointer;
    transition: color 0.18s var(--ease);
    white-space: nowrap;
  }

  .seg:hover {
    color: var(--ink);
  }

  .seg::after {
    content: '';
    position: absolute;
    left: 50%;
    bottom: -1px;
    width: 0;
    height: 2px;
    background: var(--cinnabar);
    transform: translateX(-50%);
    transition: width 0.18s var(--ease);
  }

  .seg[aria-selected='true'] {
    color: var(--ink);
  }

  .seg[aria-selected='true']::after {
    width: 26px;
  }

  .seg-count {
    font-size: 10px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .seg[aria-selected='true'] .seg-count {
    color: var(--cinnabar);
  }
</style>
