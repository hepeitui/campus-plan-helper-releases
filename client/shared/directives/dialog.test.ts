// @vitest-environment jsdom
/*
 * 覆盖弹窗键盘 Tab 顺序、不可用控件排除、焦点逃逸拦截与关闭后恢复。
 * 挂载真实指令并模拟可见布局，检查空弹窗、动态背景及嵌套弹窗的 inert 与焦点，
 * 尤其保证下层先卸载不会抢走顶层焦点，监听也随卸载释放。
 */
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, h, withDirectives, type App } from 'vue'
import { vDialog } from './dialog'

const apps: App[] = []
// 把带真实弹窗指令的组件挂到指定容器，供测试访问和卸载。
function mountDialog(content: string, parent = document.body) {
 const host = document.createElement('div')
 parent.append(host)
 // 渲染带弹窗角色和指定内容的区块，并在该区块上应用指令。
 const app = createApp({ render: () => withDirectives(h('section', { role: 'dialog', innerHTML: content }), [[vDialog]]) })
 apps.push(app)
 app.mount(host)
 return { app, element: host.firstElementChild as HTMLElement }
}
// 向指定目标发送可取消的 Tab 事件，并返回事件供检查默认行为。
function tab(shiftKey = false, target: EventTarget = document.activeElement!) {
 const event = new KeyboardEvent('keydown', { key: 'Tab', shiftKey, bubbles: true, cancelable: true })
 target.dispatchEvent(event)
 return event
}
// 在每个用例前模拟浏览器布局，让指令能识别可见的焦点目标。
beforeEach(() => {
 // 让带隐藏标记的节点或其后代没有布局矩形。
 vi.spyOn(HTMLElement.prototype, 'getClientRects').mockImplementation(function (this: HTMLElement) {
  return { length: this.closest('[hidden], [style*="display: none"]') ? 0 : 1 } as DOMRectList
 })
})
// 由内到外卸载剩余组件，清空页面并还原布局模拟。
afterEach(() => {
 for (const app of apps.reverse()) app.unmount()
 apps.length = 0
 document.body.innerHTML = ''
 vi.restoreAllMocks()
})

it('includes links, editable regions and positive tabindex in tab order while excluding unavailable controls', () => {
 const { element } = mountDialog('<button disabled>Disabled</button><fieldset disabled><button>Field disabled</button></fieldset><button hidden>Hidden</button><div style="display: none"><a href="#">Hidden ancestor</a></div><button style="visibility: hidden">Invisible</button><input type="hidden"><button tabindex="-1">Programmatic</button><a href="#" id="link">Link</a><div contenteditable="true" id="editable">Editable</div><div tabindex="0" id="custom">Custom</div><button tabindex="2" id="priority">Priority</button>')
 const priority = element.querySelector<HTMLElement>('#priority')!
 const custom = element.querySelector<HTMLElement>('#custom')!
 expect(document.activeElement).toBe(priority)
 expect(tab(true).defaultPrevented).toBe(true)
 expect(document.activeElement).toBe(custom)
 expect(tab().defaultPrevented).toBe(true)
 expect(document.activeElement).toBe(priority)
 element.querySelector<HTMLElement>('#link')!.focus()
 expect(tab().defaultPrevented).toBe(false)
 element.querySelector<HTMLElement>('#editable')!.focus()
 expect(tab().defaultPrevented).toBe(false)
})

it('contains escaped focus, handles document-level Tab, and releases listeners on unmount', () => {
 const outside = document.createElement('button'); document.body.append(outside); outside.focus()
 const { app, element } = mountDialog('<a href="#">First</a><button>Last</button>')
 const first = element.querySelector('a')!
 outside.focus()
 expect(document.activeElement).toBe(first)
 document.activeElement!.dispatchEvent(new FocusEvent('focusin', { bubbles: true }))
 expect(tab(true, document).defaultPrevented).toBe(true)
 expect(document.activeElement).toBe(element.querySelector('button'))
 app.unmount(); apps.splice(apps.indexOf(app), 1)
 expect(document.activeElement).toBe(outside)
 expect(outside.hasAttribute('inert')).toBe(false)
 expect(tab(false, document).defaultPrevented).toBe(false)
 outside.focus()
 expect(document.activeElement).toBe(outside)
})

it.each([null, '0', '-3'])('focuses an empty dialog and restores its original tabindex %s', original => {
 const host = document.createElement('div'); document.body.append(host)
 // 把指令挂在外层容器上，验证无操作按钮时能聚焦内层对话框。
 const app = createApp({ render: () => withDirectives(h('div', [h('section', { role: 'dialog', tabindex: original }, 'No actions')]), [[vDialog]]) })
 apps.push(app); app.mount(host)
 const dialog = host.querySelector('section')!
 expect(document.activeElement).toBe(dialog)
 expect(dialog.getAttribute('tabindex')).toBe(original === '0' ? '0' : '-1')
 expect(tab().defaultPrevented).toBe(true)
 expect(tab(true).defaultPrevented).toBe(true)
 app.unmount(); apps.splice(apps.indexOf(app), 1)
 expect(dialog.getAttribute('tabindex')).toBe(original)
})

it('restores exact inert attributes and isolates newly inserted background branches', async () => {
 const original = document.createElement('aside'); original.setAttribute('inert', 'retained'); document.body.append(original)
 const { app } = mountDialog('<button autofocus>Continue</button>')
 const added = document.createElement('button'); document.body.append(added)
 await Promise.resolve()
 expect(added.hasAttribute('inert')).toBe(true)
 app.unmount(); apps.splice(apps.indexOf(app), 1)
 expect(original.getAttribute('inert')).toBe('retained')
 expect(added.hasAttribute('inert')).toBe(false)
})

it.each([false, true])('keeps only the top modal active with nested DOM = %s and restores its opener', nested => {
 const opener = document.createElement('button'); document.body.append(opener); opener.focus()
 const outer = mountDialog('<button>Open child</button><a href="#">Outer last</a>')
 const childOpener = outer.element.querySelector('button')!
 const inner = mountDialog('<a href="#">Child first</a><button>Child last</button>', nested ? outer.element : document.body)
 expect(childOpener.closest('[inert]')).not.toBe(null)
 expect(inner.element.closest('[inert]')).toBe(null)
 expect(tab(true).defaultPrevented).toBe(true)
 expect(document.activeElement).toBe(inner.element.querySelector('button'))
 childOpener.focus()
 expect(document.activeElement).toBe(inner.element.querySelector('a'))
 inner.app.unmount(); apps.splice(apps.indexOf(inner.app), 1)
 expect(document.activeElement).toBe(childOpener)
 expect(childOpener.closest('[inert]')).toBe(null)
 expect(opener.hasAttribute('inert')).toBe(true)
 outer.app.unmount(); apps.splice(apps.indexOf(outer.app), 1)
 expect(document.activeElement).toBe(opener)
 expect(opener.hasAttribute('inert')).toBe(false)
})

it('does not steal focus when a lower modal unmounts before the top modal', () => {
 const opener = document.createElement('button'); document.body.append(opener); opener.focus()
 const outer = mountDialog('<button>Open child</button>')
 const inner = mountDialog('<button>Child action</button>')
 outer.app.unmount(); apps.splice(apps.indexOf(outer.app), 1)
 expect(document.activeElement).toBe(inner.element.querySelector('button'))
 inner.app.unmount(); apps.splice(apps.indexOf(inner.app), 1)
 expect(document.activeElement).toBe(opener)
})
