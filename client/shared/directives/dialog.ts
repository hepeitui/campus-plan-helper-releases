import type { ObjectDirective } from 'vue'
const cleanup = new WeakMap<HTMLElement, () => void>()
export const vDialog: ObjectDirective<HTMLElement> = {
 mounted(element) {
  const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null
  const targets = () => [...element.querySelectorAll<HTMLElement>('button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex="0"]')].filter(node => node.getClientRects().length)
  const keydown = (event: KeyboardEvent) => {
   if (event.key !== 'Tab') return
   const list = targets(), first = list[0], last = list[list.length - 1]
   if (!first || !last) { event.preventDefault(); return }
   if(event.shiftKey && (document.activeElement === first || !element.contains(document.activeElement))) {event.preventDefault();last.focus()}
   else if(!event.shiftKey && document.activeElement === last) {event.preventDefault();first.focus()}
  }
  element.addEventListener('keydown',keydown)
  ;(element.querySelector<HTMLElement>('[autofocus]') ?? targets()[0])?.focus()
  cleanup.set(element,()=>{element.removeEventListener('keydown',keydown);previous?.focus()})
 },
 unmounted(element) {cleanup.get(element)?.();cleanup.delete(element)},
}
