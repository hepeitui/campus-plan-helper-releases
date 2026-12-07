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

// Driver accepts HTML. Only these static tags are markup; translations are text.
function escapeText(text: string) {
  return text.replace(/[&<>"']/g, character => ({'&':'&amp;', '<':'&lt;', '>':'&gt;', '"':'&quot;', "'":'&#39;'}[character]!))
}
const paragraph = (key: string) => `<p>${escapeText(t(key))}</p>`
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

function notifyClosed() {
  if (disposed || ended) return
  ended = true
  emit('close', result ?? 'interrupted')
}

function finish(reason: OnboardingResult) {
  if (disposed || ended || result) return
  result = reason
  tour?.destroy()
  // A rejected initial preparePage has no initialized Driver to destroy.
  notifyClosed()
}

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

async function goTo(index: number): Promise<void> {
  const section = sections[index]
  if (!section || disposed || ended || result || navigating) return
  navigating = true
  try {
    await props.preparePage(section.page)
    if (disposed || ended || result || !tour) return
    // Opening a disclosure only reveals the tutorial target; never activate its controls.
    const target = section.selector && !(index === 1 && !props.schoolImportEnabled)
      ? document.querySelector(section.selector) : undefined
    let ancestor = target?.parentElement
    while (ancestor) {
      if (ancestor instanceof HTMLDetailsElement) ancestor.open = true
      ancestor = ancestor.parentElement
    }
    // setSteps clears Driver's old DOM without firing a closing lifecycle.
    tour.setSteps(buildSteps())
    currentIndex = index
    tour.drive(index)
  } catch {
    finish('interrupted')
  } finally {
    navigating = false
  }
}

function positionPopover(popover: PopoverDOM) {
  const viewport = window.visualViewport
  const width = viewport?.width ?? document.documentElement.clientWidth
  const height = viewport?.height ?? document.documentElement.clientHeight
  const left = viewport?.offsetLeft ?? 0
  const top = viewport?.offsetTop ?? 0
  const wrapper = popover.wrapper
  wrapper.style.maxHeight = `${Math.max(0, height - 32)}px`
  wrapper.style.maxWidth = `${Math.max(0, width - 32)}px`
  // Driver supplies a connected dummy element for untargeted steps. Only the
  // element we actually configured is an anchor; the dummy must stay centered.
  const target = tour?.getActiveStep()?.element
  const rect = target instanceof Element && target.isConnected
    ? target.getBoundingClientRect() : undefined
  const popoverHeight = wrapper.getBoundingClientRect().height
  const center = !rect || (width <= 640
    && Math.max(rect.top - top, top + height - rect.bottom) < popoverHeight + 24)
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
  // Driver recomputes positioning and arrow classes before each invocation.
}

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
    onNextClick: () => { void goTo(currentIndex + 1) },
    onPrevClick: () => { void goTo(currentIndex - 1) },
    onDoneClick: () => { if (!navigating) finish('completed') },
    onPopoverRender: (popover) => {
      popover.wrapper.setAttribute('aria-modal', 'true')
      popover.wrapper.setAttribute('aria-labelledby', popover.title.id)
      popover.wrapper.setAttribute('aria-describedby', popover.description.id)
      const exit = document.createElement('button')
      exit.type = 'button'
      exit.className = 'driver-popover-footer-btn campus-onboarding-exit'
      exit.textContent = t('onboarding.exit')
      exit.addEventListener('click', () => finish('dismissed'))
      popover.footerButtons.prepend(exit)
    },
    onPopoverPositioned: positionPopover,
    onDestroyStarted: (_element, _step, options) => {
      if (!result) {
        result = options.reason === 'close' || options.reason === 'escape'
          ? 'dismissed' : 'interrupted'
      }
      // Public destroy bypasses onDestroyStarted; this is not recursive.
      tour?.destroy()
    },
    onDestroyed: notifyClosed,
  })
  void goTo(0)
})

onBeforeUnmount(() => {
  disposed = true
  tour?.destroy()
  tour = undefined
})
</script>

<template></template>
