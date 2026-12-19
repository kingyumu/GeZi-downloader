import {
  App as AntApp,
  Avatar,
  Badge,
  Button,
  Divider,
  Grid,
  Layout,
  Menu,
  Tag,
  Tooltip,
} from 'antd'
import {
  CloudDownloadOutlined,
  HistoryOutlined,
  MoonOutlined,
  SettingOutlined,
  SunOutlined,
  UnorderedListOutlined,
  UserOutlined,
} from '@ant-design/icons'
import { Suspense, lazy, useCallback, useEffect, useMemo, useState } from 'react'
import { api } from './api'
import type { Account, Settings, TaskView } from './types'
import { useTheme } from './theme'
import { panMeta } from './util'
const Home = lazy(() => import('./pages/Home'))
const Tasks = lazy(() => import('./pages/Tasks'))
const History = lazy(() => import('./pages/History'))
const Accounts = lazy(() => import('./pages/Accounts'))
const SettingsPage = lazy(() => import('./pages/Settings'))

const { Header, Sider, Content } = Layout
const { useBreakpoint } = Grid

const defaultSettings: Settings = {
  conns: { quark: 64, uc: 48, aliyun: 24 },
  storage: 'shared',
  default_dir: '',
  theme: 'auto',
}

const pageMeta: Record<string, { title: string; desc: string }> = {
  home: { title: '解析下载', desc: '粘贴夸克 / UC / 阿里云盘分享链接，直接下载到 NAS' },
  tasks: { title: '下载任务', desc: '多连接分片下载，支持暂停、续传与边下边播' },
  history: { title: '下载历史', desc: '已完成的文件都在这里' },
  accounts: { title: '网盘账号', desc: '导入 Cookie 或 refresh_token，支持多账号' },
  settings: { title: '设置', desc: '连接数、落盘方式与默认下载目录' },
}

export default function App() {
  const { message } = AntApp.useApp()
  const { mode, setTheme } = useTheme()
  const screens = useBreakpoint()
  const [page, setPage] = useState('home')
  const [accounts, setAccounts] = useState<Account[]>([])
  const [settings, setSettings] = useState<Settings>(defaultSettings)
  const [tasks, setTasks] = useState<TaskView[]>([])
  const [ready, setReady] = useState(false)
  const [version, setVersion] = useState('')
  const [collapsed, setCollapsed] = useState(false)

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

  // 任务进度轮询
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

  const menuItems = [
    { key: 'home', icon: <CloudDownloadOutlined />, label: '解析下载' },
    {
      key: 'tasks',
      icon: <UnorderedListOutlined />,
      label: (
        <span>
          下载任务
          {activeCount > 0 && (
            <Badge count={activeCount} size="small" style={{ marginLeft: 8, boxShadow: 'none' }} />
          )}
        </span>
      ),
    },
    { key: 'history', icon: <HistoryOutlined />, label: '下载历史' },
    { key: 'accounts', icon: <UserOutlined />, label: '网盘账号' },
    { key: 'settings', icon: <SettingOutlined />, label: '设置' },
  ]

  const isMobile = !screens.lg
  const meta = pageMeta[page]

  return (
    <Layout style={{ minHeight: '100vh' }} hasSider={!isMobile}>
      <Sider
        width={224}
        theme={mode === 'dark' ? 'dark' : 'light'}
        breakpoint="lg"
        collapsedWidth={0}
        collapsed={isMobile ? collapsed : false}
        onBreakpoint={(broken) => setCollapsed(broken)}
        style={{
          borderRight: mode === 'dark' ? '1px solid #23262e' : '1px solid #ececf3',
          position: isMobile ? 'fixed' : 'relative',
          height: '100vh',
          left: 0,
          top: 0,
          zIndex: 20,
          overflow: 'auto',
        }}
      >
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: 12,
            padding: '22px 20px 18px',
          }}
        >
          <div
            style={{
              width: 38,
              height: 38,
              borderRadius: 12,
              background:
                'linear-gradient(135deg, #5B5BD6 0%, #7C6BFF 55%, #9F7BFF 100%)',
              color: '#fff',
              display: 'grid',
              placeItems: 'center',
              fontWeight: 700,
              fontSize: 18,
              boxShadow: '0 8px 18px -8px rgba(91,91,214,0.8)',
            }}
          >
            鸽
          </div>
          <div style={{ lineHeight: 1.2 }}>
            <div style={{ fontWeight: 650, fontSize: 15 }}>鸽子下载</div>
            <div style={{ fontSize: 11, opacity: 0.55 }}>GeZi · fnOS</div>
          </div>
        </div>

        <Menu
          mode="inline"
          selectedKeys={[page]}
          items={menuItems}
          onClick={(e) => {
            setPage(e.key)
            if (isMobile) setCollapsed(true)
          }}
          style={{ borderInlineEnd: 'none', background: 'transparent' }}
        />

        {!isMobile && (
          <>
            <Divider style={{ margin: '14px 16px' }} />
            <div
              style={{
                padding: '0 14px',
                display: 'flex',
                flexDirection: 'column',
                gap: 4,
              }}
            >
              {(['quark', 'uc', 'aliyun'] as const).map((pan) => {
                const acc = accountByPan[pan]
                return (
                  <Tooltip
                    key={pan}
                    title={acc ? `${panMeta[pan].label}：${acc.name}` : `${panMeta[pan].label}：未登录`}
                  >
                    <div
                      style={{
                        display: 'flex',
                        alignItems: 'center',
                        gap: 8,
                        padding: '6px 8px',
                        borderRadius: 8,
                      }}
                    >
                      <div
                        className="gezi-pan-badge"
                        style={{
                          width: 22,
                          height: 22,
                          borderRadius: 7,
                          fontSize: 9,
                          background: acc ? panMeta[pan].color : 'rgba(140,140,160,0.28)',
                        }}
                      >
                        {panMeta[pan].short}
                      </div>
                      <span style={{ fontSize: 12, flex: 1, opacity: acc ? 0.9 : 0.45 }}>
                        {panMeta[pan].label}
                      </span>
                      <span
                        style={{
                          fontSize: 11,
                          color: acc ? '#12B76A' : 'rgba(140,140,160,0.75)',
                          whiteSpace: 'nowrap',
                        }}
                      >
                        {acc ? '已登录' : '未登录'}
                      </span>
                    </div>
                  </Tooltip>
                )
              })}
            </div>
            <div className="gezi-nav-footer">
              版本 {version || '—'} · AGPL-3.0
            </div>
          </>
        )}
      </Sider>

      {isMobile && !collapsed && (
        <div
          onClick={() => setCollapsed(true)}
          style={{
            position: 'fixed',
            inset: 0,
            background: 'rgba(15,17,21,0.45)',
            zIndex: 15,
          }}
        />
      )}

      <Layout>
        <Header
          style={{
            background: mode === 'dark' ? '#141720' : '#fff',
            borderBottom: mode === 'dark' ? '1px solid #23262e' : '1px solid #ececf3',
            padding: isMobile ? '0 16px 0 56px' : '0 26px',
            height: 68,
            lineHeight: 'normal',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            position: 'sticky',
            top: 0,
            zIndex: 10,
          }}
        >
          <div style={{ minWidth: 0 }}>
            <div style={{ fontSize: 17, fontWeight: 650, lineHeight: 1.3 }}>{meta.title}</div>
            <div
              style={{
                fontSize: 12,
                opacity: 0.55,
                overflow: 'hidden',
                textOverflow: 'ellipsis',
                whiteSpace: 'nowrap',
              }}
            >
              {meta.desc}
            </div>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            {activeCount > 0 && (
              <Tag color="processing" style={{ borderRadius: 20, marginInlineEnd: 0 }}>
                {activeCount} 个任务进行中
              </Tag>
            )}
            {isMobile && (
              <Button onClick={() => setCollapsed((v) => !v)}>
                {collapsed ? '菜单' : '收起'}
              </Button>
            )}
            <Tooltip title={mode === 'dark' ? '切换亮色' : '切换深色'}>
              <Button
                shape="circle"
                type="text"
                icon={mode === 'dark' ? <SunOutlined /> : <MoonOutlined />}
                onClick={async () => {
                  const next = mode === 'dark' ? 'light' : 'dark'
                  setTheme(next)
                  try {
                    await api.saveSettings({ ...settings, theme: next })
                    setSettings({ ...settings, theme: next })
                  } catch {
                    /* 忽略 */
                  }
                }}
              />
            </Tooltip>
            <Tooltip title={accounts.length ? `${accounts.length} 个账号` : '尚未添加账号'}>
              <Avatar
                size={34}
                style={{
                  background: accounts.length
                    ? 'linear-gradient(135deg,#5B5BD6,#9F7BFF)'
                    : 'rgba(140,140,160,0.3)',
                  fontSize: 13,
                }}
              >
                {accounts.length || <UserOutlined />}
              </Avatar>
            </Tooltip>
          </div>
        </Header>

        <Content style={{ padding: isMobile ? 16 : 26 }}>
          <div style={{ maxWidth: 1180, margin: '0 auto' }}>
            <Suspense fallback={<div style={{ padding: 60, textAlign: 'center', opacity: 0.6 }}>加载中…</div>}>
            {!ready ? (
              <div style={{ padding: 60, textAlign: 'center', opacity: 0.6 }}>正在连接后端…</div>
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
          </div>
        </Content>
      </Layout>
    </Layout>
  )
}
