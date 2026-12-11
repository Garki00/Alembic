/** Distance outside a list at which a dragged item snaps into its preview order. */
export const SIDEBAR_SNAP_DISTANCE = 10

/** Convert proximity to the leading or trailing edge into scroll pixels per frame. */
export function edgeScrollDelta(pointer: number, start: number, end: number): number {
  const edge = Math.min(40, (end - start) / 3)
  if (edge <= 0) return 0
  const strength = pointer < start + edge ? (pointer - start) / edge - 1
    : pointer > end - edge ? 1 - (end - pointer) / edge : 0
  return Math.sign(strength) * Math.min(14, 2 + 12 * Math.abs(strength))
}
