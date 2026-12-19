import { DeleteOutlined, HistoryOutlined, ReloadOutlined } from '@ant-design/icons'
import { App as AntApp, Button, Card, Empty, Input, Popconfirm, Space, Table, Tag, Tooltip, Typography } from 'antd'
import type { ColumnsType } from 'antd/es/table'
import { useCallback, useEffect, useState } from 'react'
import { api } from '../api'
import type { HistoryRow } from '../types'
import { fmtBytes, fmtTime, panMeta } from '../util'

export default function History() {
  const { message } = AntApp.useApp()
  const [rows, setRows] = useState<HistoryRow[]>([])
  const [loading, setLoading] = useState(false)
  const [keyword, setKeyword] = useState('')

  const load = useCallback(async () => {
    setLoading(true)
    try {
      setRows(await api.history())
    } catch (e) {
      message.error((e as Error).message)
    } finally {
      setLoading(false)
    }
  }, [message])

  useEffect(() => {
    void load()
  }, [load])

  const columns: ColumnsType<HistoryRow> = [
    {
      title: '文件',
      dataIndex: 'name',
      render: (_, r) => (
        <Space>
          <div
            className="gezi-pan-badge"
            style={{ width: 26, height: 26, fontSize: 10, background: panMeta[r.pan]?.color || '#999' }}
          >
            {panMeta[r.pan]?.short || '?'}
          </div>
          <Typography.Text ellipsis style={{ maxWidth: 320 }} title={r.name}>
            {r.name}
          </Typography.Text>
        </Space>
      ),
    },
    { title: '大小', dataIndex: 'size', width: 110, render: (v: number) => fmtBytes(v) },
    {
      title: '保存路径',
      dataIndex: 'path',
      responsive: ['lg'],
      render: (v: string) => (
        <Tooltip title={v}>
          <Typography.Text type="secondary" style={{ fontSize: 12 }} ellipsis>
            {v}
          </Typography.Text>
        </Tooltip>
      ),
    },
    {
      title: '完成时间',
      dataIndex: 'finished_at',
      width: 170,
      render: (v: number) => <span style={{ opacity: 0.7 }}>{fmtTime(v)}</span>,
    },
    {
      title: '',
      width: 60,
      render: (_, r) => (
        <Popconfirm
          title="删除这条记录？"
          onConfirm={async () => {
            try {
              await api.deleteHistory(r.id)
              setRows((x) => x.filter((i) => i.id !== r.id))
            } catch (e) {
              message.error((e as Error).message)
            }
          }}
        >
          <Button type="text" size="small" danger icon={<DeleteOutlined />} />
        </Popconfirm>
      ),
    },
  ]

  return (
    <Card
      variant="outlined"
      title={
        <Space>
          <HistoryOutlined />
          完成记录
          <Tag style={{ borderRadius: 20 }}>{rows.length}</Tag>
        </Space>
      }
      extra={
        <Space>
          <Button size="small" icon={<ReloadOutlined />} loading={loading} onClick={load}>
            刷新
          </Button>
          <Popconfirm
            title="清空全部历史？"
            description="只删除记录，不会删除已下载的文件。"
            onConfirm={async () => {
              await api.clearHistory()
              setRows([])
              message.success('已清空')
            }}
          >
            <Button size="small" danger disabled={!rows.length}>
              清空
            </Button>
          </Popconfirm>
        </Space>
      }
    >
      <Input.Search
        allowClear
        placeholder="搜索文件名或保存路径"
        value={keyword}
        onChange={(e) => setKeyword(e.target.value)}
        style={{ maxWidth: 320, marginBottom: 12 }}
      />
      {rows.length === 0 && !loading ? (
        <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="还没有完成的下载" />
      ) : (
        <Table
          rowKey="id"
          size="middle"
          loading={loading}
          dataSource={rows.filter(
            (r) =>
              !keyword ||
              r.name.toLowerCase().includes(keyword.toLowerCase()) ||
              r.path.toLowerCase().includes(keyword.toLowerCase()),
          )}
          columns={columns}
          pagination={{ pageSize: 20, hideOnSinglePage: true }}
        />
      )}
    </Card>
  )
}
