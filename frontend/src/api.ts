import type {
  Account,
  DirEntry,
  FileEntry,
  HistoryRow,
  ParseResult,
  Settings,
  TaskView,
} from './types'

const base = (import.meta.env.BASE_URL || '/').replace(/\/$/, '')

export class ApiError extends Error {
  code: string
  constructor(message: string, code = 'error') {
    super(message)
    this.code = code
  }
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(`${base}${path}`, {
    credentials: 'include',
    headers: { 'Content-Type': 'application/json', ...(init?.headers || {}) },
    ...init,
  })
  const text = await res.text()
  let data: unknown = null
  try {
    data = text ? JSON.parse(text) : null
  } catch {
    if (!res.ok) throw new ApiError(text || `请求失败（HTTP ${res.status}）`)
    throw new ApiError('服务端返回了无法解析的内容')
  }
  if (!res.ok) {
    const obj = data as { msg?: string; message?: string; code?: string }
    throw new ApiError(obj?.msg || obj?.message || `请求失败（HTTP ${res.status}）`, obj?.code)
  }
  return data as T
}

export const api = {
  bootstrap: () =>
    request<{
      user: { uid: number; name: string; is_admin: boolean }
      settings: Settings
      accounts: Account[]
      tasks: TaskView[]
    }>('/api/bootstrap'),

  accounts: () => request<Account[]>('/api/accounts'),
  addAccount: (body: {
    pan: string
    cookie?: string
    refresh_token?: string
    access_token?: string
    name?: string
  }) => request<Account>('/api/accounts', { method: 'POST', body: JSON.stringify(body) }),
  deleteAccount: (id: string) =>
    request<{ ok: boolean }>(`/api/accounts/${id}`, { method: 'DELETE' }),
  checkAccount: (id: string) =>
    request<{ ok: boolean; name: string }>(`/api/accounts/${id}/check`, { method: 'POST' }),
  setDefaultAccount: (id: string) =>
    request<{ ok: boolean; id: string }>(`/api/accounts/${id}/default`, { method: 'POST' }),

  parse: (input: string) =>
    request<ParseResult>('/api/shares/parse', {
      method: 'POST',
      body: JSON.stringify({ input }),
    }),
  entries: (key: string, dir: string, page = 1, size = 200) =>
    request<{ entries: FileEntry[]; total: number; page: number; size: number }>(
      `/api/shares/${key}/entries?dir=${encodeURIComponent(dir)}&page=${page}&size=${size}`,
    ),

  tasks: () => request<TaskView[]>('/api/tasks'),
  checkExisting: (body: { files: FileEntry[]; dest_dir?: string }) =>
    request<{ existing: import('./types').ExistingFile[]; need_bytes: number }>(
      '/api/tasks/check-existing',
      { method: 'POST', body: JSON.stringify(body) },
    ),
  createTasks: (body: {
    share_key: string
    files: FileEntry[]
    dest_dir?: string
    conns?: number
    storage?: string
    force?: boolean
    on_exists?: import('./types').OnExists
  }) => request<{ tasks: TaskView[] }>('/api/tasks', { method: 'POST', body: JSON.stringify(body) }),
  pause: (id: string) => request<{ ok: boolean }>(`/api/tasks/${id}/pause`, { method: 'POST' }),
  resume: (id: string) => request<{ ok: boolean }>(`/api/tasks/${id}/resume`, { method: 'POST' }),
  removeTask: (id: string, deleteFile = false) =>
    request<{ ok: boolean }>(`/api/tasks/${id}?delete_file=${deleteFile}`, { method: 'DELETE' }),
  linksText: (id: string, fmt: string) =>
    fetch(`${base}/api/tasks/${id}/links?fmt=${fmt}`, { credentials: 'include' }).then((r) => r.text()),
  streamUrl: (id: string) => `${base}/api/tasks/${id}/stream`,

  settings: () => request<Settings>('/api/settings'),
  saveSettings: (s: Settings) =>
    request<Settings>('/api/settings', { method: 'PUT', body: JSON.stringify(s) }),

  history: () => request<HistoryRow[]>('/api/history'),
  clearHistory: () => request<{ ok: boolean }>('/api/history', { method: 'DELETE' }),
  deleteHistory: (id: string) =>
    request<{ ok: boolean }>(`/api/history/${id}`, { method: 'DELETE' }),

  dirs: (path = '') =>
    request<{ path: string; parent: string; entries: DirEntry[]; default: string }>(
      `/api/dirs?path=${encodeURIComponent(path)}`,
    ),

  diagUrl: () => `${base}/api/diag`,
  favorites: () => request<import('./types').Favorite[]>('/api/favorites'),
  addFavorite: (url: string, title = '') =>
    request<{ ok: boolean; id: string }>('/api/favorites', {
      method: 'POST',
      body: JSON.stringify({ url, title }),
    }),
  deleteFavorite: (id: string) =>
    request<{ ok: boolean }>(`/api/favorites/${id}`, { method: 'DELETE' }),
  meta: () =>
    request<{ version: string; app_name: string; fnos: boolean; max_conns: number }>('/api/meta'),
}
