import {
  CheckCircleTwoTone,
  DeleteOutlined,
  KeyOutlined,
  PlusOutlined,
  StarFilled,
  StarOutlined,
  SafetyCertificateOutlined,
  UserOutlined,
} from '@ant-design/icons'
import {
  Alert,
  App as AntApp,
  Avatar,
  Button,
  Card,
  Col,
  Collapse,
  Descriptions,
  Empty,
  Input,
  Modal,
  Popconfirm,
  Row,
  Segmented,
  Space,
  Tag,
  Tooltip,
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

  const openFor = (p: PanKind) => {
    setPan(p)
    setOpen(true)
  }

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

  const label = (text: string, required = false) => (
    <div style={{ marginBottom: 6 }}>
      <Typography.Text strong style={{ fontSize: 13 }}>
        {text}
      </Typography.Text>
      {required && (
        <Typography.Text type="danger" style={{ marginLeft: 4, fontSize: 13 }}>
          *
        </Typography.Text>
      )}
    </div>
  )

  return (
    <Space direction="vertical" size={16} style={{ width: '100%' }}>
      <Alert
        type="info"
        showIcon
        icon={<SafetyCertificateOutlined />}
        message="凭证只保存在这台 NAS 上"
        description="Cookie / refresh_token 使用 AES-256-GCM 加密后落库，只在服务端调用网盘接口，不会回传到浏览器。"
      />

      <Row gutter={[14, 14]}>
        {pans.map((p) => {
          const list = grouped[p] || []
          const meta = panMeta[p]
          return (
            <Col xs={24} md={8} key={p} style={{ display: 'flex' }}>
              <Card
                variant="outlined"
                className="gezi-soft-card"
                style={{ width: '100%', height: '100%' }}
                styles={{
                  body: { padding: 18, display: 'flex', flexDirection: 'column', gap: 12 },
                }}
                title={
                  <Space>
                    <div
                      className="gezi-pan-badge"
                      style={{ background: meta.color, fontSize: list.length ? 13 : 14 }}
                    >
                      {meta.short}
                    </div>
                    <span>{meta.label}</span>
                    {list.length > 0 && (
                      <Tag style={{ borderRadius: 20, marginInlineStart: 2 }}>{list.length} 个</Tag>
                    )}
                  </Space>
                }
                extra={
                  <Tooltip title="导入账号">
                    <Button
                      type="text"
                      size="small"
                      icon={<PlusOutlined />}
                      onClick={() => openFor(p)}
                    />
                  </Tooltip>
                }
              >
                {list.length === 0 ? (
                  <div
                    style={{
                      flex: 1,
                      display: 'grid',
                      placeItems: 'center',
                      minHeight: 150,
                    }}
                  >
                    <Empty
                      image={Empty.PRESENTED_IMAGE_SIMPLE}
                      description={
                        <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                          还没有导入账号
                        </Typography.Text>
                      }
                    >
                      <Button size="small" type="primary" ghost onClick={() => openFor(p)}>
                        导入
                      </Button>
                    </Empty>
                  </div>
                ) : (
                  <Space direction="vertical" style={{ width: '100%' }} size={8}>
                    {list.map((a) => (
                      <div
                        key={a.id}
                        style={{
                          display: 'flex',
                          alignItems: 'center',
                          gap: 10,
                          padding: '10px 12px',
                          borderRadius: 10,
                          border: '1px solid rgba(140,140,160,0.16)',
                          background: 'rgba(140,140,160,0.04)',
                        }}
                      >
                        <Avatar
                          size={36}
                          src={a.avatar || undefined}
                          icon={!a.avatar ? <UserOutlined /> : undefined}
                          style={{ background: 'rgba(91,91,214,0.16)', color: '#5B5BD6' }}
                        >
                          {a.name?.slice(0, 1)}
                        </Avatar>
                        <div style={{ flex: 1, minWidth: 0 }}>
                          <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                            <Typography.Text strong ellipsis style={{ maxWidth: 120 }}>
                              {a.name || '未命名账号'}
                            </Typography.Text>
                            <CheckCircleTwoTone twoToneColor="#12B76A" />
                            {defaults[a.pan] === a.id && (
                              <Tag color="blue" style={{ borderRadius: 20, marginInlineEnd: 0 }}>
                                默认
                              </Tag>
                            )}
                          </div>
                          <Typography.Text type="secondary" style={{ fontSize: 11 }}>
                            更新于 {timeAgo(a.updated_at)}
                          </Typography.Text>
                        </div>
                        <Space size={0}>
                          <Tooltip title={defaults[a.pan] === a.id ? '已是默认账号' : '设为默认账号'}>
                            <Button
                              type="text"
                              size="small"
                              icon={
                                defaults[a.pan] === a.id ? (
                                  <StarFilled style={{ color: '#F5B942' }} />
                                ) : (
                                  <StarOutlined />
                                )
                              }
                              onClick={async () => {
                                try {
                                  await api.setDefaultAccount(a.id)
                                  setDefaults((d) => ({ ...d, [a.pan]: a.id }))
                                  message.success('已设为该网盘的默认账号')
                                } catch (e) {
                                  message.error((e as Error).message)
                                }
                              }}
                            />
                          </Tooltip>
                          <Tooltip title="校验登录态">
                            <Button
                              type="text"
                              size="small"
                              icon={<KeyOutlined />}
                              onClick={async () => {
                                try {
                                  const r = await api.checkAccount(a.id)
                                  message.success(`登录态有效：${r.name}`)
                                } catch (e) {
                                  message.error((e as Error).message)
                                }
                              }}
                            />
                          </Tooltip>
                          <Popconfirm
                            title="删除账号？"
                            description="相关下载任务仍会继续，但失败后无法重新取链。"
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
                            <Tooltip title="删除">
                              <Button type="text" size="small" danger icon={<DeleteOutlined />} />
                            </Tooltip>
                          </Popconfirm>
                        </Space>
                      </div>
                    ))}
                  </Space>
                )}
              </Card>
            </Col>
          )
        })}
      </Row>

      <Modal
        open={open}
        title={`导入 ${panMeta[pan].label} 账号`}
        onCancel={() => setOpen(false)}
        onOk={submit}
        okText="校验并保存"
        confirmLoading={submitting}
        width={660}
        destroyOnHidden
      >
        <Space direction="vertical" size={16} style={{ width: '100%' }}>
          <Segmented
            block
            size="large"
            value={pan}
            onChange={(v) => setPan(v as PanKind)}
            options={pans.map((p) => ({ label: panMeta[p].label, value: p }))}
          />

          {pan === 'quark' || pan === 'uc' ? (
            <>
              <div>
                {label('Cookie', true)}
                <Input.TextArea
                  rows={4}
                  value={cookie}
                  onChange={(e) => setCookie(e.target.value)}
                  placeholder="粘贴完整 Cookie，至少包含 __puus=..."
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
                      <Space direction="vertical" size={6} style={{ fontSize: 12 }}>
                        <span>
                          1. 浏览器登录 {pan === 'quark' ? 'pan.quark.cn' : 'drive.uc.cn'}（网页版）
                        </span>
                        <span>2. F12 → Application / 存储 → Cookies → 选中对应域名</span>
                        <span>3. 复制 __puus 的值；也可以整行全选复制</span>
                        <Typography.Text type="secondary">
                          Cookie 等同于登录态，请只保存在自己的设备上。
                        </Typography.Text>
                      </Space>
                    ),
                  },
                ]}
              />
            </>
          ) : (
            <>
              <div>
                {label('refresh_token', true)}
                <Input.TextArea
                  rows={3}
                  value={refreshToken}
                  onChange={(e) => setRefreshToken(e.target.value)}
                  placeholder="粘贴 refresh_token（程序会自动轮换并保存最新值）"
                  spellCheck={false}
                />
              </div>
              <div>
                {label('access_token（可选，网页登录只拿到短期令牌时填这里）')}
                <Input
                  value={accessToken}
                  onChange={(e) => setAccessToken(e.target.value)}
                  placeholder="eyJhbGciOi..."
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
                      <Descriptions column={1} size="small" style={{ fontSize: 12 }}>
                        <Descriptions.Item label="方式一">
                          登录 alipan.com 后，从浏览器网络请求的 token 响应里复制 refresh_token 字段。
                        </Descriptions.Item>
                        <Descriptions.Item label="方式二">
                          使用阿里云盘开放平台的 OAuth 授权流程获取。
                        </Descriptions.Item>
                      </Descriptions>
                    ),
                  },
                ]}
              />
            </>
          )}

          <div>
            {label('备注名（可选）')}
            <Input
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="例如：主账号"
            />
          </div>

          <Typography.Text type="secondary" style={{ fontSize: 12 }}>
            保存前会真实请求一次账号信息做校验，失败不会落库。
          </Typography.Text>
        </Space>
      </Modal>
    </Space>
  )
}
