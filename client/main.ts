import { createApp, watchEffect } from 'vue'
import App from './app/App.vue'
import { i18n } from './locales'

watchEffect(() => {
  document.documentElement.lang = i18n.global.locale.value
  document.title = i18n.global.t('nav.app-name')
})

createApp(App).use(i18n).mount('#app')
