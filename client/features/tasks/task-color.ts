/** Stable entity colour, shared by every occurrence and task surface. */
export function taskColor(id: string): string {
  let hash = 2166136261
  for (let index = 0; index < id.length; index++) hash = Math.imul(hash ^ id.charCodeAt(index), 16777619)
  return `hsl(${(hash >>> 0) % 360}, 58%, 36%)`
}
