import {
  CheckCircleFilled,
  CloseCircleFilled,
  CloudDownloadOutlined,
  DeleteOutlined,
} from '@ant-design/icons'
import { App as AntApp, Modal, Popconfirm, Segmented, Space, Typography } from 'antd'
import { useMemo, useState } from 'react'
import { api } from '../api'
import type { TaskView } from '../types'
import { fmtBytes, fmtSpeed, isPlayable, panMeta, timeAgo } from '../util'

interface Props {
  tasks: TaskView[]
  onChanged: () => void
  goAccounts: () => void
  goHome: () => void
}

const statusText: Record<TaskView['status'], string> = {
  queued: '排队中',
  running: '下载中',
  paused: '已暂停',
  done: '已完成',
  failed: '失败',
  canceled: '已取消',
}

const statusClass: Record<TaskView['status'], string> = {
  queued: 'pill',
  running: 'pill blue',
  paused: 'pill orange',
  done: 'pill green',
  failed: 'pill red',
  canceled: 'pill',
}

export default function Tasks({ tasks, onChanged, goAccounts, goHome }: Props) {
  const { message } = AntApp.useApp()
  const [playing, setPlaying] = useState<TaskView | null>(null)
  const [busy, setBusy] = useState('')
  const [filter, setFilter] = useState<'all' | 'active' | 'done' | 'failed'>('all')
  const [limit, setLimit] = useState(30)

  const counts = useMemo(
    () => ({
      all: tasks.length,
      active: tasks.filter((t) => ['running', 'queued', 'paused'].includes(t.status)).length,
      done: tasks.filter((t) => t.status === 'done').length,
      failed: tasks.filter((t) => ['failed', 'canceled'].includes(t.status)).length,
    }),
    [tasks],
  )

  const shown = useMemo(
    () =>
      tasks.filter((t) => {
        if (filter === 'all') return true
        if (filter === 'active') return ['running', 'queued', 'paused'].includes(t.status)
        if (filter === 'done') return t.status === 'done'
        return ['failed', 'canceled'].includes(t.status)
      }),
    [tasks, filter],
  )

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
      message.success('直链已复制')
    } catch {
      message.warning('浏览器不允许写剪贴板')
    }
  }

  const clearDone = async () => {
    const done = tasks.filter((t) => t.status === 'done')
    for (const t of done) await api.removeTask(t.id, false).catch(() => {})
    message.success(`已清理 ${done.length} 条`)
    onChanged()
  }

  const eta = (t: TaskView) => {
    if (t.status !== 'running' || t.speed <= 0) return ''
    const remain = t.total - t.done
    if (remain <= 0) return ''
    const sec = Math.round(remain / t.speed)
    if (sec < 60) return `${sec} 秒`
    if (sec < 3600) return `${Math.floor(sec / 60)} 分 ${sec % 60} 秒`
    return `${Math.floor(sec / 3600)} 小时 ${Math.floor((sec % 3600) / 60)} 分`
  }

  if (!tasks.length) {
    return (
      <div className="group">
        <div className="empty">
          <CloudDownloadOutlined />
          <div className="t1">还没有下载任务</div>
          <div className="t2">去「解析下载」粘贴一条分享链接</div>
          <Space>
            <button className="btn-primary" onClick={goHome}>
              去解析链接
            </button>
            <button className="btn-quiet" onClick={goAccounts}>
              检查账号
            </button>
          </Space>
        </div>
      </div>
    )
  }

  return (
    <Space direction="vertical" size={16} style={{ width: '100%' }}>
      <div className="group" style={{ marginBottom: 0 }}>
        <div style={{ padding: 8 }}>
          <Segmented
            block
            value={filter}
            onChange={(v) => {
              setFilter(v as typeof filter)
              setLimit(30)
            }}
            options={[
              { label: `全部 ${counts.all}`, value: 'all' },
              { label: `进行中 ${counts.active}`, value: 'active' },
              { label: `已完成 ${counts.done}`, value: 'done' },
              { label: `失败 ${counts.failed}`, value: 'failed' },
            ]}
          />
        </div>
      </div>

      {filter === 'done' && counts.done > 0 && (
        <div style={{ textAlign: 'right', marginTop: -8 }}>
          <button className="btn-text" onClick={clearDone}>
            清理已完成
          </button>
        </div>
      )}

      {shown.length === 0 ? (
        <div className="group">
          <div className="empty">
            <div className="t1">这个筛选下没有任务</div>
          </div>
        </div>
      ) : (
        <div className="group">
          <div className="group-header">{filter === 'all' ? '全部任务' : '筛选结果'}</div>
          <div className="group-body">
            {shown.slice(0, limit).map((t) => {
              const percent =
                t.total > 0 ? Math.min(100, Math.round((t.done / t.total) * 1000) / 10) : 0
              const meta = panMeta[t.pan]
              return (
                <div key={t.id} className="row" style={{ alignItems: 'flex-start' }}>
                  <span
                    className="icon-tile"
                    style={{ background: meta.color, color: '#fff', fontWeight: 700, fontSize: 12 }}
                  >
                    {meta.short}
                  </span>
                  <span className="row-main">
                    <span style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                      <span className="row-title" style={{ flex: 1 }}>
                        {t.name}
                      </span>
                      <span className={statusClass[t.status]}>
                        {t.status === 'done' && <CheckCircleFilled />}
                        {t.status === 'failed' && <CloseCircleFilled />}
                        {statusText[t.status]}
                      </span>
                    </span>

                    <div className="progress-track">
                      <div
                        className={`progress-fill ${t.status === 'done' ? 'done' : ''}`}
                        style={{ width: `${t.status === 'done' ? 100 : percent}%` }}
                      />
                    </div>

                    <div className="meta-line">
                      <span>
                        {fmtBytes(t.done)} / {fmtBytes(t.total)}
                      </span>
                      {t.status === 'running' && <span>{fmtSpeed(t.speed)}</span>}
                      {eta(t) && <span>剩余约 {eta(t)}</span>}
                      {t.chunks_total > 0 && (
                        <span>
                          分片 {t.chunks_done}/{t.chunks_total}
                        </span>
                      )}
                      <span>{timeAgo(t.created_at)}</span>
                    </div>

                    {t.error && (
                      <div
                        style={{
                          color: t.skipped ? 'var(--label-2)' : 'var(--red)',
                          fontSize: 12,
                          marginTop: 4,
                        }}
                      >
                        {t.skipped ? '⏭ ' : ''}
                        {t.error}
                      </div>
                    )}

                    <div style={{ display: 'flex', gap: 2, flexWrap: 'wrap', marginTop: 4 }}>
                      {(t.status === 'running' || t.status === 'queued') && (
                        <button
                          className="btn-text"
                          disabled={busy === t.id}
                          onClick={() => act(t.id, () => api.pause(t.id), '已暂停')}
                        >
                          暂停
                        </button>
                      )}
                      {(t.status === 'paused' || t.status === 'failed') && (
                        <button
                          className="btn-text"
                          disabled={busy === t.id}
                          onClick={() => act(t.id, () => api.resume(t.id), '已继续')}
                        >
                          继续
                        </button>
                      )}
                      {t.can_play && isPlayable(t.name) && (
                        <button className="btn-text" onClick={() => setPlaying(t)}>
                          播放
                        </button>
                      )}
                      <button className="btn-text" onClick={() => void copyLinks(t, 'plain')}>
                        复制直链
                      </button>
                      <button
                        className="btn-text"
                        onClick={async () => {
                          await navigator.clipboard.writeText(t.dest_path).catch(() => {})
                          message.success('路径已复制')
                        }}
                      >
                        路径
                      </button>
                      <Popconfirm
                        title="删除任务？"
                        description="已完成的文件不会被删除。"
                        okText="删除"
                        cancelText="取消"
                        onConfirm={() => act(t.id, () => api.removeTask(t.id), '已删除')}
                      >
                        <button className="btn-text danger">
                          <DeleteOutlined /> 删除
                        </button>
                      </Popconfirm>
                    </div>
                  </span>
                </div>
              )
            })}
          </div>
          {shown.length > limit && (
            <div style={{ padding: 8, borderTop: '0.5px solid var(--separator)' }}>
              <button className="btn-text" onClick={() => setLimit((n) => n + 30)}>
                显示更多（还有 {shown.length - limit} 条）
              </button>
            </div>
          )}
        </div>
      )}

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
            style={{ width: '100%', borderRadius: 12, background: '#000' }}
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
