<script lang="ts">
  interface Props {
    line?: string;
    hint?: string;
  }
  let {
    line = '这一页还空着，像裁好却未落笔的宣纸。',
    hint = ''
  }: Props = $props();
</script>

<div class="empty">
  <svg class="empty-mark" viewBox="0 0 48 48" fill="none" aria-hidden="true">
    <path d="M6 34c8-22 28-22 36 0" stroke="rgba(27,26,23,.35)" stroke-width="1" />
    <path d="M10 34c6-16 22-16 28 0" stroke="rgba(27,26,23,.16)" stroke-width="1" />
    <circle cx="24" cy="23" r="2" fill="#A63D2F" opacity=".7" />
  </svg>
  <p class="empty-line">{line}</p>
  {#if hint}<p class="empty-hint">{hint}</p>{/if}
</div>

<style>
  .empty-hint {
    margin-top: 8px;
    font-family: var(--sans);
    font-size: 11.5px;
    letter-spacing: 0.05em;
    color: var(--ink-3);
    opacity: 0.8;
  }
</style>
