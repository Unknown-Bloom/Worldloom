/**
 * 从书架「新建世界」跳到导入页时，临时携带用户刚选的文件。
 *
 * 不放进 localStorage：这些是几十兆的 base64，浏览器的配额撑不住，
 * 而这一跳发生在同一个应用进程里，模块级变量足够。
 */

import { isTauri, invoke } from './bridge';
import type { Settings } from './types';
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
export async function pickAndroidFolder(): Promise<PendingFile[] | null> {
  const fs = await import('tauri-plugin-android-fs-api');
  const picked = await fs.showOpenDirPicker();
  if (!picked) return null;
  const dir = normalizeFsUri(picked);
  if (!dir) throw new Error('系统选择器没有返回可用的目录 URI');
  // 部分机型在 Activity 返回后授权还没落稳，等一拍再读；同时持久化一次授权。
  await new Promise((resolve) => setTimeout(resolve, 80));
  await fs.persistPickerUriPermission(dir).catch(() => undefined);
  const root = await fs.getName(dir).catch(() => '');
  const settings = await invoke<Settings>('settings_get').catch(() => null);
  const limits = {
    maxFiles: settings?.import?.maxFiles ?? MAX_FILES,
    maxFileBytes: (settings?.import?.maxFileMb ?? 32) * 1024 * 1024
  };
  const out: PendingFile[] = [];
  const stats: ScanStats = { dirs: 0, files: 0, errors: [], names: [] };
  await walkAndroidDir(fs, dir, root, out, 0, stats, limits);
  if (out.length === 0) {
    const detail =
      stats.errors[0] ??
      `读到 ${stats.dirs} 个子目录、${stats.files} 个文件：${
        stats.names.slice(0, 6).join('、') || '目录为空'
      }`;
    throw new Error(detail);
  }
  return out;
}

type AndroidFsModule = typeof import('tauri-plugin-android-fs-api');

interface ScanStats {
  dirs: number;
  files: number;
  errors: string[];
  names: string[];
}

interface ScanLimits {
  maxFiles: number;
  maxFileBytes: number;
}

function normalizeFsUri(value: unknown): FsUri | null {
  if (!value || typeof value !== 'object') return null;
  const obj = value as { uri?: unknown };
  let candidate: FsUri | null = null;
  if (typeof obj.uri === 'string') {
    candidate = value as FsUri;
  } else if (obj.uri && typeof obj.uri === 'object') {
    // 不同版本/DTO 层可能把 FsUri 包一层，这里做个兼容。
    const inner = obj.uri as { uri?: unknown; documentTopTreeUri?: unknown };
    if (typeof inner.uri === 'string') candidate = inner as FsUri;
  }
  if (!candidate) return null;
  // 部分 provider 不返回 documentTopTreeUri，而插件内部会 `!!` 强解，
  // 直接导致 readDir 崩溃。这里从 document URI 反推出 tree URI 补上。
  if (!candidate.documentTopTreeUri && candidate.uri.startsWith('content://')) {
    const marker = candidate.uri.indexOf('/document/');
    candidate.documentTopTreeUri =
      marker > 0 ? candidate.uri.slice(0, marker) : candidate.uri;
  }
  return candidate;
}

async function walkAndroidDir(
  fs: AndroidFsModule,
  uri: FsUri,
  prefix: string,
  out: PendingFile[],
  depth: number,
  stats: ScanStats,
  limits: ScanLimits
): Promise<void> {
  if (depth > MAX_DEPTH || out.length >= limits.maxFiles) return;
  let entries: Awaited<ReturnType<AndroidFsModule['readDir']>>;
  try {
    const raw: unknown = await fs.readDir(uri);
    if (Array.isArray(raw)) {
      entries = raw as Awaited<ReturnType<AndroidFsModule['readDir']>>;
    } else {
      const wrapped = (raw as { entries?: unknown })?.entries;
      if (!Array.isArray(wrapped)) throw new Error('目录列表返回格式异常');
      entries = wrapped as Awaited<ReturnType<AndroidFsModule['readDir']>>;
    }
  } catch (error) {
    stats.errors.push(`读取「${prefix || '所选目录'}」失败：${String(error)}`);
    return;
  }
  for (const entry of entries) {
    if (out.length >= limits.maxFiles) return;
    const path = prefix ? `${prefix}/${entry.name}` : entry.name;
    const entryUri = normalizeFsUri(entry.uri);
    if (!entryUri) {
      stats.errors.push(`「${path}」没有可用的 URI`);
      continue;
    }
    const mime = (entry as { mimeType?: string }).mimeType;
    // 以「扩展名是否是我们支持的稿子」优先：部分 provider 的 MIME 不可靠，
    // 会把 .txt 也标成目录；只要名字像稿子，就按文件去读。
    const supportedName = SUPPORTED.test(entry.name);
    const isDir = !supportedName && (entry.type !== 'File' || !mime);
    if (isDir) {
      stats.dirs += 1;
      await walkAndroidDir(fs, entryUri, path, out, depth + 1, stats, limits);
      continue;
    }
    stats.files += 1;
    if (stats.names.length < 8) stats.names.push(entry.name);
    if (!SUPPORTED.test(entry.name)) continue;
    const byteLength = (entry as { byteLength?: number }).byteLength ?? 0;
    if (byteLength > limits.maxFileBytes) continue;
    try {
      // 不用 readFileAsBase64：v31 的 JS 绑定把原始响应再交给 TextDecoder，
      // 在 Android WebView 上会报 “parameter 1 is not of type ArrayBuffer”。
      // readFile 直接返回字节，自己转 base64 更稳。
      const raw = await fs.readFile(entryUri);
      const bytes =
        raw instanceof Uint8Array ? raw : new Uint8Array(raw as unknown as ArrayBuffer);
      out.push({ name: entry.name, relativePath: path, bytesBase64: bytesToBase64(bytes) });
    } catch (error) {
      stats.errors.push(`读取「${path}」失败：${String(error)}`);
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
