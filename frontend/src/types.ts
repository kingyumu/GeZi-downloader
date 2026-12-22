export type PanKind = 'quark' | 'uc' | 'aliyun'

export interface Account {
  id: string
  pan: PanKind
  name: string
  avatar: string
  updated_at: number
}

export interface FileEntry {
  fid: string
  name: string
  size: number
  is_dir: boolean
  token: string
  updated_at: number
}

export interface TaskView {
  id: string
  pan: PanKind
  name: string
  status: 'queued' | 'running' | 'paused' | 'done' | 'failed' | 'canceled'
  total: number
  done: number
  speed: number
  error: string
  dest_path: string
  created_at: number
  finished_at: number
  conns: number
  storage: 'auto' | 'shared' | 'sequential'
  chunks_total: number
  chunks_done: number
  can_play: boolean
  skipped: boolean
}

export interface ExistingFile {
  name: string
  local_size: number
  remote_size: number
  same_size: boolean
  path: string
}

export type OnExists = 'auto' | 'skip' | 'overwrite' | 'rename'

export interface HistoryRow {
  id: string
  pan: PanKind
  name: string
  size: number
  path: string
  finished_at: number
}

export interface Settings {
  conns: Record<string, number>
  storage: 'auto' | 'shared' | 'sequential'
  default_dir: string
  theme: 'auto' | 'light' | 'dark'
  default_accounts?: Record<string, string>
  max_speed_kbps?: number
  aliyun_transfer?: boolean
}

export interface Favorite {
  id: string
  url: string
  title: string
  created_at: number
}

export interface ParseResult {
  share_key: string
  pan: PanKind
  pan_label: string
  share_id: string
  entries: FileEntry[]
  total: number
  passcode_required: boolean
  dir_fid: string
}

export interface DirEntry {
  name: string
  path: string
  is_dir: boolean
}
