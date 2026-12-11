/*
 * 启动 Vue 根组件并安装应用唯一的国际化实例。
 * 响应语言变化同步文档 lang 与窗口标题，最后挂载到宿主页的 #app 节点。
 */
import { createApp, watchEffect } from 'vue'
import App from './app/App.vue'
import { i18n } from './locales'

// 语言变化时更新页面语言标记和翻译后的应用标题。
watchEffect(() => {
  document.documentElement.lang = i18n.global.locale.value
  document.title = i18n.global.t('nav.app-name')
})

createApp(App).use(i18n).mount('#app')
