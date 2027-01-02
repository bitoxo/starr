import { ArrowLeftIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { Link, NavLink, useLocation } from 'react-router'

import { Marker } from '@/components/Marker'
import { Button } from '@/components/ui/button'
import { KEEP_PLACE, OWN_PLACE } from '@/lib/scrollPlaces'
import { cn } from '@/lib/utils'

import { placeOf } from './nav'

/** Above an admin page: the other pages of its place, or the way back to the list of them. */
export function PlaceNav({ albumNotes }: { albumNotes: boolean }) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const place = placeOf(pathname, { albumNotes })
  if (!place) return null
  const label = t(place.label as 'nav.people')
  if (place.kind === 'back') {
    return (
      <Button asChild variant="ghost" size="sm" className="mb-3 -ml-3">
        <Link to={place.to} state={OWN_PLACE}>
          <ArrowLeftIcon aria-hidden />
          {label}
        </Link>
      </Button>
    )
  }
  return (
    <nav
      key={place.label}
      aria-label={label}
      data-marker-row
      className="isolate mb-5 flex flex-wrap gap-1 rounded-card lg:w-fit lg:rounded-full lg:border lg:border-line lg:bg-night-1 lg:p-0.5"
    >
      {place.pages.map(({ to, label }) => (
        <NavLink
          key={to}
          to={to}
          state={KEEP_PLACE}
          className={({ isActive }) =>
            cn(
              'relative inline-flex min-h-8 items-center rounded-full px-3.5 py-1 text-sm text-text-2 transition-colors hover:text-text max-lg:min-h-11',
              isActive && 'text-text',
            )
          }
        >
          {({ isActive }) => (
            <>
              {isActive && <Marker />}
              {t(label as 'nav.people')}
            </>
          )}
        </NavLink>
      ))}
    </nav>
  )
}
