import { DeleteOutlined, HistoryOutlined, SearchOutlined } from '@ant-design/icons'
import { App as AntApp, Empty, Input, Popconfirm, Space } from 'antd'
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

  const filtered = rows.filter(
    (r) =>
      !keyword ||
      r.name.toLowerCase().includes(keyword.toLowerCase()) ||
      r.path.toLowerCase().includes(keyword.toLowerCase()),
  )

  return (
    <Space direction="vertical" size={16} style={{ width: '100%' }}>
      <div className="group" style={{ marginBottom: 0 }}>
        <div className="field-row">
          <Input
            variant="borderless"
            prefix={<SearchOutlined />}
            placeholder="搜索文件名或保存路径"
            value={keyword}
            onChange={(e) => setKeyword(e.target.value)}
          />
        </div>
      </div>

      <div className="group">
        <div className="group-header">
          已完成 {rows.length} 条
          {rows.length > 0 && (
            <Popconfirm
              title="清空全部历史？"
              description="只删除记录，不会删除文件。"
              okText="清空"
              cancelText="取消"
              onConfirm={async () => {
                await api.clearHistory()
                setRows([])
                message.success('已清空')
              }}
            >
              <button className="btn-text danger" style={{ float: 'right' }}>
                清空
              </button>
            </Popconfirm>
          )}
        </div>
        <div className="group-body">
          {loading ? (
            <div className="row">
              <span className="row-sub">正在加载…</span>
            </div>
          ) : filtered.length === 0 ? (
            <Empty
              image={Empty.PRESENTED_IMAGE_SIMPLE}
              description={keyword ? '没有匹配的记录' : '还没有完成的下载'}
              style={{ padding: 32 }}
            />
          ) : (
            filtered.map((r) => (
              <div key={r.id} className="row">
                <span
                  className="icon-tile"
                  style={{ background: panMeta[r.pan]?.color || 'var(--fill)', color: '#fff', fontWeight: 700 }}
                >
                  {panMeta[r.pan]?.short || '?'}
                </span>
                <span className="row-main">
                  <span className="row-title" style={{ display: 'block' }}>
                    {r.name}
                  </span>
                  <span className="row-sub">
                    {fmtBytes(r.size)} · {fmtTime(r.finished_at)} · {r.path}
                  </span>
                </span>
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
                  <button className="btn-text danger" aria-label={`删除 ${r.name}`}>
                    <DeleteOutlined />
                  </button>
                </Popconfirm>
              </div>
            ))
          )}
        </div>
      </div>

      {filtered.length > 0 && (
        <div style={{ textAlign: 'center', color: 'var(--label-3)', fontSize: 12 }}>
          <HistoryOutlined /> 只保留最近 200 条记录
        </div>
      )}
    </Space>
  )
}
