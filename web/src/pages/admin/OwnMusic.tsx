import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { useAcquisitionServices } from '@/api/acquisitionServices'
import { useCategories } from '@/api/categories'
import { Button } from '@/components/ui/button'
import { onWishlist } from '@/lib/services'

import { AdminDocsLink } from './AdminDocsLink'
import { OwnService } from './OwnService'
import { Sorter } from './Sorter'

/**
 * On the page of the services: what gets and sorts music without a download service. There with
 * Starr as the source of music, and as long as one of them is left; while nobody brings the albums
 * yet it says where that is chosen.
 */
export function OwnMusic() {
  const { t } = useTranslation('admin')
  const music = useCategories().data?.find((c) => c.category === 'music')
  const list = useAcquisitionServices()
  if (!music) return null
  const wishlist = onWishlist(music)
  // A service left behind must stay removable: not knowing whether there is one is said as well.
  const shown = wishlist || (list.data ? list.data.length > 0 : list.isError)
  if (!shown && (music.source || !music.enabled || list.isPending)) return null
  return (
    <section
      aria-labelledby="own-music"
      className="mb-8 rounded-panel border border-line bg-night-1"
    >
      <header className="px-5 py-4">
        <h2 id="own-music" className="type-display text-lg font-bold text-text">
          {t('ownMusic.title')}
        </h2>
        {(wishlist || !shown) && (
          <p className="mt-0.5 max-w-prose text-sm text-text-2">
            {t(wishlist ? 'ownMusic.text' : 'ownMusic.noSource')}
          </p>
        )}
        {wishlist && <AdminDocsLink topic="withoutLidarr" className="mt-1" />}
      </header>
      {shown ? (
        <div className="divide-y divide-line border-t border-line">
          <OwnService wishlist={wishlist} />
          <Sorter wishlist={wishlist} />
        </div>
      ) : (
        <div className="px-5 pb-5">
          <Button asChild>
            <Link to="/admin/media/categories/music">{t('ownMusic.toSettings')}</Link>
          </Button>
        </div>
      )}
    </section>
  )
}
