<script lang="ts">
  interface Props {
    label: string;
    tone?: string;
    title?: string;
  }
  let { label, tone = '', title = '' }: Props = $props();
</script>

<span class="badge {tone ? `badge--${tone}` : ''}" title={title || undefined}>{label}</span>
