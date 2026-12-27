import { useEffect, useRef } from 'react'
import { useLocation, useNavigate } from 'react-router'

/**
 * Whether a layer is open, kept in a history entry of its own: Back closes it, and closing it goes
 * back. A link inside it takes that entry (`replace`), so Back does not open it again.
 */
export function useLayerEntry(name: string): [boolean, (open: boolean) => void] {
  const { pathname, search, hash, state, key } = useLocation()
  const navigate = useNavigate()
  const here = state as { layer?: unknown } | null
  const open = here?.layer === name
  // Opened or closed twice at once (two quick taps) it takes one step.
  const moving = useRef(false)
  useEffect(() => {
    moving.current = false
  }, [key])
  const setOpen = (next: boolean) => {
    if (next === open || moving.current) return
    moving.current = true
    if (next) {
      void navigate({ pathname, search, hash }, { state: { ...here, layer: name } })
    } else {
      void navigate(-1)
    }
  }
  return [open, setOpen]
}
