import { ConfigProvider, theme as antdTheme } from 'antd'
import zhCN from 'antd/locale/zh_CN'
import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from 'react'

type Mode = 'light' | 'dark'
type Pref = 'auto' | 'light' | 'dark'

interface Ctx {
  mode: Mode
  preference: Pref
  setTheme: (t: Pref) => void
}

const ThemeCtx = createContext<Ctx>({ mode: 'light', preference: 'auto', setTheme: () => {} })
export const useTheme = () => useContext(ThemeCtx)

const darkQuery = () =>
  typeof window !== 'undefined' && window.matchMedia?.('(prefers-color-scheme: dark)').matches

export function ThemeProvider({
  children,
  initial = 'auto',
  onPreferenceChange,
}: {
  children: ReactNode
  initial?: Pref
  onPreferenceChange?: (t: Pref) => void
}) {
  const [preference, setPreference] = useState<Pref>(initial)
  const [systemDark, setSystemDark] = useState(darkQuery())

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
    document.documentElement.style.colorScheme = mode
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

  // 与 assets/apple-style.css 对齐的语义色（浅色/深色两套）
  const light = {
    bg: '#f2f2f7',
    cell: '#ffffff',
    label: '#000000',
    label2: 'rgba(60,60,67,0.73)',
    separator: 'rgba(60,60,67,0.20)',
    fill: 'rgba(120,120,128,0.16)',
    accent: '#007aff',
  }
  const dark = {
    bg: '#000000',
    cell: '#1c1c1e',
    label: '#ffffff',
    label2: 'rgba(235,235,245,0.6)',
    separator: 'rgba(84,84,88,0.6)',
    fill: 'rgba(120,120,128,0.32)',
    accent: '#0a84ff',
  }
  const p = mode === 'dark' ? dark : light

  return (
    <ThemeCtx.Provider value={value}>
      <ConfigProvider
        locale={zhCN}
        button={{ autoInsertSpace: false }}
        theme={{
          algorithm: mode === 'dark' ? antdTheme.darkAlgorithm : antdTheme.defaultAlgorithm,
          token: {
            colorPrimary: p.accent,
            colorInfo: p.accent,
            colorBgLayout: p.bg,
            colorBgContainer: p.cell,
            colorText: p.label,
            colorTextSecondary: p.label2,
            colorBorder: p.separator,
            colorSplit: p.separator,
            borderRadius: 10,
            fontSize: 15,
            fontFamily:
              '-apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", Roboto, "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", sans-serif',
          },
          components: {
            Button: { controlHeight: 36, fontWeight: 500, primaryShadow: 'none' },
            Input: { controlHeight: 40, activeShadow: 'none' },
            Card: { borderRadiusLG: 12 },
            Modal: { borderRadiusLG: 16 },
            Segmented: { itemSelectedBg: mode === 'dark' ? '#636366' : '#ffffff' },
            Table: { headerBg: 'transparent', borderColor: p.separator },
            Menu: { itemBorderRadius: 8, itemHeight: 40 },
          },
        }}
      >
        {children}
      </ConfigProvider>
    </ThemeCtx.Provider>
  )
}
