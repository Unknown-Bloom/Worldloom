import type { ChapterStatus, EntityKind, FactType, HookStatus, IssueSeverity } from './types';

export const ENTITY_KINDS: { key: EntityKind; label: string }[] = [
  { key: 'character', label: '角色' },
  { key: 'location', label: '地点' },
  { key: 'faction', label: '势力' },
  { key: 'item', label: '物品' },
  { key: 'concept', label: '概念' }
];

export function kindLabel(kind: EntityKind): string {
  return ENTITY_KINDS.find((k) => k.key === kind)?.label ?? kind;
}

export function factTypeLabel(t: FactType): string {
  return t === 'canon' ? '正典' : t === 'derived' ? '推导' : '传闻';
}

export function hookStatusLabel(s: HookStatus): string {
  switch (s) {
    case 'open':
      return '未启';
    case 'progressing':
      return '推进中';
    case 'deferred':
      return '已推迟';
    case 'resolved':
      return '已回收';
    default:
      return '已替代';
  }
}

export function severityLabel(s: IssueSeverity): string {
  switch (s) {
    case 'blocker':
      return '阻断';
    case 'major':
      return '待确认';
    case 'minor':
      return '次要';
    default:
      return '存疑';
  }
}

export function chapterStatusLabel(s: ChapterStatus): string {
  switch (s) {
    case 'generating':
      return '正在写';
    case 'draft':
      return '草稿';
    case 'imported':
      return '已导入';
    default:
      return '定稿';
  }
}

export function autonomyLabel(a: string): string {
  return a === 'confirm' ? '逐章确认' : a === 'auto' ? '全自动' : '半自动';
}

export function factRange(from: number, until: number | null): string {
  return until === null ? `第${from}章–当前` : `第${from}章–第${until}章`;
}

export function relTime(iso: string): string {
  const t = new Date(iso).getTime();
  if (!Number.isFinite(t)) return '刚刚';
  const diff = Math.max(0, Date.now() - t);
  const min = Math.floor(diff / 60000);
  if (min < 2) return '刚刚';
  if (min < 60) return `${min} 分钟前`;
  const hours = Math.floor(min / 60);
  if (hours < 24) return `${hours} 小时前`;
  const days = Math.floor(hours / 24);
  if (days < 30) return `${days} 天前`;
  return new Date(iso).toLocaleDateString('zh-CN', { month: 'numeric', day: 'numeric' });
}

export function fmtCny(n: number): string {
  return `¥${n.toFixed(2)}`;
}

export function fmtWords(n: number): string {
  if (n >= 10000) return `${(n / 10000).toFixed(1)} 万字`;
  return `${n.toLocaleString('zh-CN')} 字`;
}

export function fmtNum(n: number): string {
  return n.toLocaleString('zh-CN');
}

export function clamp(n: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, n));
}

/**
 * Agent 代号 → 界面显示名。
 *
 * 后端日志里是引擎键（`archivist`），演示数据是首字母大写（`Archivist`），
 * 界面统一按同一张表渲染，避免同一个角色出现两种写法。
 */
const AGENT_NAMES: Record<string, string> = {
  producer: 'Producer',
  producer_review: 'Producer · 终审',
  worldsmith: 'Worldsmith',
  architect: 'Architect',
  casting: 'Casting',
  showrunner: 'Showrunner',
  actor: 'Actor',
  arbiter: 'Arbiter',
  writer: 'Writer',
  critic: 'Critic',
  auditor: 'Auditor',
  advocate: 'Advocate',
  archivist: 'Archivist',
  judge: 'Judge',
  reconcile: 'Reconcile',
  import: 'Import'
};

/** 思考强度 → 界面文案。 */
export function thinkingLabel(value: string): string {
  switch (value) {
    case 'off':
      return '关闭';
    case 'low':
      return '低';
    case 'medium':
      return '中';
    case 'high':
      return '高';
    case 'max':
      return '极限';
    default:
      return '默认';
  }
}

export function agentName(key: string): string {
  const k = key.trim();
  return AGENT_NAMES[k.toLowerCase()] ?? k;
}
