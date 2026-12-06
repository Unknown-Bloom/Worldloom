/**
 * 前端与 Rust 的唯一通道。
 * - Tauri 环境：动态加载 @tauri-apps/api
 * - 浏览器：走 src/lib/demo 的 fixtures + 内存状态，完整演示全部页面
 */

export const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export type UnlistenFn = () => void;

/**
 * 把 invoke 抛出的东西变成一句话。
 *
 * Tauri 拒绝的值有两种：命令返回的 AppError 对象 `{code, message, detail}`，
 * 以及参数校验失败时的字符串。直接 `(e as Error).message` 在字符串上会得到
 * undefined，日志里就只剩「保存失败：undefined」。
 */
export function errorText(error: unknown): string {
  if (typeof error === 'string') return error.trim() || '未知错误';
  if (error instanceof Error) return error.message;
  if (error && typeof error === 'object') {
    const e = error as { message?: unknown; detail?: unknown };
    const message = typeof e.message === 'string' ? e.message : '';
    const detail = typeof e.detail === 'string' ? e.detail : '';
    if (message && detail) return `${message}：${detail}`;
    const text = message || detail;
    if (text) return text;
    try {
      return JSON.stringify(error);
    } catch {
      return '未知错误';
    }
  }
  return String(error ?? '未知错误');
}

export async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauri) {
    const core = await import('@tauri-apps/api/core');
    return core.invoke<T>(cmd, args);
  }
  const demo = await import('./demo');
  return (await demo.demoInvoke(cmd, args ?? {})) as T;
}

export async function listen<T = unknown>(
  event: string,
  cb: (payload: T) => void
): Promise<UnlistenFn> {
  if (isTauri) {
    const api = await import('@tauri-apps/api/event');
    return api.listen<T>(event, (e) => cb(e.payload));
  }
  const demo = await import('./demo');
  return demo.demoListen(event, (payload) => cb(payload as T));
}
