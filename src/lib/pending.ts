/**
 * 从书架「新建世界」跳到导入页时，临时携带用户刚选的文件。
 *
 * 不放进 localStorage：这些是几十兆的 base64，浏览器的配额撑不住，
 * 而这一跳发生在同一个应用进程里，模块级变量足够。
 */

export interface PendingFile {
  name: string;
  relativePath: string;
  bytesBase64: string;
}

interface PendingImport {
  worldId: string;
  files: PendingFile[];
  hint: string;
}

let pending: PendingImport | null = null;

export function stashPendingImport(worldId: string, files: PendingFile[], hint: string): void {
  pending = { worldId, files, hint };
}

/** 取走属于该世界的待导入文件；只允许消费一次。 */
export function takePendingImport(worldId: string): Omit<PendingImport, 'worldId'> | null {
  if (!pending || pending.worldId !== worldId) return null;
  const value = { files: pending.files, hint: pending.hint };
  pending = null;
  return value;
}

const SUPPORTED = /\.(txt|text|md|markdown|docx|epub)$/i;

/** 把 FileList 读成可穿过 IPC 的 base64；目录选择时保留相对路径。 */
export async function filesToPayload(list: FileList | File[]): Promise<PendingFile[]> {
  const files = Array.from(list).filter((file) => SUPPORTED.test(file.name));
  const out: PendingFile[] = [];
  for (const file of files) {
    const buffer = new Uint8Array(await file.arrayBuffer());
    const relativePath =
      (file as File & { webkitRelativePath?: string }).webkitRelativePath || file.name;
    out.push({
      name: file.name,
      relativePath,
      bytesBase64: bytesToBase64(buffer)
    });
  }
  return out;
}

/** 把用户直接粘贴的「编辑区」文字包装成一个虚拟草稿文件，走同一套分类与切章。 */
export function textToPendingFile(name: string, text: string): PendingFile {
  const bytes = new TextEncoder().encode(text);
  return {
    name,
    relativePath: `编辑区草稿/${name}`,
    bytesBase64: bytesToBase64(bytes)
  };
}

function bytesToBase64(bytes: Uint8Array): string {
  const chunk = 0x8000;
  let binary = '';
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

/**
 * 标签输入：允许用「+」「、」「,」「空格」分隔的复合类型。
 * 例如「硬科幻 + BL + 群像」会拆成三个标签。
 */
export function parseTags(raw: string): string[] {
  const out: string[] = [];
  for (const part of raw.split(/[,，、;；|+·／/\s]+/)) {
    const tag = part.trim().replace(/^#/, '').slice(0, 16);
    if (tag && !out.includes(tag)) out.push(tag);
  }
  return out.slice(0, 8);
}
