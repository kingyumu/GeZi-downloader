import {
  CheckCircleTwoTone,
  CloseCircleTwoTone,
  DeleteOutlined,
  FolderOpenOutlined,
  PauseCircleOutlined,
  ReloadOutlined,
  CloudDownloadOutlined,
  LinkOutlined,
  VideoCameraOutlined,
} from '@ant-design/icons'
import {
  App as AntApp,
  Button,
  Card,
  Dropdown,
  Empty,
  Modal,
  Popconfirm,
  Progress,
  Space,
  Tag,
  Tooltip,
  Typography,
} from 'antd'
import { useState } from 'react'
import { api } from '../api'
import type { TaskView } from '../types'
import { fmtBytes, fmtSpeed, isPlayable, panMeta, timeAgo } from '../util'

interface Props {
  tasks: TaskView[]
  onChanged: () => void
  goAccounts: () => void
  goHome: () => void
}

const statusMeta: Record<
  TaskView['status'],
  { text: string; color: string; progress?: 'active' | 'success' | 'exception' | 'normal' }
> = {
  queued: { text: '排队中', color: 'default', progress: 'normal' },
  running: { text: '下载中', color: 'processing', progress: 'active' },
  paused: { text: '已暂停', color: 'warning', progress: 'normal' },
  done: { text: '已完成', color: 'success', progress: 'success' },
  failed: { text: '失败', color: 'error', progress: 'exception' },
  canceled: { text: '已取消', color: 'default', progress: 'normal' },
}

export default function Tasks({ tasks, onChanged, goAccounts, goHome }: Props) {
  const { message } = AntApp.useApp()
  const [playing, setPlaying] = useState<TaskView | null>(null)
  const [busy, setBusy] = useState<string>('')

  const act = async (id: string, fn: () => Promise<unknown>, ok: string) => {
    setBusy(id)
    try {
      await fn()
      message.success(ok)
      onChanged()
    } catch (e) {
      message.error((e as Error).message)
    } finally {
      setBusy('')
    }
  }

  const copyLinks = async (t: TaskView, fmt: string) => {
    try {
      const text = await api.linksText(t.id, fmt)
      await navigator.clipboard.writeText(text)
      message.success('直链已复制到剪贴板')
    } catch {
      message.warning('浏览器不允许写剪贴板，请用「导出」下载文本')
    }
  }

  if (!tasks.length) {
    return (
      <Card variant="outlined">
        <Empty
          image={Empty.PRESENTED_IMAGE_SIMPLE}
          description={
            <Space direction="vertical" size={4}>
              <Typography.Text strong>还没有下载任务</Typography.Text>
              <Typography.Text type="secondary">
                去「解析下载」粘贴一个分享链接，选好文件就能开始
              </Typography.Text>
            </Space>
          }
        >
          <Space>
            <Button type="primary" icon={<CloudDownloadOutlined />} onClick={goHome}>
              去解析链接
            </Button>
            <Button onClick={goAccounts}>检查账号</Button>
          </Space>
        </Empty>
      </Card>
    )
  }

  return (
    <Space direction="vertical" size={12} style={{ width: '100%' }}>
      {tasks.map((t) => {
        const percent = t.total > 0 ? Math.min(100, Math.round((t.done / t.total) * 1000) / 10) : 0
        const st = statusMeta[t.status]
        const meta = panMeta[t.pan]
        return (
          <Card key={t.id} variant="outlined" className="gezi-soft-card" styles={{ body: { padding: 18 } }}>
            <div style={{ display: 'flex', gap: 14 }}>
              <div
                className="gezi-pan-badge"
                style={{ background: meta.color, width: 42, height: 42, borderRadius: 12 }}
              >
                {meta.short}
              </div>
              <div style={{ flex: 1, minWidth: 0 }}>
                <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
                  <Typography.Text strong ellipsis style={{ maxWidth: '62%', fontSize: 15 }}>
                    {t.name}
                  </Typography.Text>
                  <Tag color={st.color} style={{ borderRadius: 20, marginInlineEnd: 0 }}>
                    {st.text}
                  </Tag>
                  <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                    {meta.label} · {t.conns} 连接 · {t.storage === 'sequential' ? '顺序写' : '共写'}
                  </Typography.Text>
                </div>

                <Progress
                  percent={percent}
                  status={st.progress === 'exception' ? 'exception' : st.progress === 'success' ? 'success' : 'active'}
                  showInfo={t.status !== 'done'}
                  strokeColor={
                    t.status === 'running'
                      ? { from: '#5B5BD6', to: '#9F7BFF' }
                      : t.status === 'done'
                        ? '#12B76A'
                        : undefined
                  }
                  style={{ marginTop: 10, marginBottom: 2 }}
                />

                <div
                  style={{
                    display: 'flex',
                    gap: 16,
                    flexWrap: 'wrap',
                    fontSize: 12,
                    opacity: 0.7,
                    minHeight: 18,
                  }}
                >
                  <span>
                    {fmtBytes(t.done)} / {fmtBytes(t.total)}
                  </span>
                  {t.status === 'running' && <span>速度 {fmtSpeed(t.speed)}</span>}
                  {t.chunks_total > 0 && (
                    <span>
                      分片 {t.chunks_done}/{t.chunks_total}
                    </span>
                  )}
                  <span>创建于 {timeAgo(t.created_at)}</span>
                  {t.status === 'done' && t.finished_at > 0 && (
                    <span>完成于 {timeAgo(t.finished_at)}</span>
                  )}
                </div>

                {t.error && (
                  <Typography.Text type="danger" style={{ fontSize: 12, display: 'block', marginTop: 6 }}>
                    {t.error}
                  </Typography.Text>
                )}

                <div
                  style={{
                    display: 'flex',
                    gap: 8,
                    marginTop: 10,
                    flexWrap: 'wrap',
                    alignItems: 'center',
                  }}
                >
                  {(t.status === 'running' || t.status === 'queued') && (
                    <Button
                      size="small"
                      icon={<PauseCircleOutlined />}
                      loading={busy === t.id}
                      onClick={() => act(t.id, () => api.pause(t.id), '已暂停')}
                    >
                      暂停
                    </Button>
                  )}
                  {(t.status === 'paused' || t.status === 'failed') && (
                    <Button
                      size="small"
                      type="primary"
                      ghost
                      icon={<ReloadOutlined />}
                      loading={busy === t.id}
                      onClick={() => act(t.id, () => api.resume(t.id), '已继续下载')}
                    >
                      继续
                    </Button>
                  )}
                  {t.can_play && isPlayable(t.name) && (
                    <Button
                      size="small"
                      icon={<VideoCameraOutlined />}
                      onClick={() => setPlaying(t)}
                    >
                      播放
                    </Button>
                  )}
                  <Dropdown
                    menu={{
                      items: [
                        { key: 'plain', label: '复制纯直链（含请求头说明）' },
                        { key: 'curl', label: '复制 curl 命令' },
                        { key: 'aria2', label: '复制 aria2 配置' },
                      ],
                      onClick: ({ key }) => void copyLinks(t, key),
                    }}
                  >
                    <Button size="small" icon={<LinkOutlined />}>
                      导出直链
                    </Button>
                  </Dropdown>
                  <Tooltip title={t.dest_path}>
                    <Button
                      size="small"
                      icon={<FolderOpenOutlined />}
                      onClick={async () => {
                        await navigator.clipboard.writeText(t.dest_path).catch(() => {})
                        message.success('保存路径已复制')
                      }}
                    >
                      路径
                    </Button>
                  </Tooltip>
                  <Popconfirm
                    title="删除任务"
                    description="已下载的临时文件会被清理；完成的任务只从列表移除。"
                    okText="删除"
                    cancelText="取消"
                    onConfirm={() => act(t.id, () => api.removeTask(t.id), '任务已删除')}
                  >
                    <Button size="small" danger icon={<DeleteOutlined />}>
                      删除
                    </Button>
                  </Popconfirm>

                  {t.status === 'done' && <CheckCircleTwoTone twoToneColor="#12B76A" />}
                  {t.status === 'failed' && <CloseCircleTwoTone twoToneColor="#F04438" />}
                </div>
              </div>
            </div>
          </Card>
        )
      })}

      <Modal
        open={!!playing}
        title={playing?.name}
        footer={null}
        width={860}
        destroyOnHidden
        onCancel={() => setPlaying(null)}
      >
        {playing && (
          <video
            controls
            autoPlay
            style={{ width: '100%', borderRadius: 10, background: '#000' }}
            src={api.streamUrl(playing.id)}
          />
        )}
        <Typography.Text type="secondary" style={{ fontSize: 12 }}>
          未下载完成时只能播放已下载的部分；顺序写模式下不提供边下边播。
        </Typography.Text>
      </Modal>
    </Space>
  )
}
