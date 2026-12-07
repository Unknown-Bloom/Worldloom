<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import type { Autonomy, ProviderKind, Settings } from '../lib/types';
  import { invoke, isTauri, errorText } from '../lib/bridge';
  import { toast } from '../lib/toast.svelte';
  import TopBar from '../lib/components/TopBar.svelte';
  import Icon from '../lib/components/Icon.svelte';

  const providers: { value: ProviderKind; name: string; desc: string }[] = [
    { value: 'deepseek', name: 'DeepSeek', desc: '国内直连，deepseek-chat' },
    { value: 'openai', name: 'OpenAI 兼容', desc: '任意 base_url 与模型名' },
    { value: 'ollama', name: '本地 Ollama', desc: '本机推理，不走网络' },
    { value: 'mock', name: '内置演示', desc: 'Mock 模型，不花钱' }
  ];

  const defaults: Record<ProviderKind, { baseUrl: string; model: string }> = {
    deepseek: { baseUrl: 'https://api.deepseek.com/v1', model: 'deepseek-chat' },
    openai: { baseUrl: 'https://api.openai.com/v1', model: 'gpt-4.1-mini' },
    ollama: { baseUrl: 'http://127.0.0.1:11434/v1', model: 'qwen2.5:7b' },
    mock: { baseUrl: 'http://127.0.0.1:11434/v1', model: 'worldloom-mock-1' }
  };

  const autonomyOptions = [
    { value: 'confirm', label: '逐章确认' },
    { value: 'semi', label: '半自动' },
    { value: 'auto', label: '全自动' }
  ] as const;

  let settings = $state<Settings | null>(null);
  let snapshot = $state('');
  let loading = $state(true);
  let saving = $state(false);
  let testing = $state(false);
  let confirmingClear = $state(false);
  let confirmTimer: ReturnType<typeof setTimeout> | null = null;
  /** 连接测试的结果条：成功显示耗时，失败显示地址与原因，常驻到下次测试。 */
  let probe = $state<{ ok: boolean; title: string; body: string } | null>(null);
  /** 已经等了几秒。按钮上要有数字在动，否则用户会以为点空了。 */
  let elapsed = $state(0);
  let ticker: ReturnType<typeof setInterval> | null = null;

  const dirty = $derived(settings ? JSON.stringify(settings) !== snapshot : false);

  onMount(() => {
    void load();
  });

  onDestroy(() => {
    stopTicker();
    if (confirmTimer) clearTimeout(confirmTimer);
  });

  function stopTicker(): void {
    if (ticker) {
      clearInterval(ticker);
      ticker = null;
    }
  }

  async function load(): Promise<void> {
    try {
      settings = await invoke<Settings>('settings_get');
      snapshot = JSON.stringify(settings);
    } catch (error) {
      toast(`设置读取失败：${errorText(error)}`, 'error');
    } finally {
      loading = false;
    }
  }

  function pickProvider(value: ProviderKind): void {
    if (!settings) return;
    const previous = settings.provider.provider;
    settings.provider.provider = value;
    if (previous === value) return;
    probe = null;
    const next = defaults[value];
    const presetBases = new Set(Object.values(defaults).map((item) => item.baseUrl));
    const presetModels = new Set(Object.values(defaults).map((item) => item.model));
    const base = settings.provider.baseUrl.trim();
    const model = settings.provider.model.trim();
    // 只替换「还停在其他预设值上」或空着的字段。手填的 Base URL 不能被点一下切换就吞掉——
    // 拿 DeepSeek Key 的用户曾经因为这一下被切回 api.openai.com，然后卡两分钟等超时。
    if (!base || presetBases.has(base)) settings.provider.baseUrl = next.baseUrl;
    if (!model || presetModels.has(model)) settings.provider.model = next.model;
  }

  function setAutonomy(value: Autonomy): void {
    if (settings) settings.generation.autonomy = value;
  }

  function setBias(value: 'fluent' | 'strict'): void {
    if (settings) settings.audit.bias = value;
  }

  async function save(): Promise<void> {
    if (!settings || saving) return;
    saving = true;
    try {
      settings = await invoke<Settings>('settings_set', { patch: settings });
      snapshot = JSON.stringify(settings);
      toast('设置已保存 · 下次生成即生效');
    } catch (error) {
      toast(`保存失败：${errorText(error)}`, 'error');
    } finally {
      saving = false;
    }
  }

  async function testConnection(): Promise<void> {
    if (!settings || testing) return;
    testing = true;
    probe = null;
    elapsed = 0;
    stopTicker();
    ticker = setInterval(() => {
      elapsed += 1;
    }, 1000);
    try {
      if (!isTauri) {
        await new Promise((resolve) => setTimeout(resolve, 400));
        probe = {
          ok: true,
          title: '演示模式',
          body: '浏览器里不会发真实请求，打包成应用后才会连模型。'
        };
        return;
      }
      // 带上界面上当前的值：刚填的 key 还没保存，测试应该测它而不是库里那份。
      const result = await invoke<{
        ok: boolean;
        provider: string;
        model: string;
        endpoint: string;
        latencyMs: number;
        message: string;
      }>('provider_test', { settings });
      probe = {
        ok: true,
        title: `连接成功 · ${result.latencyMs} ms`,
        body: [
          `服务：${result.provider}`,
          `模型：${result.model}`,
          `地址：${result.endpoint}`,
          `回声：${result.message || '（空）'}`
        ].join('\n')
      };
    } catch (error) {
      probe = { ok: false, ...explainProbe(error) };
    } finally {
      testing = false;
      stopTicker();
    }
  }

  /** 把 `{ code, message, detail }` 拆成标题与正文；detail 里已经写清地址、模型和该怎么改。 */
  function explainProbe(error: unknown): { title: string; body: string } {
    if (error && typeof error === 'object') {
      const e = error as { message?: unknown; detail?: unknown };
      const message = typeof e.message === 'string' ? e.message.trim() : '';
      const detail = typeof e.detail === 'string' ? e.detail.trim() : '';
      if (message) return { title: message, body: detail };
      if (detail) return { title: '连接失败', body: detail };
    }
    return { title: '连接失败', body: errorText(error) };
  }

  function clearAll(): void {
    if (!confirmingClear) {
      confirmingClear = true;
      if (confirmTimer) clearTimeout(confirmTimer);
      confirmTimer = setTimeout(() => (confirmingClear = false), 4000);
      return;
    }
    confirmingClear = false;
    toast('演示数据未真实删除，刷新后复原');
  }

  function exportData(): void {
    toast('已导出 worldloom-backup.zip（演示）');
  }
</script>

<div class="wrap page">
  <TopBar title="设置" eyebrow="SETTINGS" back="/" />

  {#if loading}
    <div class="loading-line">正在读取设置</div>
  {:else if !settings}
    <div class="loading-line">设置没有读出来</div>
  {:else}
    <section class="block">
      <div class="block-head">
        <h2 class="section-title">模型源</h2>
        <span class="hint">{isTauri ? 'Tauri 运行时' : '浏览器演示'}</span>
      </div>

      <div class="providers" role="radiogroup" aria-label="模型源">
        {#each providers as provider (provider.value)}
          <button
            type="button"
            class="provider"
            class:chosen={settings.provider.provider === provider.value}
            role="radio"
            aria-checked={settings.provider.provider === provider.value}
            onclick={() => pickProvider(provider.value)}
          >
            <span class="provider-name">{provider.name}</span>
            <span class="provider-desc">{provider.desc}</span>
          </button>
        {/each}
      </div>

      {#if settings.provider.provider === 'mock'}
        <p class="mock-note">
          内置演示不调用任何网络。所有生成、审批与稽核由本地 Mock 按固定剧本演出，费用恒为 ¥0。
        </p>
      {:else}
        <div class="field">
          <label for="base-url">Base URL</label>
          <input id="base-url" class="input mono" bind:value={settings.provider.baseUrl} spellcheck="false" />
        </div>
        <div class="field">
          <label for="api-key">API Key</label>
          <input
            id="api-key"
            class="input mono"
            type="password"
            bind:value={settings.provider.apiKey}
            placeholder="sk-..."
            autocomplete="off"
          />
          <span class="hint">仅存本机数据库，不上传。</span>
        </div>
        <div class="field">
          <label for="model">模型</label>
          <input id="model" class="input mono" bind:value={settings.provider.model} spellcheck="false" />
        </div>
      {/if}

      <button class="btn btn-block probe-btn" type="button" disabled={testing} onclick={testConnection}>
        {testing ? `正在试探连接… ${elapsed}s` : '连接测试'}
      </button>

      {#if testing}
        <p class="probe-tip">
          {elapsed < 8 ? '正在握手并等待回复，通常 1–3 秒' : '网络较慢，最多等 18 秒就出结论'}
        </p>
      {/if}

      {#if probe}
        <div class="probe" class:probe-bad={!probe.ok} role="status">
          <span class="probe-title">{probe.title}</span>
          {#if probe.body}
            <p class="probe-body">{probe.body}</p>
          {/if}
        </div>
      {/if}
    </section>

    <section class="block">
      <div class="block-head">
        <h2 class="section-title">生成</h2>
        <span class="hint">单章篇幅与重写上限</span>
      </div>

      <div class="field-row">
        <div class="field">
          <label for="chapter-words">单章字数</label>
          <input id="chapter-words" class="input mono" type="number" min="600" max="4000" step="100" bind:value={settings.generation.chapterWords} />
        </div>
        <div class="field">
          <label for="rewrite-limit">重写上限</label>
          <input id="rewrite-limit" class="input mono" type="number" min="0" max="5" step="1" bind:value={settings.generation.rewriteLimit} />
        </div>
      </div>

      <div class="field">
        <label for="temperature">
          温度
          <span class="value-tag">{settings.generation.temperature.toFixed(2)}</span>
        </label>
        <input
          id="temperature"
          class="range"
          type="range"
          min="0"
          max="1.5"
          step="0.05"
          bind:value={settings.generation.temperature}
        />
        <span class="hint">越高越飞，越低越稳。小说续写建议 0.75–0.9。</span>
      </div>

      <div class="field">
        <span class="field-label">默认自治档</span>
        <div class="mini-seg">
          {#each autonomyOptions as option (option.value)}
            <button
              type="button"
              class="mini-btn"
              class:chosen={settings.generation.autonomy === option.value}
              aria-pressed={settings?.generation.autonomy === option.value}
              onclick={() => setAutonomy(option.value)}
            >
              {option.label}
            </button>
          {/each}
        </div>
      </div>
    </section>

    <section class="block">
      <div class="block-head">
        <h2 class="section-title">稽核</h2>
        <span class="hint">偏流畅还是偏严谨</span>
      </div>

      <div class="field">
        <span class="field-label">判定倾向</span>
        <div class="bias">
          <button
            type="button"
            class="bias-btn"
            class:chosen={settings?.audit.bias === 'fluent'}
            aria-pressed={settings?.audit.bias === 'fluent'}
            onclick={() => setBias('fluent')}
          >
            <span class="bias-name">偏流畅</span>
            <span class="bias-desc">少打断，允许可解释的瑕疵</span>
          </button>
          <button
            type="button"
            class="bias-btn"
            class:chosen={settings?.audit.bias === 'strict'}
            aria-pressed={settings?.audit.bias === 'strict'}
            onclick={() => setBias('strict')}
          >
            <span class="bias-name">偏严谨</span>
            <span class="bias-desc">宁可挂起，也不让矛盾入库</span>
          </button>
        </div>
      </div>

      <div class="field">
        <label for="hook-overdue">伏笔超期阈值（章）</label>
        <input id="hook-overdue" class="input mono" type="number" min="3" max="30" step="1" bind:value={settings.audit.hookOverdueThreshold} />
        <span class="hint">状态为未启 / 推进中的伏笔，超过该章数未推进即标红。</span>
      </div>
    </section>

    <section class="block">
      <div class="block-head">
        <h2 class="section-title">数据</h2>
        <span class="hint">全部在本机</span>
      </div>

      <div class="data-row">
        <div>
          <span class="data-label">数据库大小</span>
          <span class="data-value">18.4 MB</span>
        </div>
        <span class="hint">SQLite · FTS5</span>
      </div>

      <div class="data-actions">
        <button class="btn btn-sm" type="button" onclick={exportData}>
          <Icon name="download" size={14} />
          导出备份
        </button>
        <button class="btn btn-sm btn-danger" type="button" onclick={clearAll}>
          <Icon name="trash" size={14} />
          {confirmingClear ? '再次点击确认清空' : '清空所有世界'}
        </button>
      </div>
      <p class="hint danger-hint">清空不可撤销。三条铁律保证可回滚到快照，但快照本身也会被一并删除。</p>
    </section>

    <div class="save-bar">
      <span class="dirty-hint">{dirty ? '有未保存的更改' : '设置已同步'}</span>
      <button class="btn btn-primary" type="button" disabled={saving || !dirty} onclick={save}>
        {saving ? '保存中' : '保存设置'}
      </button>
    </div>

    <div class="about thread-knot">WORLDLOOM · v0.1</div>
  {/if}
</div>

<style>
  .block {
    margin-bottom: 24px;
  }

  .block-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
    padding-bottom: 8px;
    border-bottom: 1px solid var(--hairline);
    margin-bottom: 12px;
  }

  .block-head .hint {
    font-size: 9.5px;
    text-align: right;
  }

  .providers {
    display: grid;
    grid-template-columns: repeat(2, 1fr);
    gap: 8px;
    margin-bottom: 14px;
  }

  .provider {
    display: flex;
    flex-direction: column;
    gap: 4px;
    align-items: flex-start;
    text-align: left;
    padding: 10px 10px 11px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: transparent;
    cursor: pointer;
    transition: all 0.18s var(--ease);
  }

  .provider:hover {
    border-color: var(--ink-2);
  }

  .provider.chosen {
    border-left: 2px solid var(--cinnabar);
    border-color: rgba(166, 61, 47, 0.35);
    background: var(--cinnabar-soft);
    padding-left: 9px;
  }

  .provider-name {
    font-family: var(--sans);
    font-size: 12px;
    letter-spacing: 0.04em;
    color: var(--ink);
  }

  .provider-desc {
    font-family: var(--sans);
    font-size: 9.5px;
    line-height: 1.55;
    color: var(--ink-3);
  }

  .mock-note {
    padding: 10px 12px;
    margin-bottom: 12px;
    border: 1px solid var(--hairline);
    border-radius: 2px;
    background: rgba(27, 26, 23, 0.03);
    font-size: 12px;
    line-height: 1.8;
    color: var(--ink-2);
  }

  .probe-btn {
    margin-top: 4px;
  }

  .probe-tip {
    margin: 8px 0 0;
    font-family: var(--sans);
    font-size: 10px;
    letter-spacing: 0.03em;
    color: var(--ink-3);
    text-align: center;
    font-variant-numeric: tabular-nums;
  }

  .probe {
    margin-top: 12px;
    padding: 10px 12px;
    border: 1px solid rgba(93, 107, 74, 0.35);
    border-left: 2px solid var(--moss);
    border-radius: 2px;
    background: var(--moss-soft);
  }

  .probe-bad {
    border-color: rgba(166, 61, 47, 0.32);
    border-left-color: var(--cinnabar);
    background: var(--cinnabar-soft);
  }

  .probe-title {
    font-family: var(--sans);
    font-size: 11.5px;
    letter-spacing: 0.04em;
    color: var(--ink);
  }

  .probe-bad .probe-title {
    color: var(--cinnabar);
  }

  .probe-body {
    margin: 6px 0 0;
    max-height: 190px;
    overflow-y: auto;
    font-family: var(--mono);
    font-size: 10px;
    line-height: 1.75;
    color: var(--ink-2);
    white-space: pre-wrap;
    word-break: break-word;
  }

  .field-row {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }

  .field-row .field {
    margin-bottom: 16px;
  }

  .value-tag {
    margin-left: 6px;
    font-family: var(--mono);
    font-size: 10.5px;
    color: var(--cinnabar);
    font-variant-numeric: tabular-nums;
  }

  .range {
    width: 100%;
    accent-color: var(--cinnabar);
    height: 28px;
  }

  .mini-seg {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 6px;
  }

  .mini-btn {
    padding: 8px 6px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: transparent;
    font-family: var(--sans);
    font-size: 11.5px;
    color: var(--ink-2);
    cursor: pointer;
    transition: all 0.18s var(--ease);
  }

  .mini-btn.chosen {
    border-color: rgba(166, 61, 47, 0.45);
    background: var(--cinnabar-soft);
    color: var(--cinnabar);
  }

  .bias {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }

  .bias-btn {
    display: flex;
    flex-direction: column;
    gap: 4px;
    align-items: flex-start;
    text-align: left;
    padding: 10px 11px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: transparent;
    cursor: pointer;
    transition: all 0.18s var(--ease);
  }

  .bias-btn.chosen {
    border-left: 2px solid var(--cinnabar);
    border-color: rgba(166, 61, 47, 0.35);
    background: var(--cinnabar-soft);
    padding-left: 10px;
  }

  .bias-name {
    font-family: var(--sans);
    font-size: 12px;
    color: var(--ink);
  }

  .bias-desc {
    font-family: var(--sans);
    font-size: 9.5px;
    line-height: 1.6;
    color: var(--ink-3);
  }

  .data-row {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    padding: 10px 0;
    border-top: 1px solid var(--hairline);
    border-bottom: 1px solid var(--hairline);
  }

  .data-label {
    font-family: var(--sans);
    font-size: 11px;
    color: var(--ink-2);
  }

  .data-value {
    margin-left: 10px;
    font-family: var(--serif);
    font-size: 16px;
    font-variant-numeric: tabular-nums;
  }

  .data-actions {
    display: flex;
    gap: 8px;
    margin-top: 12px;
  }

  .data-actions .btn {
    flex: 1;
  }

  .danger-hint {
    margin-top: 8px;
    color: rgba(166, 61, 47, 0.75);
  }

  .save-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin-top: 10px;
    padding: 14px 0 4px;
    border-top: 1px solid var(--hairline);
  }

  .dirty-hint {
    font-family: var(--sans);
    font-size: 10px;
    letter-spacing: 0.06em;
    color: var(--ink-3);
  }

  .save-bar .btn {
    padding-inline: 26px;
  }

  .about {
    margin-top: 26px;
  }

  @media (max-width: 360px) {
    .providers {
      grid-template-columns: 1fr;
    }

    .provider-desc {
      display: none;
    }
  }
</style>
