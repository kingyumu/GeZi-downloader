import { ArrowUpOutlined, FolderOutlined, HomeOutlined } from '@ant-design/icons'
import { App as AntApp, Button, Empty, Input, Modal, Space, Spin, Typography } from 'antd'
import { useCallback, useEffect, useState } from 'react'
import { api } from '../api'
import { pickNasDirectory } from '../fnos'
import type { DirEntry } from '../types'

interface Props {
  open: boolean
  value?: string
  onClose: () => void
  onOk: (path: string) => void
}

export default function DirPicker({ open, value, onClose, onOk }: Props) {
  const { message } = AntApp.useApp()
  const [path, setPath] = useState('')
  const [data, setData] = useState<{
    path: string
    parent: string
    entries: DirEntry[]
    default: string
  } | null>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')

  const load = useCallback(async (target: string) => {
    setLoading(true)
    setError('')
    try {
      const d = await api.dirs(target)
      setData(d)
      setPath(d.path)
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    if (open) void load(value || '')
  }, [open, value, load])

  const dirs = data?.entries.filter((e) => e.is_dir) || []

  return (
    <Modal
      open={open}
      title="选择下载目录"
      onCancel={onClose}
      width={560}
      okText="使用这个目录"
      onOk={() => onOk(path)}
      okButtonProps={{ disabled: !path }}
      destroyOnHidden
    >
      <Space direction="vertical" style={{ width: '100%' }} size={14}>
        <Input
          value={path}
          onChange={(e) => setPath(e.target.value)}
          onPressEnter={() => load(path)}
          addonAfter={<a onClick={() => load(path)}>前往</a>}
          prefix={<FolderOutlined style={{ color: 'var(--label-3)' }} />}
          placeholder="NAS 绝对路径"
        />

        <div className="chips" style={{ padding: 0 }}>
          <button className="chip" disabled={!data?.default} onClick={() => data?.default && load(data.default)}>
            <HomeOutlined /> 应用默认
          </button>
          <button className="chip" disabled={!data?.parent} onClick={() => data?.parent && load(data.parent)}>
            <ArrowUpOutlined /> 上一级
          </button>
          <button
            className="chip"
            onClick={async () => {
              try {
                const p = await pickNasDirectory()
                if (p) onOk(p)
              } catch (e) {
                message.warning((e as Error).message)
              }
            }}
          >
            飞牛选择器
          </button>
        </div>

        {error && <Typography.Text type="danger">{error}</Typography.Text>}

        <div className="group" style={{ marginBottom: 0, maxHeight: 300, overflow: 'auto' }}>
          <div className="group-header">{data?.path || '目录'}</div>
          <div className="group-body">
            {loading ? (
              <div className="row" style={{ justifyContent: 'center' }}>
                <Spin />
              </div>
            ) : dirs.length === 0 ? (
              <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="没有子文件夹" style={{ padding: 24 }} />
            ) : (
              dirs.map((d) => (
                <button key={d.path} className="row row-link" onClick={() => load(d.path)}>
                  <FolderOutlined style={{ color: '#f5b942', fontSize: 18 }} />
                  <span className="row-title" style={{ flex: 1 }}>
                    {d.name}
                  </span>
                  <span className="row-value">进入</span>
                </button>
              ))
            )}
          </div>
        </div>

        <Typography.Text type="secondary" style={{ fontSize: 12 }}>
          应用需要对该目录有写权限；拿不准时直接用「应用默认」。
        </Typography.Text>
        <Button type="link" style={{ padding: 0 }} onClick={() => data?.default && onOk(data.default)}>
          直接使用应用默认目录
        </Button>
      </Space>
    </Modal>
  )
}
