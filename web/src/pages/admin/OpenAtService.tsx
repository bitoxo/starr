import { TriangleAlertIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { useCategories } from '@/api/categories'
import type { OpenRequests } from '@/api/services'
import { Button } from '@/components/ui/button'
import { OPEN_ALBUMS } from '@/lib/services'

/**
 * Said before a service is removed: how many requests are still open there, as numbers only (also
 * for the private category), for music how to move the albums first, and what happens to the rest.
 * Renders nothing without open requests.
 */
export function OpenAtService({
  open,
  service,
  onLeave,
}: {
  open: OpenRequests[]
  service: string
  /** A link leads to where the albums move. */
  onLeave: () => void
}) {
  const { t } = useTranslation(['admin', 'common'])
  if (open.length === 0) return null
  const music = open.find((o) => o.category === 'music')
  return (
    <section
      aria-label={t('services.delete.open.title')}
      className="flex flex-col gap-2 text-sm text-text-2"
    >
      <h3 className="flex items-center gap-2 font-semibold text-text">
        <TriangleAlertIcon aria-hidden className="size-4 shrink-0 text-warn" />
        {t('services.delete.open.title')}
      </h3>
      <ul className="flex list-disc flex-col gap-1 pl-5 marker:text-text-3">
        {open.map(({ category, requests, underWay }) => (
          <li key={category}>
            {t('services.delete.open.count', {
              category: t(`common:categories.${category}`),
              count: requests,
              service,
            })}
            {underWay > 0 && ` ${t('services.delete.open.underWay', { count: underWay })}`}
          </li>
        ))}
      </ul>
      {music && <MoveFirst open={music} service={service} onLeave={onLeave} />}
      <p>{t('services.delete.open.fails', { service })}</p>
      {music && <p>{t('services.delete.open.moveLater')}</p>}
      {open.some((o) => o.category !== 'music') && <p>{t('services.delete.open.submitAgain')}</p>}
    </section>
  )
}

/** Albums move only to the wishlist, and only once it is the source of music. */
function MoveFirst({
  open,
  service,
  onLeave,
}: {
  open: OpenRequests
  service: string
  onLeave: () => void
}) {
  const { t } = useTranslation('admin')
  const music = useCategories().data?.find((c) => c.category === 'music')
  const onList = music?.source?.adapterType === 'wishlist'
  return (
    <>
      {music && open.waiting > 0 && (
        <>
          <p className="text-text">
            {t(onList ? 'services.delete.open.move' : 'services.delete.open.moveAfterSwitch')}
          </p>
          <Button asChild size="sm" className="self-start">
            {/* Before the switch, the block could offer the way back to this service. */}
            <Link to={onList ? OPEN_ALBUMS : OPEN_ALBUMS.pathname} onClick={onLeave}>
              {t(onList ? 'services.delete.open.toMove' : 'services.delete.open.toSource')}
            </Link>
          </Button>
        </>
      )}
      {open.underWay > 0 && (
        <p className="text-text">{t('services.delete.open.wait', { service })}</p>
      )}
    </>
  )
}
