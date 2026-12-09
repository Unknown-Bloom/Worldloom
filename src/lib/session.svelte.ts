const KEY = 'worldloom:lastWorld';

function stored(): string | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage.getItem(KEY);
  } catch {
    return null;
  }
}

export const session = $state<{ lastWorldId: string | null }>({
  lastWorldId: stored()
});

/** 记住最近进入的世界，底部「世界 / 问题 / 控制台」据此跳转。 */
export function rememberWorld(id: string): void {
  session.lastWorldId = id;
  try {
    localStorage.setItem(KEY, id);
  } catch {
    /* 隐私模式下忽略 */
  }
}

/** 世界被删除后忘掉它，底部导航不会再跳回一座不存在的世界。 */
export function forgetWorld(id: string): void {
  if (session.lastWorldId !== id) return;
  session.lastWorldId = null;
  try {
    localStorage.removeItem(KEY);
  } catch {
    /* 隐私模式下忽略 */
  }
}
