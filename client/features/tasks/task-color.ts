// 为任务实体计算跨列表、日历及重复实例一致的稳定颜色。
// 对实体标识做整数哈希并映射八个主题色变量，不依赖实例日期或展示顺序。
export function taskColor(id: string): string {
  let hash = 2166136261
  for (let index = 0; index < id.length; index++) hash = Math.imul(hash ^ id.charCodeAt(index), 16777619)
  return `var(--color-task-${((hash >>> 0) % 8) + 1})`
}
