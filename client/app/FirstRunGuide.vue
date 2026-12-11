<script setup lang="ts">
/*
 * 用 Driver.js 带领用户跨日历、任务和设置浏览真实功能入口。
 * 每步先等待目标页面就绪，再定位可见元素；翻译文本转义后才拼入说明，
 * 缺失入口提供解释，结束、退出和中断分别通知宿主并清理引导实例。
 */
import { onBeforeUnmount, onMounted } from 'vue'
import { driver, type DriveStep, type Driver, type PopoverDOM } from 'driver.js'
import 'driver.js/dist/driver.css'
import { useI18n } from '../i18n'
import type { OnboardingPage, OnboardingResult } from './onboarding'
const { t } = useI18n()

// Driver 接收 HTML。只有这里的静态标签作为标记，翻译内容仅作为文本。
function escapeText(text: string) {
  return text.replace(/[&<>"']/g, character => ({'&':'&amp;', '<':'&lt;', '>':'&gt;', '"':'&quot;', "'":'&#39;'}[character]!))
}
// 把一条翻译包成安全的引导说明段落。
const paragraph = (key: string) => `<p>${escapeText(t(key))}</p>`
// 把同一翻译分组下的条目按传入顺序组成有序列表，逐项转义文字。
const list = (prefix: string, keys: string[]) => `<ol>${keys.map(key => `<li>${escapeText(t(`${prefix}.${key}`))}</li>`).join('')}</ol>`

const props = defineProps<{
  preparePage: (page: OnboardingPage) => Promise<void>
  schoolImportEnabled: boolean
}>()
const emit = defineEmits<{ close: [reason: OnboardingResult] }>()
const sections: { page: OnboardingPage; selector?: string; title: string; description: string }[] = [
  {
    page: 'calendar',
    title: t('onboarding.steps.welcome.title'),
    description: paragraph('onboarding.steps.welcome.description'),
  },
  {
    page: 'calendar', selector: '[data-onboarding="import"]',
    title: t('onboarding.steps.import.title'),
    description: list('onboarding.steps.import', ['login', 'read', 'time', 'confirm']) + paragraph('onboarding.steps.import.files'),
  },
  {
    page: 'calendar', selector: '[data-onboarding="calendar"]',
    title: t('onboarding.steps.calendar.title'),
    description: paragraph('onboarding.steps.calendar.navigation') + paragraph('onboarding.steps.calendar.semantics'),
  },
  {
    page: 'tasks', selector: '[data-onboarding="tasks"]',
    title: t('onboarding.steps.tasks.title'),
    description: ['create', 'sorting', 'status'].map(key => paragraph(`onboarding.steps.tasks.${key}`)).join(''),
  },
  {
    page: 'settings', selector: '[data-onboarding="xxt"]',
    title: t('onboarding.steps.xxt.title'),
    description: list('onboarding.steps.xxt', ['login', 'scope', 'save', 'automation']) + paragraph('onboarding.steps.xxt.privacy'),
  },
  {
    page: 'settings', selector: '[data-onboarding="file-transfer"]',
    title: t('onboarding.steps.migration.title'),
    description: paragraph('onboarding.steps.migration.description') + list('onboarding.steps.migration', ['backup', 'excluded', 'overwrite', 'calendar']) + paragraph('onboarding.steps.migration.privacy'),
  },
  {
    page: 'settings', selector: '[data-onboarding="settings"]',
    title: t('onboarding.steps.settings.title'),
    description: paragraph('onboarding.steps.settings.description'),
  },
]
let tour: Driver | undefined
let disposed = false
let ended = false
let navigating = false
let currentIndex = 0
let result: OnboardingResult | undefined

// 只向宿主报告一次引导结果，未指定原因时按中断处理。
function notifyClosed() {
  if (disposed || ended) return
  ended = true
  emit('close', result ?? 'interrupted')
}

// 记录本次结束原因并销毁引导；尚未初始化时也通知宿主。
function finish(reason: OnboardingResult) {
  if (disposed || ended || result) return
  result = reason
  tour?.destroy()
  // 首次调用 preparePage 被拒绝时，Driver 尚未初始化，无需销毁。
  notifyClosed()
}

// 根据当前页面的可见元素生成引导步骤，入口不可见时改用文字说明。
function buildSteps(): DriveStep[] {
  return sections.map((section, index) => {
    const hiddenImport = index === 1 && !props.schoolImportEnabled
    const candidate = !hiddenImport && section.selector
      ? document.querySelector(section.selector) : undefined
    const element = candidate?.isConnected && Array.from(candidate.getClientRects())
      .some(rect => rect.width > 0 && rect.height > 0) ? candidate : undefined
    let description = section.description
    if (hiddenImport) {
      description = paragraph('onboarding.hidden-import') + description
    }
    if (section.selector && !hiddenImport && !element) {
      description += paragraph('onboarding.unavailable-target')
    }
    return {
      element,
      popover: {
        title: escapeText(section.title), description, side: 'bottom', align: 'start',
        showButtons: index === 0 ? ['next', 'close'] : ['next', 'previous', 'close'],
      },
    }
  })
}

// 等目标页面渲染并展开必要的折叠区后，再定位并显示指定步骤。
async function goTo(index: number): Promise<void> {
  const section = sections[index]
  if (!section || disposed || ended || result || navigating) return
  navigating = true
  try {
    await props.preparePage(section.page)
    if (disposed || ended || result || !tour) return
    // 展开折叠区只为显示引导目标，不触发其中的控件。
    const target = section.selector && !(index === 1 && !props.schoolImportEnabled)
      ? document.querySelector(section.selector) : undefined
    let ancestor = target?.parentElement
    while (ancestor) {
      if (ancestor instanceof HTMLDetailsElement) ancestor.open = true
      ancestor = ancestor.parentElement
    }
    // setSteps 会清除 Driver 的旧 DOM，但不会触发关闭阶段的生命周期回调。
    tour.setSteps(buildSteps())
    currentIndex = index
    tour.drive(index)
  } catch {
    finish('interrupted')
  } finally {
    navigating = false
  }
}

// 手机提示贴到离目标更远的边缘；桌面仍以 Driver 的位置为准并限制在可视视口内。
function positionPopover(popover: PopoverDOM) {
  const viewport = window.visualViewport
  const width = viewport?.width ?? document.documentElement.clientWidth
  const height = viewport?.height ?? document.documentElement.clientHeight
  const left = viewport?.offsetLeft ?? 0
  const top = viewport?.offsetTop ?? 0
  const wrapper = popover.wrapper
  const compact = width <= 640
  wrapper.classList.toggle('campus-onboarding-compact', compact)
  wrapper.style.display = compact ? 'flex' : 'block'
  wrapper.style.maxHeight = compact ? '' : `${Math.max(0, height - 32)}px`
  wrapper.style.maxWidth = compact ? '' : `${Math.max(0, width - 32)}px`
  // 对于没有指定目标的步骤，Driver 会提供一个已挂到文档的占位元素。
  // 只有实际配置的元素才用来决定提示的位置。
  const target = tour?.getActiveStep()?.element
  const rect = target instanceof Element && target.isConnected
    ? target.getBoundingClientRect() : undefined
  if (compact) {
    const dockTop = rect && rect.top - top > top + height - rect.bottom
    wrapper.classList.remove('campus-onboarding-centered')
    wrapper.style.setProperty('--tour-viewport-width', `${width}px`)
    wrapper.style.setProperty('--tour-viewport-height', `${height}px`)
    wrapper.style.setProperty('--tour-viewport-left', `${left}px`)
    wrapper.style.setProperty('--tour-edge-offset', `${dockTop ? top : Math.max(0, window.innerHeight - top - height)}px`)
    wrapper.style.left = 'var(--tour-edge-left)'
    wrapper.style.right = 'auto'
    wrapper.style.top = dockTop ? 'var(--tour-edge-top)' : 'auto'
    wrapper.style.bottom = dockTop ? 'auto' : 'var(--tour-edge-bottom)'
    popover.description.tabIndex = 0
    return
  }
  popover.description.removeAttribute('tabindex')
  const popoverHeight = wrapper.getBoundingClientRect().height
  const center = !rect
  wrapper.classList.toggle('campus-onboarding-centered', center)
  if (center) {
    wrapper.style.left = `${left + Math.max(16, (width - wrapper.getBoundingClientRect().width) / 2)}px`
    wrapper.style.top = `${top + Math.max(16, (height - popoverHeight) / 2)}px`
    wrapper.style.right = 'auto'
    wrapper.style.bottom = 'auto'
  } else {
    const bounds = wrapper.getBoundingClientRect()
    const clampedLeft = Math.max(left + 16, Math.min(bounds.left, left + width - bounds.width - 16))
    const clampedTop = Math.max(top + 16, Math.min(bounds.top, top + height - bounds.height - 16))
    if (clampedLeft !== bounds.left || clampedTop !== bounds.top) {
      wrapper.style.left = `${clampedLeft}px`
      wrapper.style.top = `${clampedTop}px`
      wrapper.style.right = 'auto'
      wrapper.style.bottom = 'auto'
    }
  }
  // Driver 每次调用此函数前，都会重新计算弹窗位置和箭头的 CSS 类名。
}

function refreshPosition() {
  if (tour?.isActive()) tour.refresh()
}

// 用主题样式和无障碍配置初始化引导组件，并开启第一步。
onMounted(() => {
  const tokens = getComputedStyle(document.documentElement)
  tour = driver({
    overlayColor: tokens.getPropertyValue('--color-onboarding-overlay').trim(),
    overlayOpacity: Number(tokens.getPropertyValue('--opacity-onboarding-overlay')),
    stagePadding: parseFloat(tokens.getPropertyValue('--space-sm')),
    stageRadius: parseFloat(tokens.getPropertyValue('--radius-md')), overlayClickBehavior: 'none',
    allowClose: true, allowKeyboardControl: true, focus: 'popover',
    disableActiveInteraction: true, allowPageInteraction: false,
    animate: false, smoothScroll: false, waitForElement: 0,
    showProgress: true, progressText: escapeText(t('onboarding.progress', {current: '{{current}}', total: '{{total}}'})),
    popoverClass: 'campus-onboarding',
    showButtons: ['next', 'previous', 'close'],
    nextBtnText: escapeText(t('onboarding.next')), prevBtnText: escapeText(t('onboarding.previous')),
    doneBtnText: escapeText(t('onboarding.start')), closeBtnLabel: t('onboarding.exit'),
    // 下一步按钮按当前序号前进，由切页流程等待新目标就绪。
    onNextClick: () => { void goTo(currentIndex + 1) },
    // 上一步按钮回到前一个步骤，必要时切回原页面。
    onPrevClick: () => { void goTo(currentIndex - 1) },
    // 没有正在切换的步骤时，将最后一步的确认视为完成。
    onDoneClick: () => { if (!navigating) finish('completed') },
    // 为弹窗绑定无障碍标题和描述，并提供文字退出按钮。
    onPopoverRender: (popover) => {
      popover.wrapper.setAttribute('aria-modal', 'true')
      popover.wrapper.setAttribute('aria-labelledby', popover.title.id)
      popover.wrapper.setAttribute('aria-describedby', popover.description.id)
      const exit = document.createElement('button')
      exit.type = 'button'
      exit.className = 'driver-popover-footer-btn campus-onboarding-exit'
      exit.textContent = t('onboarding.exit')
      // 用户点击文字退出按钮时，把结果记为主动退出。
      exit.addEventListener('click', () => finish('dismissed'))
      popover.footerButtons.prepend(exit)
    },
    onPopoverPositioned: positionPopover,
    // 将关闭按钮和 Escape 视为退出，其他未指定原因的销毁视为中断。
    onDestroyStarted: (_element, _step, options) => {
      if (!result) {
        result = options.reason === 'close' || options.reason === 'escape'
          ? 'dismissed' : 'interrupted'
      }
      // 公开的 destroy 方法不会触发 onDestroyStarted，因此不会递归调用。
      tour?.destroy()
    },
    onDestroyed: notifyClosed,
  })
  window.visualViewport?.addEventListener('resize', refreshPosition)
  window.visualViewport?.addEventListener('scroll', refreshPosition)
  void goTo(0)
})

// 宿主卸载时销毁引导，并阻止晚到的回调再通知宿主。
onBeforeUnmount(() => {
  disposed = true
  window.visualViewport?.removeEventListener('resize', refreshPosition)
  window.visualViewport?.removeEventListener('scroll', refreshPosition)
  tour?.destroy()
  tour = undefined
})
</script>

<template></template>
