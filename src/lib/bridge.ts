/**
 * 前端与 Rust 的唯一通道。
 * - Tauri 环境：动态加载 @tauri-apps/api
 * - 浏览器：走 src/lib/demo 的 fixtures + 内存状态，完整演示全部页面
 */

export const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export type UnlistenFn = () => void;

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
