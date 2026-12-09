/**
 * 从书架「新建世界」跳到导入页时，临时携带用户刚选的文件。
 *
 * 不放进 localStorage：这些是几十兆的 base64，浏览器的配额撑不住，
 * 而这一跳发生在同一个应用进程里，模块级变量足够。
 */

import { isTauri } from './bridge';
import type { FsUri } from 'tauri-plugin-android-fs-api';

export interface PendingFile {
  name: string;
  relativePath: string;
  bytesBase64: string;
}

/** Android 的 WebView 不支持 webkitdirectory，需要走 SAF 目录选择器。 */
export function isAndroidApp(): boolean {
  return isTauri && typeof navigator !== 'undefined' && /Android/i.test(navigator.userAgent);
}

const MAX_FILES = 200;
const MAX_FILE_BYTES = 32 * 1024 * 1024;
const MAX_DEPTH = 6;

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

/**
 * Android 系统目录选择器（ACTION_OPEN_DOCUMENT_TREE）。
 *
 * 官方 dialog 插件在 Android 上明确不支持选文件夹，这里改用
 * tauri-plugin-android-fs 的 SAF API：先选目录，再递归读目录，
 * 把支持的文件读成 base64 交给现有导入管线。
 */
export async function pickAndroidFolder(): Promise<PendingFile[]> {
  const fs = await import('tauri-plugin-android-fs-api');
  const dir = await fs.showOpenDirPicker();
  if (!dir) return [];
  const root = await fs.getName(dir).catch(() => '');
  const out: PendingFile[] = [];
  await walkAndroidDir(fs, dir, root, out, 0);
  return out;
}

type AndroidFsModule = typeof import('tauri-plugin-android-fs-api');

async function walkAndroidDir(
  fs: AndroidFsModule,
  uri: FsUri,
  prefix: string,
  out: PendingFile[],
  depth: number
): Promise<void> {
  if (depth > MAX_DEPTH || out.length >= MAX_FILES) return;
  let entries: Awaited<ReturnType<AndroidFsModule['readDir']>>;
  try {
    entries = await fs.readDir(uri);
  } catch {
    // 某个子目录没有授权或 provider 不支持列举时，跳过它，不拖垮整次导入。
    return;
  }
  for (const entry of entries) {
    if (out.length >= MAX_FILES) return;
    const path = prefix ? `${prefix}/${entry.name}` : entry.name;
    if (entry.type === 'Dir') {
      await walkAndroidDir(fs, entry.uri, path, out, depth + 1);
      continue;
    }
    if (!SUPPORTED.test(entry.name) || entry.byteLength > MAX_FILE_BYTES) continue;
    try {
      const bytesBase64 = await fs.readFileAsBase64(entry.uri);
      out.push({ name: entry.name, relativePath: path, bytesBase64 });
    } catch {
      // 单个文件读不出来时跳过，让其余稿子继续导入。
    }
  }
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
