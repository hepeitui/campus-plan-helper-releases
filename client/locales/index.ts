/*
 * 从中文消息资源创建应用唯一的 Vue I18n 实例。
 * 使用组合式模式并将当前与回退语言都设为简体中文，供应用安装和共享翻译入口复用。
 */
import { createI18n } from 'vue-i18n'
import zhCN from './zh-CN.json'

export const i18n = createI18n({
  legacy: false,
  locale: 'zh-CN',
  fallbackLocale: 'zh-CN',
  messages: {
    'zh-CN': zhCN,
  },
})
