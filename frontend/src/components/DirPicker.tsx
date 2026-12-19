import { FolderOutlined, HomeOutlined, ArrowUpOutlined } from '@ant-design/icons'
import { App as AntApp, Button, Empty, Input, List, Modal, Space, Spin, Tag, Typography } from 'antd'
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
  const [data, setData] = useState<{ path: string; parent: string; entries: DirEntry[]; default: string } | null>(null)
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
      width={620}
      okText="下载到这里"
      onOk={() => onOk(path)}
      okButtonProps={{ disabled: !path }}
      destroyOnHidden
    >
      <Space direction="vertical" style={{ width: '100%' }} size={12}>
        <Space.Compact style={{ width: '100%' }}>
          <Input
            value={path}
            onChange={(e) => setPath(e.target.value)}
            onPressEnter={() => load(path)}
            prefix={<FolderOutlined style={{ opacity: 0.5 }} />}
            placeholder="NAS 绝对路径，例如 /vol1/1000/Downloads"
          />
          <Button onClick={() => load(path)}>前往</Button>
        </Space.Compact>

        <Space wrap size={8}>
          <Button
            size="small"
            icon={<HomeOutlined />}
            disabled={!data?.default}
            onClick={() => data?.default && load(data.default)}
          >
            应用默认
          </Button>
          <Button
            size="small"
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
          </Button>
          <Button
            size="small"
            icon={<ArrowUpOutlined />}
            disabled={!data?.parent}
            onClick={() => data?.parent && load(data.parent)}
          >
            上一级
          </Button>
          {data?.default && (
            <Tag color="blue" style={{ borderRadius: 20 }}>
              默认：{data.default}
            </Tag>
          )}
        </Space>

        {error && <Typography.Text type="danger">{error}</Typography.Text>}

        <div style={{ height: 280, overflow: 'auto', border: '1px solid rgba(140,140,160,0.18)', borderRadius: 10 }}>
          {loading ? (
            <div style={{ padding: 60, textAlign: 'center' }}>
              <Spin />
            </div>
          ) : dirs.length === 0 ? (
            <Empty style={{ padding: 40 }} description="这里没有子文件夹" />
          ) : (
            <List
              size="small"
              dataSource={dirs}
              renderItem={(item) => (
                <List.Item
                  style={{ cursor: 'pointer', paddingInline: 14 }}
                  onClick={() => load(item.path)}
                  extra={<Typography.Text type="secondary" style={{ fontSize: 12 }}>进入</Typography.Text>}
                >
                  <Space>
                    <FolderOutlined style={{ color: '#F5B942' }} />
                    {item.name}
                  </Space>
                </List.Item>
              )}
            />
          )}
        </div>
        <Typography.Text type="secondary" style={{ fontSize: 12 }}>
          提示：应用需要对该目录有写权限。拿不准时直接用「应用默认」，它在应用共享目录内。
        </Typography.Text>
      </Space>
    </Modal>
  )
}
