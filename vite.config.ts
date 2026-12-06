import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

export default defineConfig({
  plugins: [vue()],
  // Interpret message ASTs without dynamic evaluation under the native shell's CSP.
  define: { __INTLIFY_JIT_COMPILATION__: true },
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: '127.0.0.1' },
  envPrefix: ['VITE_'],
  build: { target: 'es2022' },
})
