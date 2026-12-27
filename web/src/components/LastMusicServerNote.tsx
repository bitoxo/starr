import { useTranslation } from 'react-i18next'

import { useCategories } from '@/api/categories'
import { useWishlist } from '@/api/requests'

/**
 * Before the last music server goes: albums still on the wishlist can then only be marked by hand
 * or revoked, since nothing tells Starr any more that one has arrived. While Lidarr is the source
 * those not partly there can move there first. Renders nothing otherwise, nor while the wishlist is
 * the source of music: then the server refuses to let it go.
 */
export function LastMusicServerNote({ serviceId }: { serviceId: number | undefined }) {
  const { t } = useTranslation('admin')
  const music = useCategories().data?.find((c) => c.category === 'music')
  const consumers = music?.consumers ?? []
  const last =
    music?.source?.adapterType !== 'wishlist' &&
    consumers.length > 0 &&
    consumers.every((c) => c.serviceId === serviceId)
  const wishlist = useWishlist({ enabled: last })
  const waiting = wishlist.data?.filter((a) => !a.marked) ?? []
  if (!last || waiting.length === 0) return null
  const source = waiting.some((a) => a.state !== 'partially_available')
    ? music?.source?.serviceName
    : undefined
  return (
    <p className="text-sm text-text-2">
      {t('wishlist.lastServer')}
      {source && ` ${t('wishlist.lastServerMove', { service: source })}`}
    </p>
  )
}
