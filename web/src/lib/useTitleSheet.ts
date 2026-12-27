import type { MouseEvent } from 'react'
import { type To, useLocation, useNavigate, useSearchParams } from 'react-router'

import type { TitleRef } from '@/api/discover'
import { lendCoverMorph, passFlownCover } from '@/lib/coverMorph'
import { parseTitleRef, titleRefParam } from '@/lib/seasons'

/**
 * The open detail view lives in `?title=movie-27205`, so it is linkable and Back closes it. `raw`
 * is set whenever the parameter is there, also when it names nothing valid: the overlay then says
 * "not found".
 */
export function useTitleSheet() {
  const [params, setParams] = useSearchParams()
  const location = useLocation()
  const navigate = useNavigate()
  const raw = params.get('title')
  const ref = parseTitleRef(raw)
  // How many entries the overlay pushed (artist → album → …): closing goes back past all of
  // them, so Back afterwards does not reopen it. A deep link has none.
  const depth = overlayDepth(location.state)
  const open = (next: TitleRef) => {
    const title = titleRefParam({ kind: next.kind, id: next.id })
    setParams(
      (p) => {
        p.set('title', title)
        return p
      },
      { viewTransition: lendCoverMorph(title), state: { [DEPTH]: depth + 1 } },
    )
  }
  // Swaps the open view for another in place (a Deezer title MusicBrainz knows opens as
  // MusicBrainz's): same history entry, same depth, so Back and close behave as before.
  const replace = (next: TitleRef) => {
    const title = titleRefParam({ kind: next.kind, id: next.id })
    passFlownCover(raw, title)
    setParams(
      (p) => {
        p.set('title', title)
        return p
      },
      { replace: true, state: location.state },
    )
  }
  const close = () => {
    if (depth > 0) {
      navigate(-depth)
      return
    }
    // A deep link: replace the entry, so Back does not reopen it.
    setParams(
      (p) => {
        p.delete('title')
        return p
      },
      { replace: true },
    )
  }
  return { ref, raw, open, replace, close }
}

/**
 * A link that opens `ref` in the overlay over the current page. It has a real address (new tab,
 * copy link); a plain click opens it through `useTitleSheet`, so closing goes back instead of
 * leaving a second entry. `adjust` changes the other parameters of that address. `null` without a
 * ref.
 */
export function useTitleLink(
  ref: TitleRef | null,
  adjust?: (params: URLSearchParams) => void,
): { to: To; onClick: (event: MouseEvent<HTMLAnchorElement>) => void } | null {
  const location = useLocation()
  const { open } = useTitleSheet()
  if (!ref) return null
  const params = new URLSearchParams(location.search)
  params.set('title', titleRefParam({ kind: ref.kind, id: ref.id }))
  adjust?.(params)
  return {
    to: { pathname: location.pathname, search: `?${params.toString()}` },
    onClick: (event) => {
      if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
        return
      }
      event.preventDefault()
      open(ref)
    },
  }
}

const DEPTH = 'detailDepth'

function overlayDepth(state: unknown): number {
  if (state && typeof state === 'object' && DEPTH in state) {
    const value = (state as Record<string, unknown>)[DEPTH]
    if (typeof value === 'number' && Number.isInteger(value) && value > 0) return value
  }
  return 0
}
