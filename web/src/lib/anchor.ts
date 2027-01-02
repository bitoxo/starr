import { type QueryClient, useQueryClient } from '@tanstack/react-query'
import { useEffect, useRef } from 'react'
import { useLocation } from 'react-router'

import { focusElement } from './returnFocus'

/**
 * The navigation last followed to its block, by its key: once each, so a block that changes its
 * place later does not pull the page along. Per running app, which its query client stands for.
 */
const followed = new WeakMap<QueryClient, string>()

/**
 * For a block that comes after its page: a link to it from elsewhere finds it only once it is
 * `shown`. Its `id` is `hash` without the `#`.
 */
export function useAnchor<E extends HTMLElement>(hash: `#${string}`, shown: boolean) {
  const block = useRef<E>(null)
  const app = useQueryClient()
  const { hash: wanted, key } = useLocation()
  useEffect(() => {
    const found = block.current
    if (shown && wanted === hash && found && followed.get(app) !== key) {
      followed.set(app, key)
      found.scrollIntoView?.({ block: 'center' })
      // As with a plain anchor: whoever goes on with the keyboard goes on from there.
      focusElement(found, { quiet: true })
    }
    // `key`: again whenever a link to it is followed.
  }, [app, shown, wanted, hash, key])
  return block
}
