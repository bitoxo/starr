import { useState } from 'react'
import { useSearchParams } from 'react-router'

import { useSession } from '@/auth/session'

/**
 * The table's search text: in the URL while the private category is locked (a locked admin
 * cannot search private titles anyway), only in the page while it is open. `also`: what else
 * changes in the URL with it.
 */
export function useSearchText(): [
  string,
  (value: string, also?: Record<string, string | undefined>) => void,
] {
  const unlocked = useSession().me?.privateCategory?.unlocked === true
  const [params, setParams] = useSearchParams()
  const inUrl = params.get('q') ?? ''
  const [local, setLocal] = useState(inUrl)
  return [
    unlocked ? local : inUrl,
    (value, also = {}) => {
      setLocal(value)
      setParams(
        (current) => {
          const next = new URLSearchParams(current)
          for (const [key, one] of Object.entries({ ...also, q: unlocked ? '' : value })) {
            if (one) next.set(key, one)
            else next.delete(key)
          }
          return next
        },
        { replace: true },
      )
    },
  ]
}
