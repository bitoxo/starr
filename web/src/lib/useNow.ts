import { useEffect, useState } from 'react'

/** The time, renewed every half minute: for "5 minutes ago" on a page that stays open. */
export function useNow(): Date {
  const [now, setNow] = useState(() => new Date())
  useEffect(() => {
    const look = setInterval(() => setNow(new Date()), 30_000)
    return () => clearInterval(look)
  }, [])
  return now
}
