/**
 * Compose the user message for one image edit request.
 *
 * The first paragraph is the overall change; each located marker follows as
 * `<index>.(x:<n>%y:<m>%)<text>`, measured from the image's top-left corner.
 */

export interface ImageEditMarker {
  /** Horizontal position as a percentage of the image width. */
  x: number
  /** Vertical position as a percentage of the image height. */
  y: number
  /** Change requested for this location. */
  text: string
}

function percent(value: number): number {
  if (!Number.isFinite(value)) return 0
  return Math.min(100, Math.max(0, Math.round(value)))
}

export function formatImageEditMessage(
  base: string,
  markers: readonly ImageEditMarker[],
): string {
  const parts: string[] = []
  const overall = base.trim()
  if (overall) parts.push(overall)
  let located = 0
  for (const marker of markers) {
    const text = marker.text.trim()
    if (!text) continue
    located += 1
    parts.push(`${located}.(x:${percent(marker.x)}%y:${percent(marker.y)}%)${text}`)
  }
  return parts.join('\n\n')
}
