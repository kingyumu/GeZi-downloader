import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// 飞牛网关前缀必须带尾斜杠，否则静态资源会打到主机根路径导致 404
const rawBase = process.env.FNOS_BASE || '/'
const base = rawBase === '/' ? '/' : rawBase.endsWith('/') ? rawBase : `${rawBase}/`

export default defineConfig({
  base,
  plugins: [react()],
  build: {
    chunkSizeWarningLimit: 1500,
  },
  server: {
    host: '0.0.0.0',
    port: 5173,
    proxy: {
      '/api': {
        target: 'http://127.0.0.1:8788',
        changeOrigin: true,
        timeout: 0,
        proxyTimeout: 0,
      },
      '/app/si-diyu-gezi': {
        target: 'http://127.0.0.1:8788',
        changeOrigin: true,
        timeout: 0,
        proxyTimeout: 0,
      },
    },
  },
})
