import { i18n } from './locales'

// Share the application composer without requiring component-level plugin injection.
export function useI18n() {
  return i18n.global
}

export const t = i18n.global.t
