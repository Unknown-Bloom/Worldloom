<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import type { AgentMeta, Autonomy, ProviderKind, Settings, ThinkingEffort } from '../lib/types';
  import { thinkingLabel } from '../lib/labels';
  import { invoke, isTauri, errorText } from '../lib/bridge';
  import { toast } from '../lib/toast.svelte';
  import TopBar from '../lib/components/TopBar.svelte';
  import Icon from '../lib/components/Icon.svelte';
  import BackupSheet from '../lib/components/BackupSheet.svelte';

  const providers: { value: ProviderKind; name: string; desc: string }[] = [
    { value: 'deepseek', name: 'DeepSeek', desc: '国内直连，deepseek-flash' },
    { value: 'openai', name: 'OpenAI 兼容', desc: '任意 base_url 与模型名' },
    { value: 'ollama', name: '本地 Ollama', desc: '本机推理，不走网络' },
    { value: 'mock', name: '内置演示', desc: 'Mock 模型，不花钱' }
  ];

  const defaults: Record<ProviderKind, { baseUrl: string; model: string }> = {
    deepseek: { baseUrl: 'https://api.deepseek.com', model: 'deepseek-flash' },
    openai: { baseUrl: 'https://api.openai.com/v1', model: 'gpt-4.1-mini' },
    ollama: { baseUrl: 'http://127.0.0.1:11434/v1', model: 'qwen2.5:7b' },
    mock: { baseUrl: 'http://127.0.0.1:11434/v1', model: 'worldloom-mock-1' }
  };

  const autonomyOptions = [
    { value: 'confirm', label: '逐章确认' },
    { value: 'semi', label: '半自动' },
    { value: 'auto', label: '全自动' }
  ] as const;

  const thinkingOptions: { value: ThinkingEffort; label: string; hint: string }[] = [
    { value: 'off', label: '关闭', hint: '最快最省' },
    { value: 'low', label: '低', hint: '轻量推演' },
    { value: 'medium', label: '中', hint: '日常推荐' },
    { value: 'high', label: '高', hint: '复杂设定' },
    { value: 'max', label: '极限', hint: '最慢最贵' }
  ];

  let settings = $state<Settings | null>(null);
  let catalog = $state<AgentMeta[]>([]);
  let snapshot = $state('');
  let loading = $state(true);
  let saving = $state(false);
  let testing = $state(false);
  let confirmingClear = $state(false);
  let confirmTimer: ReturnType<typeof setTimeout> | null = null;
  /** 分步探测：一步一亮，卡在哪一步看得见。 */
  let steps = $state<ProbeStep[]>([]);
  /** 总结论，常驻到下次测试。 */
  let probe = $state<{ ok: boolean; title: string; body: string } | null>(null);
  /** 已经等了几秒。按钮上要有数字在动，否则用户会以为点空了。 */
  let elapsed = $state(0);
  let ticker: ReturnType<typeof setInterval> | null = null;
  let exportingAll = $state(false);
  let exportOpen = $state(false);
  let exportJson = $state('');
  let exportName = $state('');

  type ProbeKey = 'models' | 'balance' | 'chat';
  type ProbeState = 'pending' | 'running' | 'ok' | 'warn' | 'fail' | 'skip';
  interface ProbeStep {
    key: ProbeKey;
    label: string;
    state: ProbeState;
    ms?: number;
    detail?: string;
  }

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
      const [next, agents] = await Promise.all([
        invoke<Settings>('settings_get'),
        invoke<AgentMeta[]>('agent_catalog')
      ]);
      catalog = agents;
      if (!next.agents) next.agents = {};
      for (const agent of agents) {
        if (!next.agents[agent.key]) {
          next.agents[agent.key] = { thinking: agent.defaultThinking, systemPrompt: '' };
        }
      }
      settings = next;
      snapshot = JSON.stringify(settings);
    } catch (error) {
      toast(`设置读取失败：${errorText(error)}`, 'error');
    } finally {
      loading = false;
    }
  }

  function agentSetting(key: string) {
    return settings?.agents?.[key] ?? { thinking: '' as const, systemPrompt: '' };
  }

  function setThinking(key: string, value: ThinkingEffort): void {
    if (!settings) return;
    settings.agents[key] = { ...agentSetting(key), thinking: value };
  }

  function fillDefaultPrompt(agent: AgentMeta): void {
    if (!settings) return;
    settings.agents[agent.key] = {
      ...agentSetting(agent.key),
      systemPrompt: agent.defaultPrompt
    };
  }

  function resetPrompt(agent: AgentMeta): void {
    if (!settings) return;
    settings.agents[agent.key] = { ...agentSetting(agent.key), systemPrompt: '' };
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

  const probeLabels: Record<ProbeKey, string> = {
    models: '接口连通 · 鉴权',
    balance: '账户余额',
    chat: '对话补全'
  };

  interface ProbeResult {
    mock?: boolean;
    ms?: number;
    url?: string;
    models?: string[];
    modelFound?: boolean;
    supported?: boolean;
    balance?: { available: boolean; currency: string; total: string };
    message?: string;
  }

  function blankSteps(): ProbeStep[] {
    return (['models', 'balance', 'chat'] as ProbeKey[]).map((key) => ({
      key,
      label: probeLabels[key],
      state: 'pending' as ProbeState
    }));
  }

  function patchStep(key: ProbeKey, patch: Partial<ProbeStep>): void {
    steps = steps.map((step) => (step.key === key ? { ...step, ...patch } : step));
  }

  async function testConnection(): Promise<void> {
    if (!settings || testing) return;
    testing = true;
    probe = null;
    elapsed = 0;
    steps = blankSteps();
    stopTicker();
    ticker = setInterval(() => {
      elapsed += 1;
    }, 1000);
    try {
      if (!isTauri) {
        steps = [{ key: 'chat', label: '浏览器演示', state: 'ok', detail: '浏览器里不发起真实请求' }];
        probe = { ok: true, title: '演示模式', body: '打包成应用后才会连模型。' };
        return;
      }
      const startedAt = Date.now();
      // 1. GET /models：一次验完 DNS、TCP、TLS、鉴权，还能核对模型名
      const models = await runStep('models');
      if (models.mock) {
        steps = steps.map((step) => ({
          ...step,
          state: 'ok' as ProbeState,
          detail: '内置演示，不联网'
        }));
        probe = { ok: true, title: '内置演示 · 不联网', body: 'Mock 模型固定剧本，不需要 API Key。' };
        return;
      }
      const listed = models.models ?? [];
      if (models.modelFound === false && listed.length > 0) {
        patchStep('models', {
          state: 'warn',
          detail: `当前模型「${settings.provider.model}」不在可用列表里：${listed.join(' / ')}`
        });
      }
      // 2. GET /user/balance：余额为零时后面必然 402，先看一眼
      const balance = await runStep('balance');
      if (balance.supported && balance.balance && !balance.balance.available) {
        patchStep('balance', {
          state: 'warn',
          detail: `余额 ${balance.balance.total} ${balance.balance.currency} · 账户不可用，需充值`
        });
      }
      // 3. 真正发一次最小对话，确认能出字
      await runStep('chat');
      probe = { ok: true, title: `连接成功 · ${Date.now() - startedAt} ms`, body: '三步都通了。' };
    } catch (error) {
      steps = steps.map((step) =>
        step.state === 'pending' ? { ...step, state: 'skip' as ProbeState } : step
      );
      probe = { ok: false, ...explainProbe(error) };
    } finally {
      testing = false;
      stopTicker();
    }
  }

  async function runStep(key: ProbeKey): Promise<ProbeResult> {
    patchStep(key, { state: 'running' });
    try {
      const result = await invoke<ProbeResult>('provider_probe', { settings, step: key });
      patchStep(key, { state: 'ok', ms: result.ms, detail: describeStep(key, result) });
      return result;
    } catch (error) {
      patchStep(key, { state: 'fail', detail: explainProbe(error).title });
      throw error;
    }
  }

  function describeStep(key: ProbeKey, result: ProbeResult): string {
    if (result.mock) return '内置演示，不联网';
    if (key === 'models') {
      const listed = result.models ?? [];
      return listed.length ? `${listed.length} 个模型 · ${listed.join(' / ')}` : '接口通了，但没返回模型列表';
    }
    if (key === 'balance') {
      if (!result.supported) return '该服务没有余额接口，跳过';
      return result.balance ? `${result.balance.total} ${result.balance.currency}` : '';
    }
    return `回：${result.message || '（空）'}`;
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

  async function exportAll(): Promise<void> {
    if (exportingAll) return;
    exportingAll = true;
    try {
      const bundle = await invoke<unknown>('world_export_all');
      exportJson = JSON.stringify(bundle, null, 2);
      const stamp = new Date().toISOString().slice(0, 10);
      exportName = `worldloom-backup-${stamp}.json`;
      exportOpen = true;
    } catch (error) {
      toast(`导出失败：${errorText(error)}`, 'error');
    } finally {
      exportingAll = false;
    }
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
        <p class="probe-tip">正在逐步试探 · {elapsed}s</p>
      {/if}

      {#if steps.length > 0}
        <ol class="probe-steps">
          {#each steps as step (step.key)}
            <li class="probe-step" data-state={step.state}>
              <span class="probe-dot" aria-hidden="true"></span>
              <span class="probe-step-name">{step.label}</span>
              <span class="probe-step-meta">
                {#if step.state === 'running'}{elapsed}s
                {:else if step.ms !== undefined}{step.ms} ms
                {:else if step.state === 'skip'}跳过
                {:else if step.state === 'pending'}待测
                {/if}
              </span>
              {#if step.detail}
                <span class="probe-step-detail">{step.detail}</span>
              {/if}
            </li>
          {/each}
        </ol>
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
          <input id="chapter-words" class="input mono" type="number" min="200" max="100000" step="100" bind:value={settings.generation.chapterWords} />
        </div>
        <div class="field">
          <label for="rewrite-limit">重写上限</label>
          <input id="rewrite-limit" class="input mono" type="number" min="0" max="50" step="1" bind:value={settings.generation.rewriteLimit} />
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
          max="2"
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

      <div class="field">
        <span class="field-label">控制台协作</span>
        <label class="check-row">
          <input type="checkbox" bind:checked={settings.generation.showThinking} />
          <span>
            显示 Agent 思维链
            <em>续写、补设定、稽核与产品经理对话时，实时显示模型的 reasoning 流；关闭后仍显示进度与日志。</em>
          </span>
        </label>
        <label class="check-row">
          <input type="checkbox" bind:checked={settings.generation.producerAuto} />
          <span>
            产品经理可直接派活
            <em>你把决定权交给它、或直接下命令时，它会把任务交给对应 Agent，不必再点一次建议。</em>
          </span>
        </label>
        <label class="check-row">
          <input type="checkbox" bind:checked={settings.generation.producerReview} />
          <span>
            产品经理终审
            <em>协作完成后、章节落库前，由产品经理独立审查方向与 canon；退回时 Writer 最多再改一次，仍不合格就不落库。</em>
          </span>
        </label>
      </div>
    </section>

    <section class="block">
      <div class="block-head">
        <h2 class="section-title">上限与预算</h2>
        <span class="hint">原先写死的上限，现在你说了算</span>
      </div>
      <p class="agent-note">
        调高这些上限会消耗更多 token 与时间，但不会绕过模型自身的上下文/输出限制。
        不差钱就往上调；只想先跑通就保持默认。
      </p>

      <div class="field-row">
        <div class="field">
          <label for="agent-max-tokens">写作链输出 token</label>
          <input
            id="agent-max-tokens"
            class="input mono"
            type="number"
            min="512"
            max="1048576"
            step="512"
            bind:value={settings.limits.agentMaxTokens}
          />
          <span class="hint">Showrunner / Actor / Writer / 稽核 / 重写 / 扩充。</span>
        </div>
        <div class="field">
          <label for="producer-max-tokens">产品经理输出 token</label>
          <input
            id="producer-max-tokens"
            class="input mono"
            type="number"
            min="256"
            max="1048576"
            step="256"
            bind:value={settings.limits.producerMaxTokens}
          />
          <span class="hint">控制台对话单轮回复的上限。</span>
        </div>
      </div>

      <div class="field-row">
        <div class="field">
          <label for="max-repairs">结构自愈次数</label>
          <input
            id="max-repairs"
            class="input mono"
            type="number"
            min="0"
            max="16"
            step="1"
            bind:value={settings.limits.maxRepairs}
          />
          <span class="hint">JSON 不合格时回灌重试几次；0 表示只请求一次。</span>
        </div>
        <div class="field">
          <label for="truncation-max-tokens">截断后预算上限</label>
          <input
            id="truncation-max-tokens"
            class="input mono"
            type="number"
            min="1024"
            max="2097152"
            step="1024"
            bind:value={settings.limits.truncationMaxTokens}
          />
          <span class="hint">输出被截断时，最多把预算抬到多少 token 再试。</span>
        </div>
      </div>

      <div class="field-row">
        <div class="field">
          <label for="max-chapters-per-run">单次连写章数</label>
          <input
            id="max-chapters-per-run"
            class="input mono"
            type="number"
            min="1"
            max="500"
            step="1"
            bind:value={settings.limits.maxChaptersPerRun}
          />
          <span class="hint">产品经理一次最多能派几章。</span>
        </div>
        <div class="field">
          <label for="max-entities-per-expand">单次扩充实体数</label>
          <input
            id="max-entities-per-expand"
            class="input mono"
            type="number"
            min="1"
            max="500"
            step="1"
            bind:value={settings.limits.maxEntitiesPerExpand}
          />
          <span class="hint">Worldsmith 一次最多新增几个实体。</span>
        </div>
      </div>

      <div class="field-row">
        <div class="field">
          <label for="max-suggestions">产品经理建议条数</label>
          <input
            id="max-suggestions"
            class="input mono"
            type="number"
            min="1"
            max="20"
            step="1"
            bind:value={settings.limits.maxSuggestions}
          />
          <span class="hint">每轮最多给几条可选下一步。</span>
        </div>
        <div class="field">
          <label for="context-recent-chapters">上下文最近章数</label>
          <input
            id="context-recent-chapters"
            class="input mono"
            type="number"
            min="0"
            max="500"
            step="1"
            bind:value={settings.limits.contextRecentChapters}
          />
          <span class="hint">写作时带多少章前情摘要。</span>
        </div>
      </div>

      <div class="field-row">
        <div class="field">
          <label for="context-settings-chars">设定上下文预算（字）</label>
          <input
            id="context-settings-chars"
            class="input mono"
            type="number"
            min="1000"
            max="10000000"
            step="1000"
            bind:value={settings.limits.contextSettingsChars}
          />
          <span class="hint">实体、事实、伏笔等设定最多注入多少字。</span>
        </div>
        <div class="field">
          <label for="context-memory-chars">记忆上下文预算（字）</label>
          <input
            id="context-memory-chars"
            class="input mono"
            type="number"
            min="1000"
            max="10000000"
            step="1000"
            bind:value={settings.limits.contextMemoryChars}
          />
          <span class="hint">前情摘要与文风样本最多注入多少字。</span>
        </div>
      </div>

      <div class="field-row triple">
        <div class="field">
          <label for="context-search-hits">检索候选数</label>
          <input
            id="context-search-hits"
            class="input mono"
            type="number"
            min="1"
            max="2000"
            step="1"
            bind:value={settings.limits.contextSearchHits}
          />
          <span class="hint">BM25 先取多少个候选。</span>
        </div>
        <div class="field">
          <label for="context-entities">注入实体数</label>
          <input
            id="context-entities"
            class="input mono"
            type="number"
            min="1"
            max="2000"
            step="1"
            bind:value={settings.limits.contextEntities}
          />
          <span class="hint">最终进上下文的实体上限。</span>
        </div>
        <div class="field">
          <label for="context-hooks">注入伏笔数</label>
          <input
            id="context-hooks"
            class="input mono"
            type="number"
            min="1"
            max="2000"
            step="1"
            bind:value={settings.limits.contextHooks}
          />
          <span class="hint">未收伏笔注入多少条。</span>
        </div>
      </div>

      <div class="field-row">
        <div class="field">
          <label for="request-timeout">请求超时（秒）</label>
          <input
            id="request-timeout"
            class="input mono"
            type="number"
            min="10"
            max="7200"
            step="10"
            bind:value={settings.limits.requestTimeoutSecs}
          />
          <span class="hint">慢模型或极限思考时可以调高。</span>
        </div>
        <div class="field">
          <label for="request-retries">网络重试次数</label>
          <input
            id="request-retries"
            class="input mono"
            type="number"
            min="0"
            max="20"
            step="1"
            bind:value={settings.limits.requestRetries}
          />
          <span class="hint">限流、超时、5xx 时自动重试几次。</span>
        </div>
      </div>
    </section>

    <section class="block">
      <div class="block-head">
        <h2 class="section-title">Agent 调度</h2>
        <span class="hint">每个 Agent 的思考强度与提示词</span>
      </div>
      <p class="agent-note">
        思考强度只对支持思考的模型生效（DeepSeek V4、OpenAI o 系列等），普通模型会安静地忽略。
        提示词留空表示使用内置默认；你的修改会在下一次调用这个 Agent 时生效。
        强度越高越慢越贵：日常写作建议 Auditor 用「中」、Advocate 用「低」或「关闭」，
        复杂设定再调到高/极限。
      </p>
      <div class="agent-list">
        {#each catalog as agent (agent.key)}
          <details class="agent-item">
            <summary class="agent-summary">
              <span class="agent-id">
                <span class="agent-name">{agent.name}</span>
                <span class="agent-role-label">{agent.role}</span>
              </span>
              {#if agent.llm}
                <span class="agent-think-chip">
                  {thinkingLabel(agentSetting(agent.key).thinking || agent.defaultThinking)}
                </span>
              {:else}
                <span class="agent-rust">纯 Rust · 不接模型</span>
              {/if}
            </summary>
            {#if agent.llm}
              <div class="agent-editor">
                <div class="field">
                  <span class="field-label">思考强度</span>
                  <div class="think-grid">
                    {#each thinkingOptions as option (option.value)}
                      <button
                        type="button"
                        class="think-btn"
                        class:chosen={agentSetting(agent.key).thinking === option.value}
                        aria-pressed={agentSetting(agent.key).thinking === option.value}
                        onclick={() => setThinking(agent.key, option.value)}
                      >
                        <span class="think-label">{option.label}</span>
                        <span class="think-hint">{option.hint}</span>
                      </button>
                    {/each}
                  </div>
                </div>
                <div class="field">
                  <label for={`prompt-${agent.key}`}>系统提示词</label>
                  <textarea
                    id={`prompt-${agent.key}`}
                    class="prompt-input"
                    rows="6"
                    spellcheck="false"
                    placeholder={`留空使用内置默认：\n${agent.defaultPrompt}`}
                    bind:value={settings.agents[agent.key].systemPrompt}
                  ></textarea>
                  <div class="prompt-actions">
                    <button class="btn btn-ghost btn-sm" type="button" onclick={() => fillDefaultPrompt(agent)}>
                      以默认提示词为底稿
                    </button>
                    <button class="btn btn-ghost btn-sm" type="button" onclick={() => resetPrompt(agent)}>
                      恢复内置默认
                    </button>
                  </div>
                  <details class="default-prompt">
                    <summary>查看内置默认提示词</summary>
                    <pre>{agent.defaultPrompt}</pre>
                  </details>
                </div>
              </div>
            {/if}
          </details>
        {/each}
      </div>
    </section>

    <section class="block">
      <div class="block-head">
        <h2 class="section-title">导入</h2>
        <span class="hint">旧稿抽取 · 切章</span>
      </div>

      <div class="field-row">
        <div class="field">
          <label for="max-output-tokens">输出 token 上限</label>
          <input
            id="max-output-tokens"
            class="input mono"
            type="number"
            min="512"
            max="1048576"
            step="512"
            bind:value={settings.import.maxOutputTokens}
          />
        </div>
        <div class="field">
          <label for="batch-chapters">每批章数</label>
          <input
            id="batch-chapters"
            class="input mono"
            type="number"
            min="1"
            max="50"
            step="1"
            bind:value={settings.import.batchChapters}
          />
        </div>
      </div>

      <div class="field-row">
        <div class="field">
          <label for="max-settings-chars">设定集字数上限</label>
          <input
            id="max-settings-chars"
            class="input mono"
            type="number"
            min="5000"
            max="10000000"
            step="5000"
            bind:value={settings.import.maxSettingsChars}
          />
        </div>
        <div class="field">
          <label for="max-file-mb">单文件上限（MB）</label>
          <input
            id="max-file-mb"
            class="input mono"
            type="number"
            min="1"
            max="4096"
            step="1"
            bind:value={settings.import.maxFileMb}
          />
        </div>
      </div>

      <div class="field-row">
        <div class="field">
          <label for="max-files">一次文件数上限</label>
          <input
            id="max-files"
            class="input mono"
            type="number"
            min="1"
            max="10000"
            step="1"
            bind:value={settings.import.maxFiles}
          />
        </div>
        <div class="field">
          <label for="max-split-files">Agent 切章文件上限</label>
          <input
            id="max-split-files"
            class="input mono"
            type="number"
            min="1"
            max="500"
            step="1"
            bind:value={settings.import.maxSplitFiles}
          />
        </div>
      </div>

      <div class="field">
        <label for="import-thinking">导入思考强度</label>
        <select id="import-thinking" class="input" bind:value={settings.import.thinking}>
          <option value="auto">跟随各 Agent 设置</option>
          {#each thinkingOptions as option (option.value)}
            <option value={option.value}>{option.label} · {option.hint}</option>
          {/each}
        </select>
        <span class="hint">选 auto 时跟随各 Agent 自己的强度；其它选项会统一覆盖 Librarian / Editor / ImportExtract / Reconcile。</span>
      </div>

      <div class="field">
        <span class="field-label">思维链</span>
        <label class="check-row">
          <input type="checkbox" bind:checked={settings.import.showThinking} />
          <span>
            在导入页显示 Agent 的思考过程与工具动作
            <em>关闭后仍会显示进度、心跳和工具调用，只是不展示模型 reasoning。</em>
          </span>
        </label>
      </div>

      <p class="hint">
        角色设定写得多，或开启思考后正文被截断，就把输出 token 上限调高（最高 131072）；
        最终仍受模型自身的上下文/输出上限约束。
      </p>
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
        <input id="hook-overdue" class="input mono" type="number" min="1" max="500" step="1" bind:value={settings.audit.hookOverdueThreshold} />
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
        <button class="btn btn-sm" type="button" disabled={exportingAll} onclick={exportAll}>
          <Icon name="download" size={14} />
          {exportingAll ? '正在打包' : '导出全部世界'}
        </button>
        <button class="btn btn-sm btn-danger" type="button" onclick={clearAll}>
          <Icon name="trash" size={14} />
          {confirmingClear ? '再次点击确认清空' : '清空所有世界'}
        </button>
      </div>
      <p class="hint">导入在世界书架「导入世界」；单座世界的导出在世界页。备份是 JSON，包含章节、设定、问题与对话。</p>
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

<BackupSheet
  open={exportOpen}
  title="导出全部世界"
  filename={exportName}
  json={exportJson}
  onclose={() => (exportOpen = false)}
/>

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

  .probe-steps {
    margin: 12px 0 0;
    padding: 0;
    list-style: none;
    border-top: 1px solid var(--hairline);
  }

  .probe-step {
    display: grid;
    grid-template-columns: 12px 1fr auto;
    column-gap: 8px;
    row-gap: 2px;
    padding: 8px 2px;
    border-bottom: 1px solid var(--hairline);
    font-family: var(--sans);
    font-size: 11px;
    color: var(--ink-2);
  }

  .probe-step[data-state='skip'],
  .probe-step[data-state='pending'] {
    opacity: 0.55;
  }

  .probe-dot {
    width: 6px;
    height: 6px;
    margin-top: 5px;
    border: 1px solid var(--hairline-strong);
    border-radius: 50%;
  }

  .probe-step[data-state='running'] .probe-dot {
    border-color: var(--ochre);
    background: var(--ochre);
    animation: probe-pulse 1s infinite;
  }

  .probe-step[data-state='ok'] .probe-dot {
    border-color: var(--moss);
    background: var(--moss);
  }

  .probe-step[data-state='warn'] .probe-dot {
    border-color: var(--ochre);
    background: var(--ochre);
  }

  .probe-step[data-state='fail'] .probe-dot {
    border-color: var(--cinnabar);
    background: var(--cinnabar);
  }

  .probe-step-meta {
    align-self: center;
    font-family: var(--mono);
    font-size: 9.5px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .probe-step-detail {
    grid-column: 2 / -1;
    font-size: 9.5px;
    line-height: 1.65;
    color: var(--ink-3);
    word-break: break-word;
  }

  .probe-step[data-state='fail'] .probe-step-detail {
    color: var(--cinnabar);
  }

  @keyframes probe-pulse {
    50% {
      opacity: 0.25;
    }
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

  .field-row.triple {
    grid-template-columns: repeat(3, 1fr);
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

  .check-row {
    display: flex;
    align-items: flex-start;
    gap: 9px;
    padding: 9px 11px;
    border: 1px solid var(--hairline);
    border-radius: 2px;
    cursor: pointer;
    font-family: var(--sans);
    font-size: 12px;
    line-height: 1.7;
    color: var(--ink);
  }

  .check-row input {
    margin-top: 3px;
    accent-color: var(--cinnabar);
  }

  .check-row em {
    display: block;
    margin-top: 2px;
    font-style: normal;
    font-size: 10px;
    line-height: 1.7;
    color: var(--ink-3);
  }

  .agent-note {
    margin: 0 0 12px;
    font-size: 11.5px;
    line-height: 1.8;
    color: var(--ink-2);
    padding: 9px 11px;
    border-left: 2px solid rgba(166, 61, 47, 0.4);
    background: rgba(166, 61, 47, 0.04);
  }

  .agent-list {
    border-top: 1px solid var(--hairline);
  }

  .agent-item {
    border-bottom: 1px solid var(--hairline);
  }

  .agent-summary {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 10px 2px;
    cursor: pointer;
    list-style: none;
  }

  .agent-summary::-webkit-details-marker {
    display: none;
  }

  .agent-summary::before {
    content: '+';
    font-family: var(--mono);
    font-size: 12px;
    color: var(--ink-3);
    width: 12px;
    flex: none;
  }

  .agent-item[open] > .agent-summary::before {
    content: '−';
  }

  .agent-id {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-width: 0;
    flex: 1;
  }

  .agent-name {
    font-family: var(--serif);
    font-size: 14px;
    letter-spacing: 0.04em;
  }

  .agent-role-label {
    font-family: var(--sans);
    font-size: 10px;
    letter-spacing: 0.08em;
    color: var(--ink-3);
  }

  .agent-think-chip {
    flex: none;
    font-family: var(--sans);
    font-size: 9.5px;
    letter-spacing: 0.06em;
    color: var(--cinnabar);
    border: 1px solid rgba(166, 61, 47, 0.32);
    background: var(--cinnabar-soft);
    border-radius: 2px;
    padding: 1px 7px;
  }

  .agent-rust {
    flex: none;
    font-family: var(--sans);
    font-size: 9.5px;
    color: var(--ink-3);
  }

  .agent-editor {
    padding: 4px 2px 16px 14px;
  }

  .think-grid {
    display: grid;
    grid-template-columns: repeat(5, 1fr);
    gap: 5px;
  }

  .think-btn {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 7px 5px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: transparent;
    cursor: pointer;
    text-align: center;
    transition: all 0.18s var(--ease);
  }

  .think-btn.chosen {
    border-color: rgba(166, 61, 47, 0.45);
    background: var(--cinnabar-soft);
  }

  .think-label {
    font-family: var(--sans);
    font-size: 11.5px;
    color: var(--ink);
  }

  .think-btn.chosen .think-label {
    color: var(--cinnabar);
  }

  .think-hint {
    font-family: var(--sans);
    font-size: 8.5px;
    color: var(--ink-3);
    line-height: 1.3;
  }

  .prompt-input {
    width: 100%;
    box-sizing: border-box;
    padding: 9px 10px;
    border: 1px solid var(--hairline-strong);
    border-radius: 2px;
    background: var(--paper-card);
    color: var(--ink);
    font-family: var(--mono);
    font-size: 10.5px;
    line-height: 1.7;
    resize: vertical;
  }

  .prompt-input:focus {
    outline: none;
    border-color: rgba(166, 61, 47, 0.5);
  }

  .prompt-actions {
    display: flex;
    gap: 6px;
    margin-top: 7px;
    flex-wrap: wrap;
  }

  .default-prompt {
    margin-top: 8px;
  }

  .default-prompt summary {
    font-family: var(--sans);
    font-size: 10px;
    color: var(--ink-3);
    cursor: pointer;
  }

  .default-prompt pre {
    margin: 7px 0 0;
    padding: 9px 10px;
    max-height: 220px;
    overflow: auto;
    border: 1px solid var(--hairline);
    background: rgba(27, 26, 23, 0.03);
    font-family: var(--mono);
    font-size: 10px;
    line-height: 1.7;
    color: var(--ink-2);
    white-space: pre-wrap;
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
