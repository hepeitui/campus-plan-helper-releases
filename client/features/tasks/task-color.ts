/** Stable entity colour, shared by every occurrence and task surface. */
export function taskColor(id: string): string {
  let hash = 2166136261
  for (let index = 0; index < id.length; index++) hash = Math.imul(hash ^ id.charCodeAt(index), 16777619)
  return `var(--color-task-${((hash >>> 0) % 8) + 1})`
}
