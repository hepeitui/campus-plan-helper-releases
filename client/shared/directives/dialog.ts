/*
 * 为弹窗提供键盘焦点约束、背景 inert 隔离及关闭后的焦点恢复。
 * 每个文档共用弹窗栈，只让最上层接收 Tab 与逃逸焦点；观察 DOM 变化更新背景隔离，
 * 卸载时恢复原有属性并释放监听，避免嵌套弹窗互相抢焦点。
 */
import type { ObjectDirective } from 'vue'
type Scope = {
 element: HTMLElement
 previous: HTMLElement | null
 fallback: HTMLElement
 tabindex: string | null
}

type DialogManager = { add(element: HTMLElement): () => void }
const managers = new WeakMap<Document, DialogManager>()
const cleanup = new WeakMap<HTMLElement, () => void>()
const selector = 'a[href], area[href], button, input, select, textarea, iframe, audio[controls], video[controls], summary, [contenteditable]:not([contenteditable="false"]), [tabindex]'

// 排除禁用、隐藏、被隔离或没有可见区域的元素。
function available(node: HTMLElement) {
 if (node.matches(':disabled, input[type="hidden"]') || node.closest('[hidden], [inert]')) return false
 const style = node.ownerDocument.defaultView!.getComputedStyle(node)
 return style.visibility !== 'hidden' && style.visibility !== 'collapse' && node.getClientRects().length > 0
}

// 找出可用的 Tab 停靠点，并让正 tabindex 按序排在普通停靠点之前。
function targets(element: HTMLElement) {
 return [...element.querySelectorAll<HTMLElement>(selector)]
  .filter(node => available(node) && (node.tabIndex >= 0 || (!node.hasAttribute('tabindex') && node.matches('[contenteditable]:not([contenteditable="false"])'))))
  .sort((a, b) => (a.tabIndex > 0 ? a.tabIndex : Infinity) - (b.tabIndex > 0 ? b.tabIndex : Infinity))
}

// 把属性还原到原值，原先不存在时移除而不是设为空值。
function restoreAttribute(node: HTMLElement, name: string, value: string | null) {
 if (value === null) node.removeAttribute(name)
 else node.setAttribute(name, value)
}

// 建立单个文档的焦点与背景隔离管理器，由该文档的所有弹窗共用。
function createManager(document: Document) {
 const scopes: Scope[] = []
 const inert = new Map<HTMLElement, string | null>()
 // 取出当前栈顶、唯一可以接收焦点的弹窗。
 const active = () => scopes[scopes.length - 1]
 // 恢复本轮被隔离节点原有的 inert 属性。
 const restoreInert = () => {
  for (const [node, value] of inert) restoreAttribute(node, 'inert', value)
  inert.clear()
 }
 // 按栈顶弹窗重新隔离背景，同时保留承载嵌套弹窗的祖先节点。
 const isolate = () => {
  restoreInert()
  const scope = active()
  if (!scope) return
  // 只对同级分支设置 inert：祖先元素可能还包含嵌套弹窗。
  for (let branch: HTMLElement | null = scope.element; branch && branch !== document.body; branch = branch.parentElement) {
   for (const sibling of branch.parentElement?.children ?? []) {
    if (sibling === branch || !(sibling instanceof HTMLElement)) continue
    inert.set(sibling, sibling.getAttribute('inert'))
    sibling.setAttribute('inert', '')
   }
  }
 }
 // 聚焦弹窗的首尾停靠点；没有可用控件时聚焦弹窗本身。
 const focus = (scope: Scope, last = false) => {
  const list = targets(scope.element)
  const target = last ? list[list.length - 1] : list[0]
  if (target) target.focus()
  else {
   scope.fallback.setAttribute('tabindex', '-1')
   scope.fallback.focus()
  }
 }
 // 按 Tab 或 Shift+Tab 越过边界时，把焦点绕回当前弹窗内。
 const keydown = (event: KeyboardEvent) => {
  const scope = active()
  if (!scope || event.key !== 'Tab') return
  const list = targets(scope.element)
  const current = document.activeElement
  const index = list.indexOf(current as HTMLElement)
  if (index === -1 || (event.shiftKey ? index === 0 : index === list.length - 1)) {
   event.preventDefault()
   focus(scope, event.shiftKey)
  }
 }
 // 焦点被脚本或其他交互移到背景时，将其拉回顶层弹窗。
 const focusin = (event: FocusEvent) => {
  const scope = active()
  if (scope && !scope.element.contains(event.target as Node)) focus(scope)
 }
 const observer = new MutationObserver(isolate)
 return {
  // 将新弹窗放到栈顶，记录原焦点并为它安排初始焦点。
  add(element: HTMLElement) {
   const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null
   const fallback = element.matches('[role="dialog"], [role="alertdialog"]') ? element : element.querySelector<HTMLElement>('[role="dialog"], [role="alertdialog"]') ?? element
   const scope: Scope = { element, previous, fallback, tabindex: fallback.getAttribute('tabindex') }
   if (!scopes.length) {
    document.addEventListener('keydown', keydown, true)
    document.addEventListener('focusin', focusin, true)
    observer.observe(document.body, { childList: true, subtree: true })
   }
   scopes.push(scope)
   isolate()
   const autofocus = element.querySelector<HTMLElement>('[autofocus]')
   if (autofocus && available(autofocus)) autofocus.focus()
   if (!element.contains(document.activeElement)) focus(scope)
   // 移除弹窗、恢复原属性；只有移除栈顶时才转移焦点。
   return () => {
    const wasActive = active() === scope
    scopes.splice(scopes.indexOf(scope), 1)
    for (const remaining of scopes) {
     if (remaining.previous && element.contains(remaining.previous)) remaining.previous = scope.previous
    }
    restoreAttribute(fallback, 'tabindex', scope.tabindex)
    isolate()
    if (!scopes.length) {
     observer.disconnect()
     document.removeEventListener('keydown', keydown, true)
     document.removeEventListener('focusin', focusin, true)
     managers.delete(document)
    }
    if (!wasActive) return
    const next = active()
    if (scope.previous?.isConnected && (!next || next.element.contains(scope.previous))) scope.previous.focus()
    else if (next) focus(next)
   }
  },
 }
}

export const vDialog: ObjectDirective<HTMLElement> = {
 // 挂载时取得所属文档的管理器，并记录当前元素的清理函数。
 mounted(element) {
  const document = element.ownerDocument
  let manager = managers.get(document)
  if (!manager) {
   manager = createManager(document)
   managers.set(document, manager)
  }
  cleanup.set(element, manager.add(element))
 },
 // 卸载时解除该弹窗的焦点与背景约束，并释放清理引用。
 unmounted(element) {
  cleanup.get(element)?.()
  cleanup.delete(element)
 },
}
