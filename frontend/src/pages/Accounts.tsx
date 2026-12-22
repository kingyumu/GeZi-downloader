import {
  CheckCircleFilled,
  DeleteOutlined,
  PlusOutlined,
  StarFilled,
  StarOutlined,
  UserOutlined,
} from '@ant-design/icons'
import {
  App as AntApp,
  Avatar,
  Collapse,
  Input,
  Modal,
  Popconfirm,
  Segmented,
  Space,
  Switch,
  Typography,
} from 'antd'
import { useEffect, useMemo, useState } from 'react'
import { api } from '../api'
import type { Account, PanKind } from '../types'
import { panMeta, timeAgo } from '../util'

interface Props {
  accounts: Account[]
  onChanged: () => void
}

const pans: PanKind[] = ['quark', 'uc', 'aliyun']

export default function Accounts({ accounts, onChanged }: Props) {
  const { message } = AntApp.useApp()
  const [open, setOpen] = useState(false)
  const [pan, setPan] = useState<PanKind>('quark')
  const [cookie, setCookie] = useState('')
  const [refreshToken, setRefreshToken] = useState('')
  const [accessToken, setAccessToken] = useState('')
  const [name, setName] = useState('')
  const [submitting, setSubmitting] = useState(false)
  const [defaults, setDefaults] = useState<Record<string, string>>({})

  useEffect(() => {
    void api
      .settings()
      .then((s) => setDefaults(s.default_accounts || {}))
      .catch(() => {})
  }, [])

  const grouped = useMemo(() => {
    const m: Record<string, Account[]> = { quark: [], uc: [], aliyun: [] }
    for (const a of accounts) (m[a.pan] ||= []).push(a)
    return m
  }, [accounts])

  const submit = async () => {
    setSubmitting(true)
    try {
      await api.addAccount({
        pan,
        cookie,
        refresh_token: refreshToken,
        access_token: accessToken,
        name,
      })
      message.success('账号已保存并通过校验')
      setOpen(false)
      setCookie('')
      setRefreshToken('')
      setAccessToken('')
      setName('')
      onChanged()
    } catch (e) {
      message.error((e as Error).message)
    } finally {
      setSubmitting(false)
    }
  }

  return (
    <Space direction="vertical" size={18} style={{ width: '100%' }}>
      <div className="group-footer" style={{ padding: '0 4px', margin: '0 0 14px' }}>
        Cookie 与 refresh_token 使用 AES-256-GCM 加密后保存在这台 NAS 上，不会回传到浏览器。
      </div>

      {pans.map((p) => {
        const list = grouped[p] || []
        const meta = panMeta[p]
        return (
          <div className="group" key={p}>
            <div className="group-header">{meta.label}</div>
            <div className="group-body">
              {list.length === 0 ? (
                <div className="row">
                  <span className="row-sub">还没有导入账号</span>
                </div>
              ) : (
                list.map((a) => (
                  <div key={a.id} className="row">
                    <Avatar
                      size={34}
                      src={a.avatar || undefined}
                      icon={!a.avatar ? <UserOutlined /> : undefined}
                      style={{ background: 'var(--fill)', color: 'var(--label-2)' }}
                    >
                      {a.name?.slice(0, 1)}
                    </Avatar>
                    <span className="row-main">
                      <span className="row-title" style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                        {a.name || '未命名账号'}
                        {defaults[a.pan] === a.id && (
                          <span className="pill blue">
                            <StarFilled /> 默认
                          </span>
                        )}
                      </span>
                      <span className="row-sub">
                        更新于 {timeAgo(a.updated_at)} · <CheckCircleFilled style={{ color: 'var(--green)' }} /> 已校验
                      </span>
                    </span>
                    <span className="row-actions">
                      <button
                        className="btn-text"
                        aria-label="设为默认账号"
                        onClick={async () => {
                          try {
                            await api.setDefaultAccount(a.id)
                            setDefaults((d) => ({ ...d, [a.pan]: a.id }))
                            message.success('已设为默认账号')
                          } catch (e) {
                            message.error((e as Error).message)
                          }
                        }}
                      >
                        {defaults[a.pan] === a.id ? <StarFilled /> : <StarOutlined />}
                      </button>
                      <button
                        className="btn-text"
                        onClick={async () => {
                          try {
                            const r = await api.checkAccount(a.id)
                            message.success(`登录态有效：${r.name}`)
                          } catch (e) {
                            message.error((e as Error).message)
                          }
                        }}
                      >
                        校验
                      </button>
                      <Popconfirm
                        title="删除账号？"
                        description="相关任务仍会继续，但失败后无法重新取链。"
                        okText="删除"
                        cancelText="取消"
                        onConfirm={async () => {
                          try {
                            await api.deleteAccount(a.id)
                            message.success('已删除')
                            onChanged()
                          } catch (e) {
                            message.error((e as Error).message)
                          }
                        }}
                      >
                        <button className="btn-text danger" aria-label={`删除 ${a.name}`}>
                          <DeleteOutlined />
                        </button>
                      </Popconfirm>
                    </span>
                  </div>
                ))
              )}
              <button
                className="row row-link"
                onClick={() => {
                  setPan(p)
                  setOpen(true)
                }}
              >
                <PlusOutlined style={{ color: 'var(--accent-text)' }} />
                <span className="row-title" style={{ color: 'var(--accent-text)', fontWeight: 500 }}>
                  导入{meta.label}账号
                </span>
              </button>
            </div>
          </div>
        )
      })}

      <Modal
        open={open}
        title={`导入 ${panMeta[pan].label} 账号`}
        onCancel={() => setOpen(false)}
        onOk={submit}
        okText="校验并保存"
        confirmLoading={submitting}
        width={620}
        destroyOnHidden
      >
        <Space direction="vertical" size={16} style={{ width: '100%' }}>
          <Segmented
            block
            value={pan}
            onChange={(v) => setPan(v as PanKind)}
            options={pans.map((p) => ({ label: panMeta[p].label, value: p }))}
          />

          {pan === 'quark' || pan === 'uc' ? (
            <>
              <div>
                <div className="group-header" style={{ paddingLeft: 0 }}>
                  Cookie
                </div>
                <Input.TextArea
                  rows={4}
                  value={cookie}
                  onChange={(e) => setCookie(e.target.value)}
                  placeholder="粘贴从请求头复制的完整 Cookie（需包含 __puus=...）"
                  spellCheck={false}
                />
              </div>
              <Collapse
                size="small"
                items={[
                  {
                    key: 'how',
                    label: <span style={{ fontSize: 13 }}>怎么拿到 Cookie？</span>,
                    children: (
                      <Space direction="vertical" size={6} style={{ fontSize: 13 }}>
                        <span>
                          1. 浏览器登录 {pan === 'quark' ? 'pan.quark.cn' : 'drive.uc.cn'}（网页版）
                        </span>
                        <span>2. 按 F12 打开开发者工具，切换到「Network / 网络」面板并刷新页面</span>
                        <span>3. 任选一条请求，在「请求头 / Request Headers」中复制完整的 Cookie 值</span>
                        <span>4. 粘贴到上方输入框，点击「校验并保存」</span>
                      </Space>
                    ),
                  },
                ]}
              />
            </>
          ) : (
            <>
              <div>
                <div className="group-header" style={{ paddingLeft: 0 }}>
                  refresh_token
                </div>
                <Input.TextArea
                  rows={3}
                  value={refreshToken}
                  onChange={(e) => setRefreshToken(e.target.value)}
                  placeholder="粘贴 refresh_token（程序会自动轮换并保存最新值）"
                  spellCheck={false}
                />
              </div>
              <div>
                <div className="group-header" style={{ paddingLeft: 0 }}>
                  access_token（可选）
                </div>
                <Input
                  value={accessToken}
                  onChange={(e) => setAccessToken(e.target.value)}
                  placeholder="网页登录只拿到短期令牌时填这里"
                  spellCheck={false}
                />
              </div>
              <Collapse
                size="small"
                items={[
                  {
                    key: 'how',
                    label: <span style={{ fontSize: 13 }}>怎么拿到 refresh_token？</span>,
                    children: (
                      <Typography.Paragraph style={{ fontSize: 13, marginBottom: 0 }}>
                        登录 alipan.com 后，从浏览器网络请求的 token 响应里复制 refresh_token 字段；
                        或使用阿里云盘开放平台的 OAuth 授权流程获取。
                      </Typography.Paragraph>
                    ),
                  },
                ]}
              />
              <Space>
                <Switch size="small" disabled />
                <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                  设备签名会由程序本地生成并自动注册
                </Typography.Text>
              </Space>
            </>
          )}

          <div>
            <div className="group-header" style={{ paddingLeft: 0 }}>
              备注名（可选）
            </div>
            <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="例如：主账号" />
          </div>

          <Typography.Text type="secondary" style={{ fontSize: 12 }}>
            保存前会真实请求一次账号信息做校验，失败不会落库。
          </Typography.Text>
        </Space>
      </Modal>
    </Space>
  )
}
