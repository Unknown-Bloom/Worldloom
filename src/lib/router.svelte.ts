export type RouteName =
  | 'shelf'
  | 'import'
  | 'world'
  | 'reader'
  | 'issues'
  | 'console'
  | 'settings';

export interface Route {
  name: RouteName;
  id?: string;
  idx?: number;
}

const FALLBACK: Route = { name: 'shelf' };

export function parseHash(raw: string): Route {
  const hash = (raw || '').replace(/^#/, '');
  const parts = hash.split('/').filter(Boolean);
  if (parts.length === 0) return FALLBACK;

  const [head, id, sub, sub2] = parts;
  switch (head) {
    case 'import':
      return id ? { name: 'import', id } : FALLBACK;
    case 'world':
      if (!id) return FALLBACK;
      if (sub === 'chapter' && sub2) {
        const idx = Number.parseInt(sub2, 10);
        return { name: 'reader', id, idx: Number.isFinite(idx) ? idx : 1 };
      }
      return { name: 'world', id };
    case 'issues':
      return id ? { name: 'issues', id } : FALLBACK;
    case 'console':
      return id ? { name: 'console', id } : FALLBACK;
    case 'settings':
      return { name: 'settings' };
    default:
      return FALLBACK;
  }
}

function currentHash(): string {
  if (typeof window === 'undefined') return '';
  return window.location.hash;
}

const initial = parseHash(currentHash());

/** 全局路由状态。hash 路由自己写，不引库。 */
export const nav = $state<{ route: Route; hash: string }>({
  route: initial,
  hash: currentHash() || '#/'
});

let installed = false;

export function installRouter(): void {
  if (installed || typeof window === 'undefined') return;
  installed = true;
  if (!window.location.hash) {
    window.history.replaceState(null, '', '#/');
    nav.hash = '#/';
    nav.route = FALLBACK;
  }
  window.addEventListener('hashchange', () => {
    nav.hash = currentHash();
    nav.route = parseHash(nav.hash);
    window.scrollTo({ top: 0, behavior: 'auto' });
  });
}

export function navigate(path: string, opts: { replace?: boolean } = {}): void {
  if (typeof window === 'undefined') return;
  const target = path.startsWith('#') ? path : `#${path.startsWith('/') ? path : `/${path}`}`;
  if (opts.replace) {
    window.history.replaceState(null, '', target);
    nav.hash = target;
    nav.route = parseHash(target);
    return;
  }
  if (window.location.hash === target) {
    nav.route = parseHash(target);
    return;
  }
  window.location.hash = target;
}

export function href(path: string): string {
  return path.startsWith('#') ? path : `#${path.startsWith('/') ? path : `/${path}`}`;
}
