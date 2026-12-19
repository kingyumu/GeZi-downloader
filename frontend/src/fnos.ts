// 飞牛宿主文件选择器（仅在飞牛桌面/网关内可用）
// 普通浏览器打开时会抛错，调用方回退到手动输入路径。

export async function pickNasDirectory(): Promise<string | null> {
  const mod = (await import('@trimjs/web-app')) as unknown as {
    TrimApp: new (opts?: { debug?: boolean }) => {
      ready: () => Promise<void>
      isStandaloneWeb?: boolean
      pickUserFile: (params: Record<string, unknown>) => Promise<unknown>
    }
  }
  const sdk = new mod.TrimApp({ debug: false })
  await sdk.ready()
  if (sdk.isStandaloneWeb) {
    throw new Error('当前是普通浏览器打开，请用手动路径或「应用默认」')
  }
  const result = (await sdk.pickUserFile({
    directory: true,
    multiple: false,
    title: '选择下载目录',
    okText: '确定',
    creatable: true,
  })) as Record<string, unknown> | null
  if (!result) return null
  const raw = result.path ?? result.filePath ?? (Array.isArray(result.data) ? result.data[0] : null)
  const path = typeof raw === 'string' ? raw : null
  if (!path) {
    throw new Error(typeof result.msg === 'string' ? result.msg : '没有返回目录')
  }
  return path
}
