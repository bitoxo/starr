import {
  createContext,
  type ReactNode,
  use,
  useCallback,
  useLayoutEffect,
  useMemo,
  useState,
} from 'react'

/*
 * The place of the phone's menu. While something is selected the selection's bar has it, and the
 * menu makes room (design README, "Selection bar").
 */

interface MenuPlace {
  /** Somebody else has the place now. */
  taken: boolean
  /** Where who takes it is drawn: beside the menu, outside of the page. */
  slot: HTMLElement | null
  setSlot: (slot: HTMLElement | null) => void
  /** Takes the place; the answer gives it back. */
  take: () => () => void
}

const MenuPlaceContext = createContext<MenuPlace | null>(null)

export function MenuPlaceProvider({ children }: { children: ReactNode }) {
  const [slot, setSlot] = useState<HTMLElement | null>(null)
  const [holders, setHolders] = useState(0)
  const take = useCallback(() => {
    setHolders((n) => n + 1)
    return () => setHolders((n) => n - 1)
  }, [])
  const taken = holders > 0
  const place = useMemo(() => ({ taken, slot, setSlot, take }), [taken, slot, take])
  return <MenuPlaceContext value={place}>{children}</MenuPlaceContext>
}

/** Beside the menu: what takes its place appears here. */
export function MenuPlaceSlot() {
  return <div ref={use(MenuPlaceContext)?.setSlot} className="lg:hidden" />
}

export function useMenuPlaceTaken(): boolean {
  return use(MenuPlaceContext)?.taken ?? false
}

/** Takes the menu's place while `wanted`. The slot is `undefined` where there is no menu. */
export function useMenuPlace(wanted: boolean): HTMLElement | null | undefined {
  const place = use(MenuPlaceContext)
  const take = place?.take
  useLayoutEffect(() => (wanted ? take?.() : undefined), [wanted, take])
  return place ? place.slot : undefined
}
