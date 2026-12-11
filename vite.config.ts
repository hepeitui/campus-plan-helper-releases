// 配置 Vue 前端的 Vite 开发入口与生产编译目标。
// 固定本机开发地址，并启用无需动态求值的国际化消息解释以适配原生 CSP。
import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

export default defineConfig({
  plugins: [vue()],
  // 直接解释消息的 AST，不做动态求值，以符合原生外壳的 CSP。
  define: { __INTLIFY_JIT_COMPILATION__: true },
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: '127.0.0.1' },
  envPrefix: ['VITE_'],
  build: { target: 'es2022' },
})
