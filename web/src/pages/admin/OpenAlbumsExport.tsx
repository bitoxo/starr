import { CopyIcon, DownloadIcon, FileTextIcon, SheetIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { type MusicShown, type RequestTitle, useWishlist, type WishlistAlbum } from '@/api/requests'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { copyText } from '@/lib/copy'
import { albumsCsv, albumsText, saveFile } from '@/lib/openAlbumsExport'

/**
 * Take the shown albums along, one line each however many members asked: as CSV, as text, or on the
 * clipboard.
 */
export function OpenAlbumsExport({ titles, music }: { titles: RequestTitle[]; music: MusicShown }) {
  const { t } = useTranslation(['admin', 'member'])
  // By their items: an album marked as there may have no open request any more.
  const shown = new Set(
    titles.flatMap((title) =>
      title.requests.flatMap((r) => r.request.items.map((i) => i.acquisitionId)),
    ),
  )
  const albums = (useWishlist({ music }).data ?? []).filter((a) => shown.has(a.id))
  const types = (a: Pick<WishlistAlbum, 'primaryType' | 'secondaryTypes'>) =>
    [
      a.primaryType && t(`member:music.types.${a.primaryType}`),
      ...a.secondaryTypes.map((s) => t(`member:music.secondary.${s}`)),
    ]
      .filter(Boolean)
      .join(' · ')
  const text = () => albumsText(albums, types)
  const name = t('albums.export.file')
  const copy = async () => {
    if (await copyText(text())) toast(t('albums.export.copied', { count: albums.length }))
    else toast.error(t('albums.export.copyFailed'))
  }
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button size="sm" className="ml-auto max-lg:h-11" disabled={albums.length === 0}>
          <DownloadIcon aria-hidden />
          {t('albums.export.label')}
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuItem onSelect={() => saveFile(`${name}.csv`, 'text/csv', albumsCsv(albums))}>
          <SheetIcon aria-hidden />
          {t('albums.export.csv')}
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={() => saveFile(`${name}.txt`, 'text/plain', text())}>
          <FileTextIcon aria-hidden />
          {t('albums.export.text')}
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={() => void copy()}>
          <CopyIcon aria-hidden />
          {t('albums.export.copy')}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
