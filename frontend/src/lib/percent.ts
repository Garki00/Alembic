/** Percentage readings for the composer status area. */

/**
 * Format a share as a percentage without rounding a partial hit up to 100.
 *
 * Extra decimal places are added only when the requested precision would print
 * `100` for a value below the total, so a cache hit rate never claims a full
 * hit it did not have.
 * @param value - counted part, such as cached prompt tokens.
 * @param total - denominator, such as all prompt tokens.
 * @param digits - preferred decimal places.
 * @returns percentage text without the `%` sign, or null when the share is unknown.
 */
export function formatPercent(value: number, total: number, digits = 1): string | null {
  if (!Number.isFinite(value) || !Number.isFinite(total)) return null
  const read = Math.trunc(value)
  const whole = Math.trunc(total)
  if (read < 0 || whole <= 0) return null
  if (read >= whole) return '100'

  for (let places = Math.max(0, Math.trunc(digits)); places <= 9; places += 1) {
    const scale = 10 ** places
    const numerator = BigInt(read) * 100n * BigInt(scale) * 2n + BigInt(whole)
    const units = Number(numerator / (2n * BigInt(whole)))
    if (units >= 100 * scale) continue
    const integer = Math.floor(units / scale)
    const fraction = units % scale
    return fraction === 0
      ? String(integer)
      : `${integer}.${String(fraction).padStart(places, '0')}`
  }
  return '99.9'
}
