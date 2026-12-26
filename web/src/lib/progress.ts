import { useState } from 'react'

/**
 * Whether `value` last went down. Progress glides forwards only: a lower value means that something
 * else is shown in the same place (the next season, a second try), so it is there at once.
 */
export function useFell(value: number): boolean {
  const [last, setLast] = useState({ value, fell: false })
  if (Object.is(last.value, value)) return last.fell
  const fell = value < last.value
  setLast({ value, fell })
  return fell
}
