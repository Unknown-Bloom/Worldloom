export interface ToastItem {
  id: number;
  text: string;
  tone: 'ink' | 'error';
}

export const toastState = $state<{ items: ToastItem[] }>({ items: [] });

let seq = 0;

export function toast(text: string, tone: 'ink' | 'error' = 'ink', ms = 2400): void {
  const id = ++seq;
  toastState.items = [...toastState.items, { id, text, tone }];
  setTimeout(() => {
    toastState.items = toastState.items.filter((t) => t.id !== id);
  }, ms);
}
