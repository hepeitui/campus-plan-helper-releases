/*
 * 管理首次引导的启动条件、页面切换、退出记忆与焦点恢复。
 * 等原生初始加载就绪且工作区可用后仅自动尝试一次；手动重播沿用同一流程，
 * 区分完成、退出和中断，并阻止卸载后的异步操作继续改变界面。
 */
import { nextTick, onBeforeUnmount, ref, watch, type Ref } from 'vue'
import type { Workspace } from '../shared/domain/contracts'
import { useI18n } from '../i18n'

export type OnboardingPage = 'calendar' | 'tasks' | 'settings'
export type OnboardingResult = 'completed' | 'dismissed' | 'interrupted'

export function useAppOnboarding(input: {
  workspace: Ref<Workspace | undefined>
  busy: Ref<boolean>
  page: Ref<OnboardingPage>
  ready: Readonly<Ref<boolean>>
  schoolControlsWindow: boolean
}) {
const { workspace, busy, page, ready, schoolControlsWindow } = input
const { t } = useI18n()
const onboardingVisible = ref(false)
let disposed = false
const onboardingKey = 'campus-planner-onboarding-dismissed'
let onboardingDismissed = false
try { onboardingDismissed = Boolean(localStorage.getItem(onboardingKey)) } catch {}
let autoGuideAttempted = false
let returnPage: typeof page.value = 'calendar'
let returnFocus: HTMLElement | undefined
function tryStartOnboarding(): void {
 if (!ready.value || disposed || schoolControlsWindow || !workspace.value || busy.value || onboardingDismissed || autoGuideAttempted) return
 autoGuideAttempted = true
 startOnboarding()
}
function startOnboarding(): void {
 if (disposed || !workspace.value || schoolControlsWindow || onboardingVisible.value) return
 returnPage = page.value
 returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : undefined
 onboardingVisible.value = true
}
async function prepareOnboardingPage(target: OnboardingPage): Promise<void> {
 if (disposed || !workspace.value || schoolControlsWindow || !onboardingVisible.value) throw new Error(t('workspace.native-required'))
 page.value = target
 await nextTick()
 if (disposed || !workspace.value || !onboardingVisible.value) throw new Error(t('common.error'))
}
function finishOnboarding(reason: OnboardingResult): void {
 onboardingVisible.value = false
 if (reason === 'interrupted') return
 onboardingDismissed = true
 try { localStorage.setItem(onboardingKey, '1') } catch {}
 page.value = reason === 'completed' ? 'calendar' : returnPage
 void nextTick().then(() => {
  if (disposed || onboardingVisible.value) return
  const original = returnFocus
  const target = original?.isConnected && original !== document.body
   ? original
   : page.value === 'settings'
    ? document.querySelector<HTMLElement>('[data-onboarding-replay]')
    : document.querySelector<HTMLElement>('nav [aria-current="page"]')
  target?.focus()
 })
}
watch([workspace, busy, ready], tryStartOnboarding, { flush:'post' })
watch(() => workspace.value?.workspaceId, () => { onboardingVisible.value = false })
onBeforeUnmount(() => { disposed = true })
return { onboardingVisible, startOnboarding, prepareOnboardingPage, finishOnboarding }
}
