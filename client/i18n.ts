/*
 * 向组件和普通 TypeScript 模块提供同一个应用级翻译器。
 * 直接复用国际化实例的全局 composer，使非组件代码无需依赖组件注入上下文也可翻译。
 */
import { i18n } from './locales'

// Share the application composer without requiring component-level plugin injection.
export function useI18n() {
  return i18n.global
}

export const t = i18n.global.t
