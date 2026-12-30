import { useEffect, useRef } from 'react'
import { useLocation } from 'react-router'

/**
 * For a block that comes after its page: a link to it from elsewhere finds it only once it is
 * `shown`. Its `id` is `hash` without the `#`.
 */
export function useAnchor<E extends HTMLElement>(hash: `#${string}`, shown: boolean) {
  const block = useRef<E>(null)
  const { hash: wanted } = useLocation()
  useEffect(() => {
    if (shown && wanted === hash) block.current?.scrollIntoView?.({ block: 'center' })
  }, [shown, wanted, hash])
  return block
}
