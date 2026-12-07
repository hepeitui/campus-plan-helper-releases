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

function available(node: HTMLElement) {
 if (node.matches(':disabled, input[type="hidden"]') || node.closest('[hidden], [inert]')) return false
 const style = node.ownerDocument.defaultView!.getComputedStyle(node)
 return style.visibility !== 'hidden' && style.visibility !== 'collapse' && node.getClientRects().length > 0
}

function targets(element: HTMLElement) {
 return [...element.querySelectorAll<HTMLElement>(selector)]
  .filter(node => available(node) && (node.tabIndex >= 0 || (!node.hasAttribute('tabindex') && node.matches('[contenteditable]:not([contenteditable="false"])'))))
  .sort((a, b) => (a.tabIndex > 0 ? a.tabIndex : Infinity) - (b.tabIndex > 0 ? b.tabIndex : Infinity))
}

function restoreAttribute(node: HTMLElement, name: string, value: string | null) {
 if (value === null) node.removeAttribute(name)
 else node.setAttribute(name, value)
}

function createManager(document: Document) {
 const scopes: Scope[] = []
 const inert = new Map<HTMLElement, string | null>()
 const active = () => scopes[scopes.length - 1]
 const restoreInert = () => {
  for (const [node, value] of inert) restoreAttribute(node, 'inert', value)
  inert.clear()
 }
 const isolate = () => {
  restoreInert()
  const scope = active()
  if (!scope) return
  // Inert only sibling branches: an ancestor may also contain a nested modal.
  for (let branch: HTMLElement | null = scope.element; branch && branch !== document.body; branch = branch.parentElement) {
   for (const sibling of branch.parentElement?.children ?? []) {
    if (sibling === branch || !(sibling instanceof HTMLElement)) continue
    inert.set(sibling, sibling.getAttribute('inert'))
    sibling.setAttribute('inert', '')
   }
  }
 }
 const focus = (scope: Scope, last = false) => {
  const list = targets(scope.element)
  const target = last ? list[list.length - 1] : list[0]
  if (target) target.focus()
  else {
   scope.fallback.setAttribute('tabindex', '-1')
   scope.fallback.focus()
  }
 }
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
 const focusin = (event: FocusEvent) => {
  const scope = active()
  if (scope && !scope.element.contains(event.target as Node)) focus(scope)
 }
 const observer = new MutationObserver(isolate)
 return {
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
 mounted(element) {
  const document = element.ownerDocument
  let manager = managers.get(document)
  if (!manager) {
   manager = createManager(document)
   managers.set(document, manager)
  }
  cleanup.set(element, manager.add(element))
 },
 unmounted(element) {
  cleanup.get(element)?.()
  cleanup.delete(element)
 },
}
