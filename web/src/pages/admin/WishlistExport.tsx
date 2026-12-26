import { CopyIcon, DownloadIcon, FileTextIcon, SheetIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import type { WishlistAlbum } from '@/api/requests'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { saveFile, wishlistCsv, wishlistText } from '@/lib/wishlistExport'

/** Take the albums the page shows along: as CSV, as text, or on the clipboard. */
export function WishlistExport({
  albums,
  types,
}: {
  albums: WishlistAlbum[]
  types: (album: Pick<WishlistAlbum, 'primaryType' | 'secondaryTypes'>) => string
}) {
  const { t } = useTranslation('admin')
  const text = () => wishlistText(albums, types)
  const name = t('wishlist.export.file')
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text())
      toast(t('wishlist.export.copied', { count: albums.length }))
    } catch {
      // Clipboard blocked (plain http, permissions).
      toast.error(t('wishlist.export.copyFailed'))
    }
  }
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button size="sm" className="ml-auto max-lg:h-11" disabled={albums.length === 0}>
          <DownloadIcon aria-hidden />
          {t('wishlist.export.label')}
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuItem onSelect={() => saveFile(`${name}.csv`, 'text/csv', wishlistCsv(albums))}>
          <SheetIcon aria-hidden />
          {t('wishlist.export.csv')}
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={() => saveFile(`${name}.txt`, 'text/plain', text())}>
          <FileTextIcon aria-hidden />
          {t('wishlist.export.text')}
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={() => void copy()}>
          <CopyIcon aria-hidden />
          {t('wishlist.export.copy')}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
