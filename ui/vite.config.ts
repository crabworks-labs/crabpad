import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

// base './'：产物相对路径引用（./assets/x.js），与 https://app.local/ 资源拦截
// 的按路径查表模型天然兼容（Vite 默认 '/' 绝对路径在虚拟域下亦可解析，
// 相对路径对 file:// 本地预览与子路径部署更稳）。
export default defineConfig({
  base: './',
  plugins: [vue()],
})
