import {
  CloudDownloadOutlined,
  CopyOutlined,
  QrcodeOutlined,
  FileOutlined,
  FolderFilled,
  FolderOpenOutlined,
  LinkOutlined,
  ReloadOutlined,
  SoundOutlined,
  VideoCameraOutlined,
  FileZipOutlined,
  FileImageOutlined,
  FileTextOutlined,
  LockOutlined,
  LinkOutlined as LinkIcon,
  UserAddOutlined,
  NodeIndexOutlined,
} from '@ant-design/icons'
import {
  Alert,
  App as AntApp,
  Breadcrumb,
  Button,
  Card,
  Empty,
  Col,
  Input,
  Modal,
  Row,
  Space,
  Table,
  Tag,
  Tooltip,
  Typography,
} from 'antd'
import type { ColumnsType } from 'antd/es/table'
import { useEffect, useMemo, useRef, useState } from 'react'

import { api } from '../api'
import DirPicker from '../components/DirPicker'
import type { Account, FileEntry, ParseResult, Settings } from '../types'
import { fileIcon, fmtBytes, fmtTime, panMeta } from '../util'

interface Props {
  accounts: Account[]
  settings: Settings
  onTasksCreated: () => void
  goAccounts: () => void
  goTasks: () => void
}

function iconFor(name: string, isDir: boolean) {
  if (isDir) return <FolderFilled style={{ color: '#F5B942', fontSize: 18 }} />
  const kind = fileIcon(name)
  const style = { fontSize: 17 }
  switch (kind) {
    case 'video':
      return <VideoCameraOutlined style={{ ...style, color: '#7C6BFF' }} />
    case 'audio':
      return <SoundOutlined style={{ ...style, color: '#12B76A' }} />
    case 'image':
      return <FileImageOutlined style={{ ...style, color: '#F79009' }} />
    case 'archive':
      return <FileZipOutlined style={{ ...style, color: '#B54708' }} />
    case 'doc':
      return <FileTextOutlined style={{ ...style, color: '#2E90FA' }} />
    default:
      return <FileOutlined style={{ ...style, color: '#98A2B3' }} />
  }
}

export default function Home({ accounts, settings, onTasksCreated, goAccounts, goTasks }: Props) {
  const { message, modal } = AntApp.useApp()
  const [input, setInput] = useState('')
  const [parsing, setParsing] = useState(false)
  const [result, setResult] = useState<ParseResult | null>(null)
  const [dirStack, setDirStack] = useState<{ fid: string; name: string }[]>([
    { fid: '0', name: '分享根目录' },
  ])
  const [entries, setEntries] = useState<FileEntry[]>([])
  const [loadingEntries, setLoadingEntries] = useState(false)
  const [selected, setSelected] = useState<string[]>([])
  const [selectedRows, setSelectedRows] = useState<FileEntry[]>([])
  const [destDir, setDestDir] = useState(settings.default_dir || '')
  const [dirOpen, setDirOpen] = useState(false)
  const [creating, setCreating] = useState(false)
  const [passOpen, setPassOpen] = useState(false)
  const [passcode, setPasscode] = useState('')
  const [dragging, setDragging] = useState(false)
  const [recent, setRecent] = useState<string[]>([])
  const [defaultDir, setDefaultDir] = useState('')
  const resultRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    void api
      .dirs('')
      .then((d) => setDefaultDir(d.default))
      .catch(() => {})
    try {
      const raw = localStorage.getItem('gezi:recent')
      if (raw) setRecent(JSON.parse(raw) as string[])
    } catch {
      /* 忽略 */
    }
  }, [])

  const remember = (text: string) => {
    const next = [text, ...recent.filter((x) => x !== text)].slice(0, 5)
    setRecent(next)
    try {
      localStorage.setItem('gezi:recent', JSON.stringify(next))
    } catch {
      /* 忽略 */
    }
  }

  const decodeQrFile = async (file: File) => {
    try {
      // 按需加载，避免首屏多背 130KB
      const { default: jsQR } = await import('jsqr')
      const bitmap = await createImageBitmap(file)
      const canvas = document.createElement('canvas')
      canvas.width = bitmap.width
      canvas.height = bitmap.height
      const ctx = canvas.getContext('2d')
      if (!ctx) return
      ctx.drawImage(bitmap, 0, 0)
      const img = ctx.getImageData(0, 0, canvas.width, canvas.height)
      const code = jsQR(img.data, img.width, img.height)
      if (code?.data) {
        setInput(code.data)
        message.success('已识别二维码内容')
        void doParse(code.data)
      } else {
        message.warning('图片里没有识别到二维码')
      }
    } catch (e) {
      message.error(`图片解析失败：${(e as Error).message}`)
    }
  }

  const onDrop = async (e: React.DragEvent) => {
    e.preventDefault()
    setDragging(false)
    const file = e.dataTransfer.files?.[0]
    if (file && file.type.startsWith('image/')) {
      await decodeQrFile(file)
      return
    }
    const text = e.dataTransfer.getData('text/plain')
    if (text) {
      setInput(text)
      void doParse(text)
    }
  }

  // 解析成功后把结果滚进视野（手机上尤其需要）
  useEffect(() => {
    if (result) resultRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' })
  }, [result])

  const currentDir = dirStack[dirStack.length - 1]?.fid || '0'
  const hasAccount = accounts.length > 0

  const doParse = async (text: string) => {
    if (!text.trim()) {
      message.warning('请先粘贴分享链接')
      return
    }
    setParsing(true)
    try {
      const r = await api.parse(text)
      if (r.passcode_required) {
        setPassOpen(true)
        setResult(null)
        return
      }
      setResult(r)
      remember(text)
      setEntries(r.entries)
      setSelected([])
      setSelectedRows([])
      setDirStack([
        { fid: r.dir_fid || '0', name: r.dir_fid && r.dir_fid !== '0' ? '分享目录' : '分享根目录' },
      ])
      if (!r.share_key) {
        message.warning('这个分享需要提取码')
      } else {
        message.success(`解析成功，共 ${r.entries.length} 项`)
      }
    } catch (e) {
      message.error((e as Error).message)
    } finally {
      setParsing(false)
    }
  }

  const loadEntries = async (key: string, fid: string) => {
    setLoadingEntries(true)
    try {
      const r = await api.entries(key, fid)
      setEntries(r.entries)
      setSelected([])
      setSelectedRows([])
    } catch (e) {
      message.error((e as Error).message)
    } finally {
      setLoadingEntries(false)
    }
  }

  const enterDir = (fid: string, name: string) => {
    if (!result) return
    setDirStack((s) => [...s, { fid, name }])
    void loadEntries(result.share_key, fid)
  }

  const jumpTo = (index: number) => {
    if (!result) return
    const target = dirStack[index]
    setDirStack((s) => s.slice(0, index + 1))
    void loadEntries(result.share_key, target.fid)
  }

  const columns: ColumnsType<FileEntry> = [
    {
      title: '名称',
      dataIndex: 'name',
      key: 'name',
      render: (_, r) => (
        <div className="gezi-file-name">
          {iconFor(r.name, r.is_dir)}
          {r.is_dir ? (
            <a className="name" onClick={() => enterDir(r.fid, r.name)}>
              {r.name}
            </a>
          ) : (
            <span className="name" title={r.name}>
              {r.name}
            </span>
          )}
          {r.is_dir && <Tag style={{ marginInlineStart: 4 }}>文件夹</Tag>}
        </div>
      ),
    },
    {
      title: '大小',
      dataIndex: 'size',
      key: 'size',
      width: 110,
      render: (v: number, r) => (r.is_dir ? '—' : fmtBytes(v)),
    },
    {
      title: '修改时间',
      dataIndex: 'updated_at',
      key: 'updated_at',
      width: 170,
      responsive: ['md'],
      render: (v: number) => <span style={{ opacity: 0.65 }}>{fmtTime(v)}</span>,
    },
  ]

  const selectAllFiles = async () => {
    if (!result) return
    setLoadingEntries(true)
    try {
      const all: FileEntry[] = []
      let page = 1
      // 后端按页取，一页 100，最多取 20 页（2000 项）
      for (; page <= 20; page++) {
        const r = await api.entries(result.share_key, currentDir, page, 100)
        all.push(...r.entries)
        if (r.entries.length < 100 || all.length >= r.total) break
      }
      const files = all.filter((e) => !e.is_dir)
      setEntries((prev) => (prev.length >= all.length ? prev : all))
      setSelected(files.map((f) => f.fid))
      setSelectedRows(files)
      message.success(`已选中当前目录 ${files.length} 个文件`)
    } catch (e) {
      message.error((e as Error).message)
    } finally {
      setLoadingEntries(false)
    }
  }

  const totalSelected = useMemo(
    () => selectedRows.reduce((s, r) => s + (r.size || 0), 0),
    [selectedRows],
  )

  const startDownload = async (force = false) => {
    if (!result) return
    if (!selectedRows.length) {
      message.warning('请先勾选要下载的文件')
      return
    }
    setCreating(true)
    try {
      const r = await api.createTasks({
        share_key: result.share_key,
        files: selectedRows,
        dest_dir: destDir,
        force,
      })
      message.success(`已创建 ${r.tasks.length} 个下载任务`)
      onTasksCreated()
      goTasks()
    } catch (e) {
      const msg = (e as Error).message
      if (!force && msg.includes('磁盘空间不足')) {
        modal.confirm({
          title: '目标磁盘空间可能不足',
          content: msg,
          okText: '仍然下载',
          cancelText: '取消',
          okButtonProps: { danger: true },
          onOk: () => startDownload(true),
        })
      } else {
        message.error(msg)
      }
    } finally {
      setCreating(false)
    }
  }

  return (
    <Space direction="vertical" size={16} style={{ width: '100%' }}>
      {!hasAccount && (
        <Alert
          type="warning"
          showIcon
          message="还没有添加网盘账号"
          description="下载需要网盘登录态：夸克 / UC 用 Cookie，阿里云盘用 refresh_token。先添加一个账号再解析链接。"
          action={
            <Button type="primary" onClick={goAccounts}>
              去添加
            </Button>
          }
        />
      )}

      <div
        className="gezi-hero"
        onDragOver={(e) => {
          e.preventDefault()
          setDragging(true)
        }}
        onDragLeave={() => setDragging(false)}
        onDrop={onDrop}
        style={dragging ? { outline: '2px dashed rgba(255,255,255,0.85)', outlineOffset: -6 } : undefined}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: 12, flexWrap: 'wrap' }}>
          <div style={{ fontSize: 22, fontWeight: 700, letterSpacing: 0.2 }}>
            粘贴分享链接，直接落到 NAS
          </div>
          <Tag
            bordered={false}
            style={{
              background: 'rgba(255,255,255,0.18)',
              color: '#fff',
              borderRadius: 20,
              marginInlineEnd: 0,
            }}
          >
            免转存 · 多连接 · 断点续传
          </Tag>
        </div>
        <div style={{ opacity: 0.85, marginTop: 6, fontSize: 13 }}>
          支持 夸克 / UC / 阿里云盘 的分享链接与分享文案（带提取码也能识别）
        </div>
        <Space.Compact style={{ width: '100%', marginTop: 18, maxWidth: 780 }}>
          <Input
            size="large"
            allowClear
            prefix={<LinkOutlined style={{ opacity: 0.55 }} />}
            placeholder="https://pan.quark.cn/s/xxxxxx 提取码：abcd"
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onPressEnter={() => doParse(input)}
            onPaste={(e) => {
              const text = e.clipboardData.getData('text')
              if (/pan\.quark\.cn|drive\.uc\.cn|alipan\.com|aliyundrive\.com/.test(text)) {
                setTimeout(() => doParse(text), 100)
              }
            }}
          />
          <Button
            size="large"
            type="primary"
            loading={parsing}
            onClick={() => doParse(input)}
            style={{ fontWeight: 600 }}
          >
            解析
          </Button>
        </Space.Compact>
        <Space style={{ marginTop: 12 }} wrap>
          <Button
            ghost
            size="small"
            icon={<CopyOutlined />}
            onClick={async () => {
              try {
                const text = await navigator.clipboard.readText()
                if (text) {
                  setInput(text)
                  message.success('已粘贴剪贴板内容')
                } else {
                  message.info('剪贴板是空的')
                }
              } catch {
                message.warning('浏览器不允许读取剪贴板，请手动粘贴')
              }
            }}
          >
            从剪贴板粘贴
          </Button>
          {input && (
            <Button ghost size="small" onClick={() => setInput('')}>
              清空
            </Button>
          )}
          <label
            style={{
              display: 'inline-flex',
              alignItems: 'center',
              gap: 6,
              cursor: 'pointer',
              fontSize: 12,
              border: '1px solid rgba(255,255,255,0.6)',
              borderRadius: 6,
              padding: '1px 10px',
              height: 24,
              color: '#fff',
            }}
          >
            <QrcodeOutlined />
            识别二维码图片
            <input
              type="file"
              accept="image/*"
              style={{ display: 'none' }}
              onChange={(e) => {
                const f = e.target.files?.[0]
                if (f) void decodeQrFile(f)
                e.target.value = ''
              }}
            />
          </label>
          {(dragging ? false : true) && (
            <Typography.Text style={{ color: 'rgba(255,255,255,0.75)', fontSize: 12 }}>
              也可以把链接或二维码截图拖进来
            </Typography.Text>
          )}
        </Space>
      </div>

      {recent.length > 0 && (
        <Space wrap size={8}>
          <Typography.Text type="secondary" style={{ fontSize: 12 }}>
            最近：
          </Typography.Text>
          {recent.map((r) => (
            <Tag
              key={r}
              style={{ cursor: 'pointer', borderRadius: 20, maxWidth: 380, overflow: 'hidden' }}
              onClick={() => {
                setInput(r)
                void doParse(r)
              }}
            >
              {r.length > 46 ? `${r.slice(0, 46)}…` : r}
            </Tag>
          ))}
        </Space>
      )}

      {!result && (
        <Row gutter={[14, 14]}>
          {[
            {
              icon: <UserAddOutlined />,
              step: '01',
              title: '导入网盘账号',
              desc: '夸克 / UC 复制 Cookie，阿里云盘填 refresh_token；凭证加密存在 NAS 本地。',
              action: hasAccount ? null : goAccounts,
              actionText: '去添加',
            },
            {
              icon: <LinkIcon />,
              step: '02',
              title: '粘贴分享链接',
              desc: '支持链接或整段分享文案，带提取码也能识别；可提取码弹窗补填。',
            },
            {
              icon: <NodeIndexOutlined />,
              step: '03',
              title: '选择文件与目录',
              desc: '勾选文件、指定 NAS 目录，多连接分片下载，可暂停续传、边下边看。',
            },
          ].map((item) => (
            <Col xs={24} md={8} key={item.step}>
              <Card variant="outlined" className="gezi-soft-card" styles={{ body: { padding: 18 } }}>
                <Space direction="vertical" size={6} style={{ width: '100%' }}>
                  <Space style={{ justifyContent: 'space-between', width: '100%' }}>
                    <div
                      style={{
                        width: 34,
                        height: 34,
                        borderRadius: 10,
                        background: 'rgba(91,91,214,0.10)',
                        color: '#5B5BD6',
                        display: 'grid',
                        placeItems: 'center',
                        fontSize: 16,
                      }}
                    >
                      {item.icon}
                    </div>
                    <span style={{ fontSize: 22, fontWeight: 700, opacity: 0.12 }}>
                      {item.step}
                    </span>
                  </Space>
                  <Typography.Text strong style={{ fontSize: 14 }}>
                    {item.title}
                  </Typography.Text>
                  <Typography.Text type="secondary" style={{ fontSize: 12, lineHeight: 1.6 }}>
                    {item.desc}
                  </Typography.Text>
                  {item.action && (
                    <Button size="small" type="link" style={{ paddingInline: 0 }} onClick={item.action}>
                      {item.actionText} →
                    </Button>
                  )}
                </Space>
              </Card>
            </Col>
          ))}
        </Row>
      )}

      <div ref={resultRef}>
      {result && (
        <Card
          variant="outlined"
          styles={{ body: { paddingTop: 14 } }}
          title={
            <Space wrap>
              <div
                className="gezi-pan-badge"
                style={{ background: panMeta[result.pan].color, width: 30, height: 30, fontSize: 11 }}
              >
                {panMeta[result.pan].short}
              </div>
              <span>{panMeta[result.pan].label}</span>
              <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                分享 ID：{result.share_id}
              </Typography.Text>
              {result.total > 0 && (
                <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                  共 {result.total} 项
                </Typography.Text>
              )}
            </Space>
          }
          extra={
            <Tooltip title="重新拉取当前目录">
              <Button
                size="small"
                icon={<ReloadOutlined />}
                loading={loadingEntries}
                onClick={() => result && loadEntries(result.share_key, currentDir)}
              >
                刷新
              </Button>
            </Tooltip>
          }
        >
          <Breadcrumb
            style={{ marginBottom: 12 }}
            items={dirStack.map((d, i) => ({
              title:
                i === dirStack.length - 1 ? (
                  <span>{d.name}</span>
                ) : (
                  <a onClick={() => jumpTo(i)}>{d.name}</a>
                ),
            }))}
          />

          <Table<FileEntry>
            rowKey="fid"
            size="middle"
            loading={loadingEntries}
            dataSource={entries}
            columns={columns}
            pagination={{ pageSize: 100, hideOnSinglePage: true, showSizeChanger: false }}
            rowSelection={{
              selectedRowKeys: selected,
              onChange: (keys, rows) => {
                setSelected(keys as string[])
                setSelectedRows((rows as FileEntry[]).filter((r) => !r.is_dir))
              },
              getCheckboxProps: (r) => ({ disabled: r.is_dir }),
            }}
            locale={{
              emptyText: (
                <Empty
                  image={Empty.PRESENTED_IMAGE_SIMPLE}
                  description="这个目录是空的"
                />
              ),
            }}
          />

          <div
            style={{
              marginTop: 16,
              padding: '12px 14px',
              borderRadius: 12,
              background: 'rgba(91,91,214,0.06)',
              display: 'flex',
              gap: 12,
              alignItems: 'center',
              flexWrap: 'wrap',
              justifyContent: 'space-between',
            }}
          >
            <Space wrap>
              <Button size="small" onClick={selectAllFiles}>
                全选文件
              </Button>
              <Button
                size="small"
                disabled={!selectedRows.length}
                onClick={() => {
                  setSelected([])
                  setSelectedRows([])
                }}
              >
                取消选择
              </Button>
              <Typography.Text strong>
                已选 {selectedRows.length} 个文件
              </Typography.Text>
              {selectedRows.length > 0 && (
                <Typography.Text type="secondary">共 {fmtBytes(totalSelected)}</Typography.Text>
              )}
            </Space>
            <Space wrap>
              <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                <FolderOpenOutlined /> 下载到
              </Typography.Text>
              <Tooltip title={destDir || defaultDir || '应用默认目录'}>
                <Typography.Text
                  ellipsis
                  style={{ maxWidth: 280, fontSize: 12, background: 'rgba(0,0,0,0.04)', padding: '2px 8px', borderRadius: 6 }}
                >
                  {destDir || defaultDir || '应用默认目录'}
                </Typography.Text>
              </Tooltip>
              <Button size="small" onClick={() => setDirOpen(true)}>
                选择目录
              </Button>
              <Button
                type="primary"
                size="large"
                icon={<CloudDownloadOutlined />}
                loading={creating}
                disabled={!selectedRows.length}
                onClick={() => startDownload()}
              >
                开始下载
              </Button>
            </Space>
          </div>
        </Card>
      )}
      </div>

      <DirPicker
        open={dirOpen}
        value={destDir}
        onClose={() => setDirOpen(false)}
        onOk={(p) => {
          setDestDir(p)
          setDirOpen(false)
        }}
      />

      <Modal
        open={passOpen}
        title={
          <Space>
            <LockOutlined />
            这个分享需要提取码
          </Space>
        }
        okText="确认解析"
        cancelText="取消"
        onCancel={() => setPassOpen(false)}
        onOk={() => {
          setPassOpen(false)
          void doParse(`${input} 提取码：${passcode}`)
        }}
        destroyOnHidden
      >
        <Space direction="vertical" style={{ width: '100%' }}>
          <Input
            placeholder="请输入提取码（4 位）"
            value={passcode}
            maxLength={16}
            onChange={(e) => setPasscode(e.target.value)}
            onPressEnter={() => {
              setPassOpen(false)
              void doParse(`${input} 提取码：${passcode}`)
            }}
          />
          <Typography.Text type="secondary" style={{ fontSize: 12 }}>
            也可以直接在链接后面带上，例如：https://pan.quark.cn/s/xxxx?pwd=abcd
          </Typography.Text>
        </Space>
      </Modal>
    </Space>
  )
}
