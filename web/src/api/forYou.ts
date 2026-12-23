import { hasMixes, useMyMixes } from './mixes'
import { useHasListening } from './plays'

/**
 * Whether the member has a "For you": a listening page, mixes, or some of theirs still to be
 * removed. `undefined` until known, like {@link useHasListening}.
 */
export function useHasForYou(): boolean | undefined {
  const listening = useHasListening()
  const mixes = useMyMixes({ enabled: listening === false, follow: false })
  if (listening !== false) return listening
  return mixes.data && hasMixes(mixes.data)
}
