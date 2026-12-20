import {
  BulbOutlined,
  FolderOpenOutlined,
  GithubOutlined,
  HddOutlined,
  InfoCircleOutlined,
  SaveOutlined,
  ThunderboltOutlined,
} from '@ant-design/icons'
import {
  App as AntApp,
  Button,
  Card,
  Col,
  Divider,
  Input,
  InputNumber,
  Row,
  Segmented,
  Slider,
  Space,
  Switch,
  Tag,
  Typography,
} from 'antd'
import { useEffect, useState } from 'react'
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
  const [saving, setSaving] = useState(false)
  const [dirOpen, setDirOpen] = useState(false)
  const [version, setVersion] = useState('')
  const [resolvedDefault, setResolvedDefault] = useState('')
  const [maxConns, setMaxConns] = useState(0)

  useEffect(() => {
    void api
      .meta()
      .then((m) => {
        setVersion(m.version)
        setMaxConns(m.max_conns)
      })
      .catch(() => {})
    void api
      .dirs('')
      .then((d) => setResolvedDefault(d.default))
      .catch(() => {})
  }, [])

  const setConn = (pan: string, v: number) =>
    setForm((f) => ({ ...f, conns: { ...f.conns, [pan]: v } }))

  const save = async (patch?: Partial<Settings>) => {
    const next = { ...form, ...patch }
    setSaving(true)
    try {
      const saved = await api.saveSettings(next)
      setForm(saved)
      onSaved(saved)
      message.success('设置已保存')
    } catch (e) {
      message.error((e as Error).message)
    } finally {
      setSaving(false)
    }
  }

  return (
    <Space direction="vertical" size={16} style={{ width: '100%' }}>
      <Card
        variant="outlined"
        title={
          <Space>
            <FolderOpenOutlined />
            下载位置
          </Space>
        }
      >
        <Space.Compact style={{ width: '100%', maxWidth: 640 }}>
          <Input
            value={form.default_dir}
            onChange={(e) => setForm((f) => ({ ...f, default_dir: e.target.value }))}
            placeholder="留空 = 应用数据目录（推荐），也可填 /vol1/1000/Downloads"
          />
          <Button onClick={() => setDirOpen(true)}>选择</Button>
        </Space.Compact>
        <Typography.Text type="secondary" style={{ fontSize: 12, display: 'block', marginTop: 8 }}>
          留空时下载到：{resolvedDefault || '应用数据目录'}（在飞牛文件管理的应用共享目录里）。
          自定义目录需要该目录对应用可写，否则创建任务时会明确报错。
        </Typography.Text>
      </Card>

      <Card
        variant="outlined"
        title={
          <Space>
            <HddOutlined />
            落盘方式
          </Space>
        }
        extra={
          <Tag style={{ borderRadius: 20 }}>
            {form.storage === 'auto' ? '自动' : form.storage === 'shared' ? '共写' : '顺序写'}
          </Tag>
        }
      >
        <Segmented
          value={form.storage}
          onChange={(v) => setForm((f) => ({ ...f, storage: v as Settings['storage'] }))}
          options={[
            { label: '自动（按磁盘类型）', value: 'auto' },
            { label: '共写（固态盘）', value: 'shared' },
            { label: '顺序写（机械盘）', value: 'sequential' },
          ]}
        />
        <Typography.Paragraph type="secondary" style={{ fontSize: 12, marginTop: 10, marginBottom: 0 }}>
          自动：按目标磁盘是否机械盘选择（机械盘走顺序写，其余共写）。顺序写会先下到分片文件再顺序合并，
          减少机械盘寻道，但该模式下不提供边下边播。
        </Typography.Paragraph>
      </Card>

      <Card
        variant="outlined"
        title={
          <Space>
            <ThunderboltOutlined />
            每网盘连接数
          </Space>
        }
        extra={
          <Typography.Text type="secondary" style={{ fontSize: 12 }}>
            NAS 上建议 16–64{maxConns > 0 ? ` · 全局上限 ${maxConns}` : ''}
          </Typography.Text>
        }
      >
        <Typography.Paragraph type="secondary" style={{ fontSize: 12 }}>
          这是「每个任务」的连接数；所有任务共享一个全局上限（当前 {maxConns || '—'}），
          同时下很多文件时总连接不会超过它。
        </Typography.Paragraph>
        <Row gutter={[24, 8]}>
          {(['quark', 'uc', 'aliyun'] as const).map((pan) => {
            const value = form.conns[pan] ?? 32
            return (
              <Col xs={24} md={8} key={pan}>
                <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 4 }}>
                  <div
                    className="gezi-pan-badge"
                    style={{ width: 22, height: 22, borderRadius: 7, fontSize: 9, background: panMeta[pan].color }}
                  >
                    {panMeta[pan].short}
                  </div>
                  <Typography.Text>{panMeta[pan].label}</Typography.Text>
                </div>
                <Slider
                  min={1}
                  max={128}
                  value={value}
                  onChange={(v) => setConn(pan, v)}
                  tooltip={{ formatter: (v) => `${v} 连接` }}
                />
                <InputNumber
                  size="small"
                  min={1}
                  max={128}
                  value={value}
                  onChange={(v) => v && setConn(pan, v)}
                  style={{ width: 96 }}
                  addonAfter="连接"
                />
              </Col>
            )
          })}
        </Row>
      </Card>

      <Card
        variant="outlined"
        title={
          <Space>
            <ThunderboltOutlined />
            全局限速
          </Space>
        }
        extra={
          <Tag style={{ borderRadius: 20 }}>
            {form.max_speed_kbps ? `${form.max_speed_kbps} KB/s` : '不限速'}
          </Tag>
        }
      >
        <Slider
          min={0}
          max={20480}
          step={128}
          value={form.max_speed_kbps ?? 0}
          onChange={(v) => setForm((f) => ({ ...f, max_speed_kbps: v }))}
          tooltip={{ formatter: (v) => (v ? `${v} KB/s` : '不限速') }}
        />
        <Typography.Text type="secondary" style={{ fontSize: 12 }}>
          所有任务共享的下载速率上限，0 表示不限速。NAS 上夜间下载时建议设一个上限，避免占满带宽。
        </Typography.Text>
      </Card>

      <Card
        variant="outlined"
        title={
          <Space>
            <ThunderboltOutlined />
            阿里云盘转存（实验）
          </Space>
        }
        extra={
          <Tag color={form.aliyun_transfer ? 'orange' : 'default'} style={{ borderRadius: 20 }}>
            {form.aliyun_transfer ? '已开启' : '关闭'}
          </Tag>
        }
      >
        <Space align="start">
          <Switch
            checked={!!form.aliyun_transfer}
            onChange={(v) => setForm((f) => ({ ...f, aliyun_transfer: v }))}
          />
          <Typography.Text type="secondary" style={{ fontSize: 12, maxWidth: 720 }}>
            免转存失败时，改为把文件临时转存到你的阿里云盘（GeZi/task-xxxx 目录）再取直链，下载结束后自动清理。
            需要阿里账号允许创建目录；下载中断时临时目录可能残留，可在网盘里手动删除。
            该能力尚未用真实阿里账号验证，默认关闭。
          </Typography.Text>
        </Space>
      </Card>

      <Card
        variant="outlined"
        title={
          <Space>
            <BulbOutlined />
            外观
          </Space>
        }
      >
        <Segmented
          value={form.theme}
          onChange={(v) => {
            const theme = v as Settings['theme']
            setForm((f) => ({ ...f, theme }))
            setTheme(theme)
          }}
          options={[
            { label: '跟随系统', value: 'auto' },
            { label: '亮色', value: 'light' },
            { label: '深色', value: 'dark' },
          ]}
        />
      </Card>

      <Divider style={{ margin: '4px 0' }} />
      <div style={{ display: 'flex', justifyContent: 'flex-end' }}>
        <Button type="primary" size="large" icon={<SaveOutlined />} loading={saving} onClick={() => save()}>
          保存设置
        </Button>
      </div>

      <Card
        variant="outlined"
        title={
          <Space>
            <InfoCircleOutlined />
            关于
          </Space>
        }
        extra={<Tag style={{ borderRadius: 20 }}>v{version || '—'}</Tag>}
      >
        <Typography.Paragraph style={{ marginBottom: 8 }}>
          鸽子下载 · GeZi for fnOS —— 非官方第三方客户端，与各网盘服务商及飞牛官方无隶属关系。
        </Typography.Paragraph>
        <Typography.Paragraph type="secondary" style={{ fontSize: 12, marginBottom: 8 }}>
          开源协议 AGPL-3.0：按第 13 条，通过网络使用本应用的用户有权获得对应源码。
          本应用是 GeZi-downloader（原作者{' '}
          <a href="https://github.com/huaotem-bot/GeZi-downloader" target="_blank" rel="noreferrer">
            huaotem-bot
          </a>
          ）移植到飞牛 fnOS 的非官方 Web 版本；移植与维护{' '}
          <a href="https://github.com/kingyumu/GeZi-downloader" target="_blank" rel="noreferrer">
            kingyumu
          </a>
          ，发布者：无理数。
        </Typography.Paragraph>
        <Space wrap>
          <Button
            size="small"
            icon={<GithubOutlined />}
            href="https://github.com/huaotem-bot/GeZi-downloader"
            target="_blank"
            rel="noreferrer"
          >
            原作者仓库
          </Button>
          <Button
            size="small"
            icon={<GithubOutlined />}
            href="https://github.com/kingyumu/GeZi-downloader"
            target="_blank"
            rel="noreferrer"
          >
            移植仓库
          </Button>
          <Button size="small" icon={<InfoCircleOutlined />} href={api.diagUrl()} target="_blank">
            导出诊断包
          </Button>
          <Button
            size="small"
            href="https://www.gnu.org/licenses/agpl-3.0.html"
            target="_blank"
            rel="noreferrer"
          >
            许可证全文
          </Button>
        </Space>
      </Card>

      <DirPicker
        open={dirOpen}
        value={form.default_dir}
        onClose={() => setDirOpen(false)}
        onOk={(p) => {
          setForm((f) => ({ ...f, default_dir: p }))
          setDirOpen(false)
        }}
      />
    </Space>
  )
}
