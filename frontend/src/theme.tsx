import { ConfigProvider, theme as antdTheme } from 'antd'
import zhCN from 'antd/locale/zh_CN'
import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from 'react'

type Mode = 'light' | 'dark'

interface Ctx {
  mode: Mode
  setTheme: (t: 'auto' | 'light' | 'dark') => void
  preference: 'auto' | 'light' | 'dark'
}

const ThemeCtx = createContext<Ctx>({ mode: 'light', setTheme: () => {}, preference: 'auto' })

export const useTheme = () => useContext(ThemeCtx)

function systemPrefersDark() {
  return typeof window !== 'undefined' && window.matchMedia?.('(prefers-color-scheme: dark)').matches
}

export function ThemeProvider({
  children,
  initial = 'auto',
  onPreferenceChange,
}: {
  children: ReactNode
  initial?: 'auto' | 'light' | 'dark'
  onPreferenceChange?: (t: 'auto' | 'light' | 'dark') => void
}) {
  const [preference, setPreference] = useState<'auto' | 'light' | 'dark'>(initial)
  const [systemDark, setSystemDark] = useState(systemPrefersDark())

  useEffect(() => {
    const mq = window.matchMedia?.('(prefers-color-scheme: dark)')
    if (!mq) return
    const onChange = (e: MediaQueryListEvent) => setSystemDark(e.matches)
    mq.addEventListener('change', onChange)
    return () => mq.removeEventListener('change', onChange)
  }, [])

  const mode: Mode = preference === 'auto' ? (systemDark ? 'dark' : 'light') : preference

  useEffect(() => {
    document.documentElement.dataset.theme = mode
    document.body.style.background = mode === 'dark' ? '#0f1115' : '#f5f6fa'
  }, [mode])

  const value = useMemo<Ctx>(
    () => ({
      mode,
      preference,
      setTheme: (t) => {
        setPreference(t)
        onPreferenceChange?.(t)
      },
    }),
    [mode, preference, onPreferenceChange],
  )

  return (
    <ThemeCtx.Provider value={value}>
      <ConfigProvider
        locale={zhCN}
        button={{ autoInsertSpace: false }}
        theme={{
          algorithm: mode === 'dark' ? antdTheme.darkAlgorithm : antdTheme.defaultAlgorithm,
          token: {
            colorPrimary: '#5B5BD6',
            colorInfo: '#5B5BD6',
            borderRadius: 10,
            fontSize: 14,
            fontFamily:
              "-apple-system, BlinkMacSystemFont, 'Segoe UI', 'PingFang SC', 'Hiragino Sans GB', 'Microsoft YaHei', sans-serif",
            colorBgLayout: mode === 'dark' ? '#0f1115' : '#f5f6fa',
          },
          components: {
            Card: { borderRadiusLG: 14 },
            Modal: { borderRadiusLG: 16 },
            Button: { controlHeight: 36, fontWeight: 500 },
            Input: { controlHeight: 40 },
            Table: { headerBg: mode === 'dark' ? '#171a21' : '#fafbfc' },
            Menu: {
              itemBorderRadius: 10,
              itemMarginInline: 8,
              itemHeight: 42,
              itemSelectedBg: mode === 'dark' ? 'rgba(91,91,214,0.22)' : 'rgba(91,91,214,0.10)',
            },
          },
        }}
      >
        {children}
      </ConfigProvider>
    </ThemeCtx.Provider>
  )
}
