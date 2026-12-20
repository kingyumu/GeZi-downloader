import {
  DownloadOutlined,
  FolderOpenOutlined,
  InfoCircleOutlined,
  MinusOutlined,
  PlusOutlined,
} from '@ant-design/icons'
import { App as AntApp, Segmented, Slider, Switch } from 'antd'
import { useEffect, useRef, useState } from 'react'
import { api } from '../api'
import DirPicker from '../components/DirPicker'
import type { Settings } from '../types'
import { useTheme } from '../theme'
import { panMeta } from '../util'

interface Props {
  settings: Settings
  onSaved: (s: Settings) => void
}

export default function SettingsPage({ settings, onSaved }: Props) {
  const { message } = AntApp.useApp()
  const { setTheme } = useTheme()
  const [form, setForm] = useState<Settings>(settings)
  const [dirOpen, setDirOpen] = useState(false)
  const [resolvedDefault, setResolvedDefault] = useState('')
  const [saved, setSaved] = useState(true)
  const first = useRef(true)

  useEffect(() => {
    void api
      .dirs('')
      .then((d) => setResolvedDefault(d.default))
      .catch(() => {})
  }, [])

  // 自动保存（防抖），符合设置页「改完即生效」的预期
  useEffect(() => {
    if (first.current) {
      first.current = false
      return
    }
    setSaved(false)
    const t = setTimeout(async () => {
      try {
        const s = await api.saveSettings(form)
        onSaved(s)
        setSaved(true)
      } catch (e) {
        message.error((e as Error).message)
      }
    }, 700)
    return () => clearTimeout(t)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [form])

  const step = (pan: string, v: number) =>
    setForm((f) => ({
      ...f,
      conns: { ...f.conns, [pan]: Math.min(128, Math.max(1, v)) },
    }))

  const stepper = (pan: string) => {
    const value = form.conns[pan] ?? 32
    return (
      <span style={{ display: 'flex', alignItems: 'center', gap: 2 }}>
        <button className="btn-quiet" aria-label="减少连接数" onClick={() => step(pan, value - 8)}>
          <MinusOutlined />
        </button>
        <span style={{ width: 44, textAlign: 'center', fontVariantNumeric: 'tabular-nums' }}>
          {value}
        </span>
        <button className="btn-quiet" aria-label="增加连接数" onClick={() => step(pan, value + 8)}>
          <PlusOutlined />
        </button>
      </span>
    )
  }

  return (
    <>
      <div className="group">
        <div className="group-header">下载</div>
        <div className="group-body">
          <button className="row row-link" onClick={() => setDirOpen(true)}>
            <span className="icon-tile">
              <FolderOpenOutlined />
            </span>
            <span className="row-main">
              <span className="row-title" style={{ display: 'block' }}>
                下载位置
              </span>
              <span className="row-sub">
                {form.default_dir || resolvedDefault || '应用默认目录'}
              </span>
            </span>
            <span className="row-value">更改</span>
          </button>

          <div className="row" style={{ display: 'block' }}>
            <div className="row-title" style={{ marginBottom: 8 }}>
              落盘方式
            </div>
            <Segmented
              block
              value={form.storage}
              onChange={(v) => setForm((f) => ({ ...f, storage: v as Settings['storage'] }))}
              options={[
                { label: '自动', value: 'auto' },
                { label: '共写', value: 'shared' },
                { label: '顺序写', value: 'sequential' },
              ]}
            />
            <div className="row-sub" style={{ marginTop: 8, whiteSpace: 'normal' }}>
              自动按磁盘类型选择；机械盘走「多连接分片 + 顺序合并」，下载中不提供边下边播。
            </div>
          </div>

          <div className="row" style={{ display: 'block' }}>
            <div style={{ display: 'flex', justifyContent: 'space-between', marginBottom: 4 }}>
              <span className="row-title">全局限速</span>
              <span className="row-value">
                {form.max_speed_kbps ? `${form.max_speed_kbps} KB/s` : '不限速'}
              </span>
            </div>
            <Slider
              min={0}
              max={20480}
              step={128}
              value={form.max_speed_kbps ?? 0}
              onChange={(v) => setForm((f) => ({ ...f, max_speed_kbps: v }))}
              tooltip={{ formatter: (v) => (v ? `${v} KB/s` : '不限速') }}
            />
          </div>
        </div>
      </div>
      <div className="group-footer">所有任务共享下载位置与总带宽上限。</div>

      <div className="group">
        <div className="group-header">每个任务的连接数</div>
        <div className="group-body">
          {(['quark', 'uc', 'aliyun'] as const).map((pan) => (
            <div className="row" key={pan}>
              <span
                className="icon-tile"
                style={{ background: panMeta[pan].color, color: '#fff', fontWeight: 700, fontSize: 11 }}
              >
                {panMeta[pan].short}
              </span>
              <span className="row-main">
                <span className="row-title" style={{ display: 'block' }}>
                  {panMeta[pan].label}
                </span>
                <span className="row-sub">NAS 上建议 16–64</span>
              </span>
              {stepper(pan)}
            </div>
          ))}
        </div>
      </div>
      <div className="group-footer">连接数越多不一定越快；NAS 上过高容易被网盘限流。</div>

      <div className="group">
        <div className="group-header">阿里云盘</div>
        <div className="group-body">
          <div className="row">
            <span className="row-main">
              <span className="row-title" style={{ display: 'block' }}>
                转存兜底（实验）
              </span>
              <span className="row-sub">免转存失败时临时转到 GeZi/task-* 再取链，结束自动清理</span>
            </span>
            <Switch
              checked={!!form.aliyun_transfer}
              onChange={(v) => setForm((f) => ({ ...f, aliyun_transfer: v }))}
            />
          </div>
        </div>
      </div>
      <div className="group-footer">
        会在你的阿里云盘里创建临时目录；尚未用真实阿里账号验证，默认关闭。
      </div>

      <div className="group">
        <div className="group-header">外观与维护</div>
        <div className="group-body">
          <div className="row" style={{ display: 'block' }}>
            <div className="row-title" style={{ marginBottom: 8 }}>
              外观
            </div>
            <Segmented
              block
              value={form.theme}
              onChange={(v) => {
                const theme = v as Settings['theme']
                setForm((f) => ({ ...f, theme }))
                setTheme(theme)
              }}
              options={[
                { label: '跟随系统', value: 'auto' },
                { label: '浅色', value: 'light' },
                { label: '深色', value: 'dark' },
              ]}
            />
          </div>
          <a className="row row-link" href={api.diagUrl()} target="_blank" rel="noreferrer">
            <span className="icon-tile">
              <DownloadOutlined />
            </span>
            <span className="row-main">
              <span className="row-title" style={{ display: 'block' }}>
                导出诊断包
              </span>
              <span className="row-sub">环境、设置、账号摘要、任务与脱敏日志</span>
            </span>
            <span className="row-value">下载</span>
          </a>
        </div>
      </div>
      <div className="group-footer">
        <InfoCircleOutlined /> 设置修改后会自动保存。
      </div>

      <div style={{ textAlign: 'center', fontSize: 12, color: 'var(--label-3)', paddingBottom: 8 }}>
        {saved ? '已保存' : '保存中…'} ·{' '}
        <a
          href="https://github.com/kingyumu/GeZi-downloader"
          target="_blank"
          rel="noreferrer"
          style={{ color: 'var(--label-2)' }}
        >
          源码
        </a>{' '}
        · AGPL-3.0
      </div>

      <DirPicker
        open={dirOpen}
        value={form.default_dir}
        onClose={() => setDirOpen(false)}
        onOk={(p) => {
          setForm((f) => ({ ...f, default_dir: p }))
          setDirOpen(false)
        }}
      />
    </>
  )
}
