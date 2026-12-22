import {
  LeftOutlined,
  RightOutlined,
  CloudDownloadOutlined,
  CopyOutlined,
  FileImageOutlined,
  FileOutlined,
  FileTextOutlined,
  FileZipOutlined,
  FolderFilled,
  LinkOutlined,
  LockOutlined,
  QrcodeOutlined,
  StarOutlined,
  DeleteOutlined,
  ReloadOutlined,
  SoundOutlined,
  VideoCameraOutlined,
} from '@ant-design/icons'
import {
  Alert,
  App as AntApp,
  Checkbox,
  Empty,
  Input,
  Modal,
  Space,
  Typography,
} from 'antd'
import { useEffect, useMemo, useRef, useState } from 'react'
import { api } from '../api'
import DirPicker from '../components/DirPicker'
import type { Account, Favorite, FileEntry, ParseResult, Settings } from '../types'
import { fileIcon, fmtBytes, fmtTime, panMeta } from '../util'

interface Props {
  accounts: Account[]
  settings: Settings
  onTasksCreated: () => void
  goAccounts: () => void
  goTasks: () => void
}

function fileIconNode(name: string, isDir: boolean) {
  if (isDir) return <FolderFilled style={{ color: '#f5b942', fontSize: 18 }} />
  switch (fileIcon(name)) {
    case 'video':
      return <VideoCameraOutlined style={{ color: 'var(--accent-text)', fontSize: 17 }} />
    case 'audio':
      return <SoundOutlined style={{ color: 'var(--green)', fontSize: 17 }} />
    case 'image':
      return <FileImageOutlined style={{ color: 'var(--orange)', fontSize: 17 }} />
    case 'archive':
      return <FileZipOutlined style={{ color: '#a15c00', fontSize: 17 }} />
    case 'doc':
      return <FileTextOutlined style={{ color: '#2f7ed8', fontSize: 17 }} />
    default:
      return <FileOutlined style={{ color: 'var(--label-3)', fontSize: 17 }} />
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
  const [defaultDir, setDefaultDir] = useState('')
  const [dirOpen, setDirOpen] = useState(false)
  const [creating, setCreating] = useState(false)
  const [passOpen, setPassOpen] = useState(false)
  const [passcode, setPasscode] = useState('')
  const [dragging, setDragging] = useState(false)
  const [recent, setRecent] = useState<string[]>([])
  const [favorites, setFavorites] = useState<Favorite[]>([])
  const resultRef = useRef<HTMLDivElement>(null)

  const currentDir = dirStack[dirStack.length - 1]?.fid || '0'
  const hasAccount = accounts.length > 0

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
    void api
      .favorites()
      .then(setFavorites)
      .catch(() => {})
  }, [])

  useEffect(() => {
    if (result) resultRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' })
  }, [result])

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
      message.success(`已解析，共 ${r.entries.length} 项`)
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

  const toggleFile = (r: FileEntry) => {
    if (r.is_dir) return
    setSelected((keys) => {
      const next = keys.includes(r.fid) ? keys.filter((k) => k !== r.fid) : [...keys, r.fid]
      setSelectedRows((rows) => {
        const map = new Map(rows.map((x) => [x.fid, x]))
        if (next.includes(r.fid)) map.set(r.fid, r)
        else map.delete(r.fid)
        return [...map.values()]
      })
      return next
    })
  }

  const selectAllFiles = async () => {
    if (!result) return
    setLoadingEntries(true)
    try {
      const all: FileEntry[] = []
      for (let page = 1; page <= 20; page++) {
        const r = await api.entries(result.share_key, currentDir, page, 100)
        all.push(...r.entries)
        if (r.entries.length < 100 || all.length >= r.total) break
      }
      const files = all.filter((e) => !e.is_dir)
      if (all.length > entries.length) setEntries(all)
      setSelected(files.map((f) => f.fid))
      setSelectedRows(files)
      message.success(`已选中 ${files.length} 个文件`)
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

  const doCreate = async (onExists: import('../types').OnExists, force = false) => {
    if (!result) return
    setCreating(true)
    try {
      const r = await api.createTasks({
        share_key: result.share_key,
        files: selectedRows,
        dest_dir: destDir,
        force,
        on_exists: onExists,
      })
      const skipped = r.tasks.filter((t) => t.skipped).length
      if (skipped > 0) {
        message.success(`已创建 ${r.tasks.length - skipped} 个任务，${skipped} 个已存在被跳过`)
      } else {
        message.success(`已创建 ${r.tasks.length} 个任务`)
      }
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
          onOk: () => doCreate(onExists, true),
        })
      } else {
        message.error(msg)
      }
    } finally {
      setCreating(false)
    }
  }

  const startDownload = async () => {
    if (!result) return
    if (!selectedRows.length) {
      message.warning('请先选择要下载的文件')
      return
    }
    setCreating(true)
    try {
      // 先探测目标目录里有没有同名文件，按大小是否一致给出处理选项
      const check = await api.checkExisting({ files: selectedRows, dest_dir: destDir })
      const same = check.existing.filter((e) => e.same_size)
      const diff = check.existing.filter((e) => !e.same_size)
      if (check.existing.length === 0) {
        setCreating(false)
        await doCreate('auto')
        return
      }
      setCreating(false)
      let dialog: ReturnType<typeof modal.confirm> | null = null
      const close = () => dialog?.destroy()
      const choose = (strategy: import('../types').OnExists) => {
        close()
        void doCreate(strategy)
      }
      dialog = modal.confirm({
        title: '目标目录已有同名文件',
        width: 560,
        content: (
          <div style={{ fontSize: 13 }}>
            <Typography.Paragraph style={{ marginBottom: 8 }}>
              检测到 {same.length} 个文件大小一致（已下载完整），{diff.length} 个大小不一致。
            </Typography.Paragraph>
            {same.slice(0, 3).map((e) => (
              <div key={e.path} className="row-sub" style={{ whiteSpace: 'normal' }}>
                ✓ {e.name}（{fmtBytes(e.local_size)}，将跳过）
              </div>
            ))}
            {diff.slice(0, 3).map((e) => (
              <div key={e.path} className="row-sub" style={{ whiteSpace: 'normal' }}>
                ! {e.name}（本地 {fmtBytes(e.local_size)} / 远端 {fmtBytes(e.remote_size)}）
              </div>
            ))}
            <Typography.Paragraph type="secondary" style={{ fontSize: 12, marginTop: 10, marginBottom: 0 }}>
              选择「跳过并另存」：大小一致的跳过，大小不一致的另存为 (1)，不覆盖任何现有文件。
            </Typography.Paragraph>
          </div>
        ),
        onOk: () => choose('auto'),
        onCancel: () => close(),
        footer: () => (
          <div style={{ display: 'flex', gap: 8, justifyContent: 'flex-end', flexWrap: 'wrap' }}>
            <button className="btn-quiet" onClick={close}>
              取消
            </button>
            <button className="btn-quiet" onClick={() => choose('overwrite')}>
              全部覆盖
            </button>
            <button className="btn-quiet" onClick={() => choose('rename')}>
              全部另存
            </button>
            <button className="btn-primary" onClick={() => choose('auto')}>
              跳过并另存
            </button>
          </div>
        ),
      })
    } catch (e) {
      setCreating(false)
      message.error((e as Error).message)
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

  return (
    <Space direction="vertical" size={18} style={{ width: '100%' }}>
      {!hasAccount && (
        <Alert
          type="warning"
          showIcon
          message="先添加一个网盘账号"
          description="夸克 / UC 用 Cookie，阿里云盘用 refresh_token。"
          action={<button className="btn-text" onClick={goAccounts}>去添加</button>}
        />
      )}

      <div
        className="group"
        style={dragging ? { outline: '2px solid var(--accent)', outlineOffset: -2 } : undefined}
        onDragOver={(e) => {
          e.preventDefault()
          setDragging(true)
        }}
        onDragLeave={() => setDragging(false)}
        onDrop={onDrop}
      >
        <div className="field-row">
          <Input
            variant="borderless"
            prefix={<LinkOutlined />}
            placeholder="粘贴分享链接或分享文案"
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
          <button className="btn-primary" onClick={() => doParse(input)} disabled={parsing}>
            {parsing ? '解析中' : '解析'}
          </button>
        </div>
        <div className="chips" style={{ borderTop: '0.5px solid var(--separator)' }}>
          <button
            className="chip"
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
                message.warning('浏览器不允许读取剪贴板')
              }
            }}
          >
            <CopyOutlined /> 粘贴
          </button>
          <label className="chip" style={{ cursor: 'pointer' }}>
            <QrcodeOutlined /> 二维码图片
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
          {input && (
            <>
              <button
                className="chip"
                onClick={async () => {
                  try {
                    await api.addFavorite(input, result?.share_id || '')
                    setFavorites(await api.favorites())
                    message.success('已收藏')
                  } catch (e) {
                    message.error((e as Error).message)
                  }
                }}
              >
                <StarOutlined /> 收藏
              </button>
              <button className="chip" onClick={() => setInput('')}>
                清空
              </button>
            </>
          )}
        </div>
        {recent.length > 0 && (
          <div className="chips" style={{ borderTop: '0.5px solid var(--separator)', paddingTop: 8 }}>
            <span style={{ fontSize: 12, color: 'var(--label-2)', alignSelf: 'center' }}>最近</span>
            {recent.map((r) => (
              <button
                key={r}
                className="chip"
                onClick={() => {
                  setInput(r)
                  void doParse(r)
                }}
              >
                {r.length > 42 ? `${r.slice(0, 42)}…` : r}
              </button>
            ))}
          </div>
        )}
      </div>

      {!result && favorites.length > 0 && (
        <div className="group">
          <div className="group-header">收藏的分享</div>
          <div className="group-body">
            {favorites.map((f) => (
              <div key={f.id} className="row">
                <span className="icon-tile amber">
                  <StarOutlined />
                </span>
                <button
                  className="row-main"
                  style={{ background: 'none', border: 0, textAlign: 'left', cursor: 'pointer' }}
                  onClick={() => {
                    setInput(f.url)
                    void doParse(f.url)
                  }}
                >
                  <span className="row-title" style={{ display: 'block' }}>
                    {f.title ? `分享 ${f.title}` : f.url}
                  </span>
                  <span className="row-sub">{f.url}</span>
                </button>
                <button
                  className="btn-text danger"
                  aria-label="删除收藏"
                  onClick={async () => {
                    await api.deleteFavorite(f.id).catch(() => {})
                    setFavorites((x) => x.filter((i) => i.id !== f.id))
                  }}
                >
                  <DeleteOutlined />
                </button>
              </div>
            ))}
          </div>
        </div>
      )}

      {!result && (
        <>
          <div className="group">
            <div className="group-header">开始使用</div>
            <div className="group-body">
              <button className="row row-link" onClick={goAccounts}>
                <span className="icon-tile">
                  <CloudDownloadOutlined />
                </span>
                <span className="row-main">
                  <span className="row-title" style={{ display: 'block' }}>
                    导入网盘账号
                  </span>
                  <span className="row-sub">夸克 / UC 复制 Cookie，阿里填 refresh_token</span>
                </span>
                <RightOutlined style={{ color: 'var(--label-3)' }} />
              </button>
              <div className="row">
                <span className="icon-tile">
                  <LinkOutlined />
                </span>
                <span className="row-main">
                  <span className="row-title" style={{ display: 'block' }}>
                    粘贴分享链接
                  </span>
                  <span className="row-sub">支持整段分享文案与提取码，自动识别网盘</span>
                </span>
              </div>
              <div className="row">
                <span className="icon-tile">
                  <FolderFilled style={{ color: '#f5b942' }} />
                </span>
                <span className="row-main">
                  <span className="row-title" style={{ display: 'block' }}>
                    选择文件与目录
                  </span>
                  <span className="row-sub">多连接分片下载，可暂停续传、边下边看</span>
                </span>
              </div>
            </div>
          </div>
        </>
      )}

      {result && (
        <div ref={resultRef} style={{ scrollMarginTop: 64 }}>
          <div className="group">
            <div className="row">
              <span
                className="icon-tile"
                style={{ background: panMeta[result.pan].color, color: '#fff', fontWeight: 700 }}
              >
                {panMeta[result.pan].short}
              </span>
              <span className="row-main">
                <span className="row-title" style={{ display: 'block' }}>
                  {panMeta[result.pan].label}
                </span>
                <span className="row-sub">
                  分享 ID {result.share_id}
                  {result.total > 0 ? ` · 共 ${result.total} 项` : ''}
                </span>
              </span>
              <button
                className="btn-text"
                onClick={() => result && loadEntries(result.share_key, currentDir)}
              >
                <ReloadOutlined /> 刷新
              </button>
            </div>

            {dirStack.length > 1 && (
              <button
                className="row row-link"
                onClick={() => {
                  if (!result) return
                  const idx = dirStack.length - 2
                  setDirStack((s) => s.slice(0, idx + 1))
                  void loadEntries(result.share_key, dirStack[idx].fid)
                }}
                style={{ borderTop: '0.5px solid var(--separator)' }}
              >
                <LeftOutlined style={{ color: 'var(--accent-text)' }} />
                <span className="row-title" style={{ color: 'var(--accent-text)', fontWeight: 500 }}>
                  返回上一级
                </span>
                <span className="row-value">{dirStack[dirStack.length - 1].name}</span>
              </button>
            )}
          </div>

          <div className="group">
            <div className="group-header">
              {dirStack.length === 1 ? '分享内容' : dirStack[dirStack.length - 1].name}
            </div>
            <div className="group-body">
              {loadingEntries ? (
                <div className="row">
                  <span className="row-sub">正在加载…</span>
                </div>
              ) : entries.length === 0 ? (
                <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="这个目录是空的" style={{ padding: 24 }} />
              ) : (
                entries.map((e) => (
                  <div
                    key={e.fid}
                    className={`row ${e.is_dir ? 'row-link' : ''}`}
                    onClick={() => (e.is_dir ? enterDir(e.fid, e.name) : toggleFile(e))}
                  >
                    {!e.is_dir && (
                      <Checkbox
                        checked={selected.includes(e.fid)}
                        onChange={() => toggleFile(e)}
                        onClick={(ev) => ev.stopPropagation()}
                        aria-label={`选择 ${e.name}`}
                      />
                    )}
                    {fileIconNode(e.name, e.is_dir)}
                    <span className="row-main">
                      <span className="row-title" style={{ display: 'block' }}>
                        {e.name}
                      </span>
                      <span className="row-sub">
                        {e.is_dir ? `文件夹 · ${fmtTime(e.updated_at)}` : `${fmtBytes(e.size)} · ${fmtTime(e.updated_at)}`}
                      </span>
                    </span>
                    {e.is_dir && <RightOutlined style={{ color: 'var(--label-3)' }} />}
                  </div>
                ))
              )}
            </div>
            {entries.some((e) => !e.is_dir) && (
              <div style={{ padding: '8px 16px', borderTop: '0.5px solid var(--separator)' }}>
                <button className="btn-text" onClick={selectAllFiles}>
                  全选文件
                </button>
                {selectedRows.length > 0 && (
                  <button
                    className="btn-text"
                    onClick={() => {
                      setSelected([])
                      setSelectedRows([])
                    }}
                  >
                    取消选择
                  </button>
                )}
              </div>
            )}
          </div>

          <div className="group">
            <div className="row">
              <span className="row-main">
                <span className="row-title" style={{ display: 'block' }}>
                  已选 {selectedRows.length} 个文件
                </span>
                <span className="row-sub">
                  {selectedRows.length > 0 ? `共 ${fmtBytes(totalSelected)}` : '点击文件行即可勾选'}
                </span>
              </span>
            </div>
            <button className="row row-link" onClick={() => setDirOpen(true)}>
              <span className="icon-tile">
                <FolderFilled style={{ color: '#f5b942' }} />
              </span>
              <span className="row-main">
                <span className="row-title" style={{ display: 'block' }}>
                  下载到
                </span>
                <span className="row-sub">{destDir || defaultDir || '应用默认目录'}</span>
              </span>
              <RightOutlined style={{ color: 'var(--label-3)' }} />
            </button>
            <div style={{ padding: 12 }}>
              <button
                className="btn-primary block"
                onClick={() => startDownload()}
                disabled={!selectedRows.length || creating}
              >
                {creating ? '正在创建任务…' : `开始下载${selectedRows.length ? `（${selectedRows.length}）` : ''}`}
              </button>
            </div>
          </div>
        </div>
      )}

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
            <LockOutlined /> 这个分享需要提取码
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
        <Typography.Paragraph type="secondary" style={{ fontSize: 13 }}>
          也可以直接在链接后带上，例如 https://pan.quark.cn/s/xxxx?pwd=abcd
        </Typography.Paragraph>
        <Input
          placeholder="请输入提取码"
          value={passcode}
          maxLength={16}
          onChange={(e) => setPasscode(e.target.value)}
          onPressEnter={() => {
            setPassOpen(false)
            void doParse(`${input} 提取码：${passcode}`)
          }}
        />
      </Modal>
    </Space>
  )
}
