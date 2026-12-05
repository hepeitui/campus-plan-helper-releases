<script setup lang="ts">
import { onBeforeUnmount, onMounted } from 'vue'
import { driver, type DriveStep, type Driver, type PopoverDOM } from 'driver.js'
import 'driver.js/dist/driver.css'

type Page = 'calendar' | 'tasks' | 'settings'
type CloseReason = 'completed' | 'dismissed' | 'interrupted'
const props = defineProps<{
  preparePage: (page: Page) => Promise<void>
  schoolImportEnabled: boolean
}>()
const emit = defineEmits<{ close: [reason: CloseReason] }>()
const sections: { page: Page; selector?: string; title: string; description: string }[] = [
  {
    page: 'calendar',
    title: '欢迎使用学程',
    description: '课程、任务和日程默认保存在本机，无需账号。接下来认识日历、任务、设置，以及课表和学习通信息的导入方法。引导只介绍入口，不会替你登录、读取、导入或保存；随时可以继续或退出。',
  },
  {
    page: 'calendar', selector: '[data-onboarding="import"]',
    title: '导入你的课表',
    description: '<ol><li>点击「导入课表」，选择学校，在教务官方页面由本人登录。</li><li>打开包含完整周次和节次的课表，再读取当前课表。</li><li>核对第一教学周周一、教学周数，以及学校真实节次的开始／结束时间，不要用默认时间代替。</li><li>检查课程、周次和时间预览，确认无误后才保存。</li></ol><p>也可以选择 HTML、CSV、XLSX 或别人分享的课表文件，仍需核对并确认预览。请结束引导后自行操作。</p>',
  },
  {
    page: 'calendar', selector: '[data-onboarding="calendar"]',
    title: '查看与安排时间',
    description: '<p>用「今日／本周／本月」切换范围，筛选「全部」「课程与日程」或「任务」。点按已有安排可编辑；点按日历空白或拖选时间后，先选择任务或日程。</p><p>课程和日程从开始到结束持续占用时间；任务通常只显示截止点，无截止才显示开始或全天日期。「只看起止」分别显示课程、日程的开始与结束，以及任务已有的开始与截止，不补造缺失时间。</p>',
  },
  {
    page: 'tasks', selector: '[data-onboarding="tasks"]',
    title: '从一件任务开始',
    description: '<p>点击「新建安排」，先选择类型：任务是截止前完成的事项，日程是持续占用的完整时段，节日与纪念日只记录名称和日期。</p><p>任务列表中未完成任务按时间先后排列，优先使用截止时间，无截止时使用开始时间或全天日期；未完成且无日期的任务排在其他未完成任务之后，已完成任务统一排在末尾。开始时间和全天日期在「更多设置」中。</p><p>任务可独立完成和恢复；日程没有完成勾选，保存后在日历查看。学习通仍导入为任务，不会自动变成日程。</p>',
  },
  {
    page: 'settings', selector: '[data-onboarding="xxt"]',
    title: '导入学习通作业与考试',
    description: '<ol><li>在设置的学习通连接中，本机输入学习通手机号／超星号与学习通密码，点击「登录并连接」；不是教务学号。</li><li>选择需要读取的作业、考试和通知等范围。</li><li>点击「读取并加入」，读取结果会直接保存到本地，并显示实际新增、更新的任务数量。</li><li>首次加入后，可按需另行授权定期读取和后台运行。</li></ol><p>记住登录会在本机加密保存账号密码以自动续登；不会自动开启定期同步或后台运行。学习通来源只读，不答题、不提交。连接和读取都需要你自行操作，引导不会代为登录。</p>',
  },
  {
    page: 'settings', selector: '[data-onboarding="file-transfer"]',
    title: '导出与导入完整记录',
    description: '<p>在设置的「导出与导入」中使用记录包迁移设备；导入会覆盖当前工作区，不与旧记录合并。</p><ol><li>导入前先导出本机其他记录留存，并核对预览。</li><li>文件永不包含学习通记录、来源绑定或账号密码；旧文件里的学习通内容也不会导入，需在本机登录后读取。</li><li>将文件传到可信设备，打开并核对预览，确认后才覆盖本机工作区；当前学习通记录也会移除。</li><li>以前分享的课表 JSON 仍可通过「导入课表文件」预览并导入安全课程。</li></ol><p>文件无需口令且不加密，拿到文件的人可读取其中的信息，请勿公开分享。</p>',
  },
  {
    page: 'settings', selector: '[data-onboarding="settings"]',
    title: '按需要调整设置',
    description: '在设置中调整界面显示和工作区路径。课表导入入口隐藏时可在「界面显示」重新开启；学习通连接按需设置，不影响离线使用。以后从「使用帮助 → 重新查看新手引导」重开。点击「开始使用」返回原页面，再自行选择需要的功能。',
  },
]
let tour: Driver | undefined
let disposed = false
let ended = false
let navigating = false
let currentIndex = 0
let result: CloseReason | undefined

function notifyClosed() {
  if (disposed || ended) return
  ended = true
  emit('close', result ?? 'interrupted')
}

function finish(reason: CloseReason) {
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
      description = '<p>课表导入入口已在设置中隐藏。需要时到「设置 → 界面显示」开启「学校文件导入」，再回到日历点击「导入课表」。引导不会改变这个设置。</p>' + description
    }
    if (section.selector && !hiddenImport && !element) {
      description += '当前入口暂不可见，可先继续，稍后从对应页面操作。'
    }
    return {
      element,
      popover: {
        title: section.title, description, side: 'bottom', align: 'start',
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
  tour = driver({
    overlayColor: '#151920', overlayOpacity: 0.55,
    stagePadding: 8, stageRadius: 6, overlayClickBehavior: 'none',
    allowClose: true, allowKeyboardControl: true, focus: 'popover',
    disableActiveInteraction: true, allowPageInteraction: false,
    animate: false, smoothScroll: false, waitForElement: 0,
    showProgress: true, progressText: '{{current}} / {{total}}',
    popoverClass: 'campus-onboarding',
    showButtons: ['next', 'previous', 'close'],
    nextBtnText: '下一部分', prevBtnText: '上一步',
    doneBtnText: '开始使用', closeBtnLabel: '退出引导',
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
      exit.textContent = '退出引导'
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
