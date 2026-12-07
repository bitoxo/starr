import type { CategoryName } from '@/api/categories'
import type { components } from '@/api/schema'

type LibraryContent = components['schemas']['LibraryContent']

/**
 * Whether a library may belong to a category at all, as the server enforces it: podcast libraries
 * only to podcasts, audiobooks only from book libraries (Audiobookshelf types its libraries). The
 * library picker shows only these.
 */
export function libraryAllowed(category: CategoryName, content: LibraryContent): boolean {
  if (category === 'podcasts') return content === 'podcasts'
  if (category === 'audiobooks') return content === 'books'
  return content !== 'podcasts'
}

/**
 * Whether a media server library's content type fits a category: a books or music library under
 * Movies is almost certainly a mistake (allowed, but warned about). "Other" (mixed or unknown) fits
 * anything; private content usually sits in a movies or mixed library.
 */
export function libraryFits(category: CategoryName, content: LibraryContent): boolean {
  if (!libraryAllowed(category, content)) return false
  if (content === 'other') return true
  switch (category) {
    case 'movies':
      return content === 'movies'
    case 'series':
      return content === 'series'
    case 'music':
      return content === 'music'
    case 'adult':
      return content === 'movies' || content === 'series'
    case 'podcasts':
    case 'audiobooks':
      return true
  }
}
