/** For admins. Each has its text in `admin:docs`. Only admin pages may import this file. */
export const ADMIN_DOCS = {
  home: '/',
  updates: '/updates/',
  quickStart: '/quick-start/',
  addressAndKey: '/services/#address-and-key',
  connecting: '/troubleshooting/#connecting-services',
  olderVersions: '/services/#older-versions',
  audiobookshelfRights: '/services/#audiobookshelf',
  mirror: '/musicbrainz-mirror/',
  discoverClosed: '/categories/#discover-stays-closed',
  requestsClosed: '/categories/#requests-stay-closed',
  privateCategory: '/private-category/',
  nothingArrives: '/troubleshooting/#approved-but-nothing-arrives',
  withoutLidarr: '/music-without-lidarr/',
  tagFiles: '/music-without-lidarr/#tag-your-files',
  ownService: '/own-service/',
  sorter: '/sorter/#set-it-up',
  sorterTrouble: '/sorter/#when-the-sorter-needs-you',
  leaving: '/leaving-lidarr/',
  leavingArtists: '/leaving-lidarr/#6-take-over-the-artists',
  soundAnalysis: '/plays-and-mixes/#sound-analysis',
  goLive: '/accounts/#go-live',
  planWaits: '/accounts/#when-starr-waits-for-your-approval',
  lookFirst: '/accounts/#pause-and-resume',
  webhook: '/notifications/#what-a-webhook-receives',
} as const

export type AdminDocsTopic = keyof typeof ADMIN_DOCS

/** The error codes of a service that have a page, by what the check or the server calls them. */
const SERVICE_ERROR: Partial<Record<string, AdminDocsTopic>> = {
  transient: 'connecting',
  not_found: 'connecting',
  credentials_invalid: 'connecting',
  'validation.tmdb_read_token': 'connecting',
  version_unsupported: 'olderVersions',
  key_not_admin: 'audiobookshelfRights',
  key_rights_missing: 'audiobookshelfRights',
}

/** The page that helps with a service's error, if there is one. */
export function serviceErrorTopic(code: string | null | undefined): AdminDocsTopic | null {
  return SERVICE_ERROR[code ?? ''] ?? null
}
