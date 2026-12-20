import { App as AntApp, Avatar, Button, Tooltip } from 'antd'
import {
  CloudDownloadOutlined,
  HistoryOutlined,
  MoonOutlined,
  SettingOutlined,
  SunOutlined,
  UnorderedListOutlined,
  UserOutlined,
} from '@ant-design/icons'
import { Suspense, lazy, useCallback, useEffect, useMemo, useState, type ReactNode } from 'react'
import { api } from './api'
import type { Account, Settings, TaskView } from './types'
import { useTheme } from './theme'
import { panMeta } from './util'

const Home = lazy(() => import('./pages/Home'))
const Tasks = lazy(() => import('./pages/Tasks'))
const History = lazy(() => import('./pages/History'))
const Accounts = lazy(() => import('./pages/Accounts'))
const SettingsPage = lazy(() => import('./pages/Settings'))

const defaultSettings: Settings = {
  conns: { quark: 64, uc: 48, aliyun: 24 },
  storage: 'auto',
  default_dir: '',
  theme: 'auto',
}

const pages: Record<string, { title: string; desc: string; icon: ReactNode }> = {
  home: {
    title: '解析下载',
    desc: '粘贴分享链接，选好文件，直接下载到 NAS',
    icon: <CloudDownloadOutlined />,
  },
  tasks: {
    title: '下载任务',
    desc: '多连接分片、断点续传与边下边播',
    icon: <UnorderedListOutlined />,
  },
  history: { title: '下载历史', desc: '已经完成的文件', icon: <HistoryOutlined /> },
  accounts: { title: '网盘账号', desc: '导入 Cookie 或 refresh_token', icon: <UserOutlined /> },
  settings: { title: '设置', desc: '下载位置、并发、限速与外观', icon: <SettingOutlined /> },
}

export default function App() {
  const { message } = AntApp.useApp()
  const { mode, setTheme } = useTheme()
  const [page, setPage] = useState('home')
  const [accounts, setAccounts] = useState<Account[]>([])
  const [settings, setSettings] = useState<Settings>(defaultSettings)
  const [tasks, setTasks] = useState<TaskView[]>([])
  const [ready, setReady] = useState(false)
  const [version, setVersion] = useState('')

  const refreshAccounts = useCallback(async () => {
    try {
      setAccounts(await api.accounts())
    } catch (e) {
      message.error(String((e as Error).message))
    }
  }, [message])

  const refreshTasks = useCallback(async () => {
    try {
      setTasks(await api.tasks())
    } catch {
      /* 轮询失败静默 */
    }
  }, [])

  useEffect(() => {
    let mounted = true
    ;(async () => {
      try {
        const b = await api.bootstrap()
        if (!mounted) return
        setAccounts(b.accounts)
        setTasks(b.tasks)
        setSettings({ ...defaultSettings, ...b.settings })
        if (b.settings.theme && b.settings.theme !== 'auto') {
          setTheme(b.settings.theme as 'light' | 'dark')
        }
        const m = await api.meta()
        if (mounted) setVersion(m.version)
      } catch (e) {
        message.error(`连接后端失败：${(e as Error).message}`)
      } finally {
        if (mounted) setReady(true)
      }
    })()
    return () => {
      mounted = false
    }
  }, [message, setTheme])

  useEffect(() => {
    const timer = setInterval(() => {
      if (document.visibilityState === 'visible') void refreshTasks()
    }, 1500)
    return () => clearInterval(timer)
  }, [refreshTasks])

  const activeCount = useMemo(
    () => tasks.filter((t) => t.status === 'running' || t.status === 'queued').length,
    [tasks],
  )
  const accountByPan = useMemo(() => {
    const m: Record<string, Account | undefined> = {}
    for (const a of accounts) if (!m[a.pan]) m[a.pan] = a
    return m
  }, [accounts])

  const onSettingsSaved = (s: Settings) => {
    setSettings(s)
    if (s.theme && s.theme !== settings.theme) setTheme(s.theme as 'light' | 'dark')
  }

  const nav = (key: string) => ({
    'aria-current': page === key ? ('page' as const) : undefined,
  })

  const iconUrl = `${import.meta.env.BASE_URL || '/'}icon.png`.replace('//icon', '/icon')

  const meta = pages[page]

  return (
    <div className="app-split">
      <aside className="sidebar">
        <div className="brand">
          <img src={iconUrl} alt="" />
          <div>
            <div className="name">鸽子下载</div>
            <div className="sub">三网盘 · 飞牛 fnOS</div>
          </div>
        </div>

        {(['home', 'tasks', 'history', 'accounts', 'settings'] as const).map((key) => (
          <button key={key} className="nav-item" onClick={() => setPage(key)} {...nav(key)}>
            {pages[key].icon}
            <span>{pages[key].title}</span>
            {key === 'tasks' && activeCount > 0 && <span className="nav-count">{activeCount}</span>}
          </button>
        ))}

        <div className="side-status">
          {(['quark', 'uc', 'aliyun'] as const).map((pan) => {
            const acc = accountByPan[pan]
            return (
              <div className="row-mini" key={pan}>
                <span className={`dot ${acc ? 'on' : ''}`} />
                <span style={{ flex: 1 }}>{panMeta[pan].label}</span>
                <span>{acc ? '已登录' : '未登录'}</span>
              </div>
            )
          })}
        </div>
        <div className="side-version">v{version || '—'} · AGPL-3.0</div>
      </aside>

      <div className="main">
        <header className="toolbar">
          <div className="tb-title">{meta.title}</div>
          <div className="tb-actions">
            {activeCount > 0 && <span className="pill blue">{activeCount} 个下载中</span>}
            <Tooltip title={mode === 'dark' ? '切换为浅色' : '切换为深色'}>
              <Button
                type="text"
                shape="circle"
                icon={mode === 'dark' ? <SunOutlined /> : <MoonOutlined />}
                onClick={async () => {
                  const next = mode === 'dark' ? 'light' : 'dark'
                  setTheme(next)
                  try {
                    const saved = await api.saveSettings({ ...settings, theme: next })
                    setSettings(saved)
                  } catch {
                    /* 忽略 */
                  }
                }}
              />
            </Tooltip>
            <Avatar size={28} src={accounts[0]?.avatar || undefined} style={{ background: 'var(--fill)' }}>
              {accounts[0]?.name?.slice(0, 1) || <UserOutlined />}
            </Avatar>
          </div>
        </header>

        <main className="page">
          <h1 className="large-title">{meta.title}</h1>
          <div className="page-sub">{meta.desc}</div>
          <Suspense
            fallback={<div style={{ padding: 40, textAlign: 'center', color: 'var(--label-2)' }}>加载中…</div>}
          >
            {!ready ? (
              <div style={{ padding: 40, textAlign: 'center', color: 'var(--label-2)' }}>
                正在连接后端…
              </div>
            ) : page === 'home' ? (
              <Home
                accounts={accounts}
                settings={settings}
                onTasksCreated={refreshTasks}
                goAccounts={() => setPage('accounts')}
                goTasks={() => setPage('tasks')}
              />
            ) : page === 'tasks' ? (
              <Tasks
                tasks={tasks}
                onChanged={refreshTasks}
                goAccounts={() => setPage('accounts')}
                goHome={() => setPage('home')}
              />
            ) : page === 'history' ? (
              <History />
            ) : page === 'accounts' ? (
              <Accounts accounts={accounts} onChanged={refreshAccounts} />
            ) : (
              <SettingsPage settings={settings} onSaved={onSettingsSaved} />
            )}
          </Suspense>
        </main>
      </div>

      <nav className="tabbar">
        {(['home', 'tasks', 'history', 'accounts', 'settings'] as const).map((key) => (
          <button key={key} onClick={() => setPage(key)} {...nav(key)}>
            {pages[key].icon}
            <span>{pages[key].title}</span>
          </button>
        ))}
      </nav>
    </div>
  )
}
