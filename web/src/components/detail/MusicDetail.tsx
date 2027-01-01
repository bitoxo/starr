import { CalendarIcon, DiscIcon, ExternalLinkIcon } from 'lucide-react'
import { type CSSProperties, useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { coverImage, deezerPage, isDeezerId } from '@/api/categories'
import {
  type AlbumDetails,
  type ArtistDetails,
  type Availability,
  type DiscographyAlbum,
  type LabelAlbum,
  type LabelDetails,
  type MusicBrainzMatch,
  useAlbum,
  useArtist,
  useCreateRequest,
  useDiscoverCategories,
  useLabel,
  useSimilarArtists,
} from '@/api/discover'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { ArtistLane } from '@/components/ArtistLane'
import {
  MissingAlbumButton,
  MissingAlbums,
  NoteThisAlbum,
} from '@/components/albumNotes/MissingAlbums'
import { Marker } from '@/components/Marker'
import type { UnitJourney } from '@/components/StatusJourney'
import { useAdminBehind } from '@/auth/session'
import { DetailLoad, MorphTarget } from '@/components/detail/states'
import { useDetailDocumentTitle, useDetailMemory } from '@/lib/detailStage'
import {
  ArtistPicture,
  CategoryLine,
  Credit,
  DetailBody,
  DetailHeader,
  DetailTabs,
  DetailTitle,
  Facts,
  FactList,
  FollowButton,
  FollowSwitch,
  Monogram,
  RequestCard,
  SectionHeading,
  SelectionBar,
} from '@/components/detail/parts'
import { QuotaNote } from '@/components/Allowance'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Tracklist } from '@/components/Tracklist'
import { CoverFallback } from '@/components/CoverFallback'
import { Glide } from '@/components/Disclosure'
import { FramedImage } from '@/components/FadeImage'
import { Cover } from '@/components/Poster'
import { AvailabilityChip } from '@/components/RequestStatus'
import { StatusChip } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { deezerNumber } from '@/lib/albumNotes'
import { discs } from '@/lib/detail'
import { followBrings } from '@/lib/follows'
import { formatDay, formatNumber, formatRegion, formatSeconds } from '@/lib/format'
import { useJourneyTitle } from '@/lib/journey'
import { focusElement } from '@/lib/returnFocus'
import { coverLift } from '@/lib/motion'
import {
  activeYears,
  defaultReleaseCount,
  type DiscographyOrder,
  discographyGroups,
  labelTypeKey,
  toggleGroup,
} from '@/lib/music'
import { cardState, unitsState } from '@/lib/states'
import { sampleCoverTint } from '@/lib/tint'
import { useTitleSheet } from '@/lib/useTitleSheet'
import { cn } from '@/lib/utils'

/** Whether a member can still ask for an album: not there and not asked for by them. */
function canRequest(status: Availability, mine: boolean) {
  return status !== 'available' && !mine
}

/** "Genres from MusicBrainz (CC BY-NC-SA)", linking to the licence. */
function GenresCredit({ attributions }: { attributions: AlbumDetails['attributions'] }) {
  const { t } = useTranslation('member')
  return (
    <Credit attributions={attributions} data="genres">
      {(credit) =>
        t('detail.genresCredit', { source: credit.source, licence: credit.licence ?? '' })
      }
    </Credit>
  )
}

/**
 * A Deezer title MusicBrainz knows opens as MusicBrainz's own page, in place of the Deezer view
 * (same history entry): that page can be requested.
 */
function useOpenMapped(kind: 'album' | 'artist', mbid: string | null | undefined) {
  const { replace } = useTitleSheet()
  const opened = useRef<string | null>(null)
  useEffect(() => {
    if (!mbid || opened.current === mbid) return
    opened.current = mbid
    replace({ kind, id: mbid })
  }, [kind, mbid, replace])
}

/** MusicBrainz's pages to add what it lacks (and Harmony, which imports a Deezer release). */
const MB_ADD_RELEASE = 'https://musicbrainz.org/release/add'
const MB_ADD_ARTIST = 'https://musicbrainz.org/artist/create'
const HARMONY = 'https://harmony.pulsewidth.org.uk/release'

/**
 * For an admin in member view only: why members can't request a Deezer title MusicBrainz does not
 * know (yet), and where to add it. Members see the neutral note alone.
 */
function AddToMusicBrainz({ kind, id }: { kind: 'album' | 'artist'; id: string }) {
  const { t } = useTranslation('member')
  const admin = useAdminBehind()
  if (!admin) return null
  const page = deezerPage(kind, id)
  const links =
    kind === 'album'
      ? [
          { href: MB_ADD_RELEASE, label: t('music.adminHelp.addRelease') },
          ...(page
            ? [
                {
                  href: `${HARMONY}?url=${encodeURIComponent(page)}`,
                  label: t('music.adminHelp.importWithHarmony'),
                },
              ]
            : []),
        ]
      : [{ href: MB_ADD_ARTIST, label: t('music.adminHelp.addArtist') }]
  return (
    <div className="flex flex-col gap-2 border-t border-line pt-4 text-sm">
      <p className="text-text-3">{t('music.adminHelp.explain')}</p>
      <ul className="flex flex-col gap-2">
        {links.map((link) => (
          <li key={link.href}>
            <a
              href={link.href}
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex items-center gap-1.5 rounded-control text-text underline decoration-text-3 underline-offset-4 hover:decoration-text"
            >
              <ExternalLinkIcon aria-hidden className="size-3.5 text-text-3" strokeWidth={1.75} />
              {link.label}
            </a>
          </li>
        ))}
      </ul>
    </div>
  )
}

/** What a Deezer view says instead of offering a request; `null` for MusicBrainz's pages. */
function useDeezerNote(kind: 'album' | 'artist', match: MusicBrainzMatch | null | undefined) {
  const { t } = useTranslation('member')
  if (match == null || match === 'found') return null
  if (match === 'unknown') return t('music.musicBrainzUnknown')
  return kind === 'album' ? t('music.notInMusicBrainz') : t('music.artistNotInMusicBrainz')
}

/** An album in the detail overlay: flat cover tint, tracklist first (A7). */
export function AlbumDetail({ id }: { id: string }) {
  const album = useAlbum(id)
  const mapped = album.data?.musicbrainzId
  useOpenMapped('album', mapped)
  if (!album.data || mapped) {
    return <DetailLoad kind="album" error={album.error} onRetry={() => void album.refetch()} />
  }
  return <AlbumView album={album.data} />
}

function AlbumView({ album }: { album: AlbumDetails }) {
  const { t } = useTranslation(['member', 'common'])
  const journeyTitle = useJourneyTitle()
  const { open } = useTitleSheet()
  const create = useCreateRequest()
  const errorMessage = useApiErrorMessage()
  const card = useRef<HTMLElement>(null)
  const [tab, setTab] = useState('tracks')
  // The tint lives in this view only: sampled from the loaded cover, never stored (A1).
  const [tint, setTint] = useState<string | null>(null)
  const [failed, setFailed] = useState(false)
  useDetailDocumentTitle(album.title)

  const { totalSeconds } = discs(album.tracks)
  const requestable = album.requestable && canRequest(album.status, album.requestedByMe)
  const state = cardState(album)
  const deezerNote = useDeezerNote('album', album.musicbrainzMatch)
  const deezerId = deezerNumber(album.id)
  const note =
    deezerNote ??
    (!album.requestable
      ? t('music.notRequestable')
      : album.status === 'available' && album.openIn.length === 0
        ? // Where an admin has only said so, its own journey says as much as is known.
          album.journeys.some(({ journey }) => journey.byWord && journey.byWord !== 'matched')
          ? null
          : t('music.isAvailable')
        : album.status === 'requested' && !album.requestedByMe && album.journeys.length === 0
          ? t('title.isRequestedByOthers')
          : null)

  const artistLink = (className?: string) =>
    album.artistId ? (
      <button
        type="button"
        onClick={() => album.artistId && open({ kind: 'artist', id: album.artistId })}
        className={cn(
          'cursor-pointer rounded-control text-left text-text underline decoration-text-3 underline-offset-4 hover:decoration-text',
          className,
        )}
      >
        {album.artist}
      </button>
    ) : (
      <span className={className}>{album.artist}</span>
    )

  // The label's own view, where MusicBrainz names the label by MBID.
  const labelLink = (className?: string) =>
    album.labelId ? (
      <button
        type="button"
        onClick={() => album.labelId && open({ kind: 'label', id: album.labelId })}
        className={cn(
          'cursor-pointer rounded-control text-left text-text-2 underline decoration-text-3 underline-offset-4 hover:text-text hover:decoration-text',
          className,
        )}
      >
        {album.label}
      </button>
    ) : (
      <span className={className}>{album.label}</span>
    )

  const surface: CSSProperties | undefined = tint
    ? ({ '--tint': tint } as CSSProperties)
    : undefined

  return (
    <article
      style={surface}
      className={cn('min-h-full', tint && 'detail-tint')}
      data-tinted={tint ? '' : undefined}
    >
      <DetailHeader
        backdrop={null}
        square
        cover={
          <MorphTarget>
            {album.cover && !failed ? (
              <FramedImage
                src={coverImage(album.cover, '500')}
                srcSet={`${coverImage(album.cover, '250')} 250w, ${coverImage(album.cover, '500')} 500w`}
                sizes="(min-width: 640px) 176px, 112px"
                alt=""
                decoding="async"
                onLoad={(event) => setTint(sampleCoverTint(event.currentTarget))}
                onError={() => setFailed(true)}
                className="aspect-square w-full rounded-card shadow-[0_12px_28px_rgb(0_0_0/0.45)] ring-1 ring-text/10"
              />
            ) : (
              <CoverFallback
                title={album.title}
                category="music"
                className="aspect-square rounded-card"
              />
            )}
          </MorphTarget>
        }
      >
        <CategoryLine category="music" />
        <DetailTitle note={album.disambiguation}>{album.title}</DetailTitle>
        {album.artist && artistLink('self-start text-lg')}
        <Facts>
          {album.releaseDate ? (
            <span className="flex items-center gap-1.5">
              <CalendarIcon aria-hidden className="size-3.5 text-text-3" strokeWidth={1.75} />
              <span className="type-data text-text">{formatDay(album.releaseDate)}</span>
            </span>
          ) : (
            album.year != null && <span className="type-data text-text">{album.year}</span>
          )}
          {album.trackCount != null && (
            <span className="flex items-center gap-1.5">
              <DiscIcon aria-hidden className="size-3.5 text-text-3" strokeWidth={1.75} />
              <span className="type-data text-text">
                {t('music.tracks', { count: album.trackCount })}
                {totalSeconds != null && ` · ${formatSeconds(totalSeconds)}`}
              </span>
            </span>
          )}
          {album.label && labelLink()}
          {album.releaseType && <span>{t(`music.types.${album.releaseType}`)}</span>}
          {album.secondaryTypes.map((s) => (
            <StatusChip key={s} tone="neutral">
              {t(`music.secondary.${s}`)}
            </StatusChip>
          ))}
        </Facts>
      </DetailHeader>

      <DetailBody
        aside={
          <>
            <RequestCard
              cardRef={card}
              target={{ kind: 'album', id: album.id }}
              state={state}
              note={note}
              journeyTitle={journeyTitle(album.artist, 'artist', null, album.title)}
              journeys={album.journeys}
              openIn={album.openIn}
              openInPrimary={!requestable}
              quota={
                <QuotaNote
                  category="music"
                  units={album.status === 'requested' ? 0 : 1}
                  joined={album.status === 'requested' ? 1 : 0}
                />
              }
              action={
                requestable && (
                  <ActionButton
                    variant="primary"
                    className="w-full"
                    busy={create.isPending}
                    doing={deezerId === null ? 'requesting' : 'lookingUp'}
                    onClick={(event) => {
                      const hadFocus = event.currentTarget === document.activeElement
                      create.mutate(
                        { kind: 'album', titleId: album.id },
                        {
                          onSuccess: ({ request }) => {
                            const pending = request.state === 'pending_approval'
                            toast(
                              t(
                                pending
                                  ? 'discover.card.requestedPending'
                                  : 'discover.card.requestedApproved',
                                { title: album.title },
                              ),
                            )
                            if (hadFocus && card.current)
                              focusElement(card.current, { quiet: true })
                          },
                          onError: (error) => toast.error(errorMessage(error)),
                        },
                      )
                    }}
                  >
                    {t('detail.requestAlbum')}
                  </ActionButton>
                )
              }
            >
              {album.musicbrainzMatch === 'notFound' && (
                <>
                  {deezerId !== null && <NoteThisAlbum deezerId={deezerId} />}
                  <AddToMusicBrainz kind="album" id={album.id} />
                </>
              )}
            </RequestCard>
          </>
        }
      >
        <DetailTabs
          value={tab}
          onValueChange={setTab}
          tabs={[
            {
              value: 'tracks',
              label: t('detail.tabs.tracks'),
              content: <Tracklist album={album} />,
            },
            {
              value: 'details',
              label: t('detail.tabs.details'),
              content: (
                <div className="flex flex-col gap-6">
                  <FactList
                    rows={[
                      [t('detail.facts.disambiguation'), album.disambiguation],
                      [t('detail.facts.artist'), album.artist && artistLink()],
                      [
                        t('detail.facts.released'),
                        album.releaseDate && (
                          <span key="v" className="type-data">
                            {formatDay(album.releaseDate)}
                          </span>
                        ),
                      ],
                      [t('detail.facts.label'), album.label && labelLink('text-text')],
                      [
                        t('detail.facts.type'),
                        album.releaseType && t(`music.types.${album.releaseType}`),
                      ],
                      [
                        t('detail.facts.length'),
                        totalSeconds != null && (
                          <span key="v" className="type-data">
                            {formatSeconds(totalSeconds)}
                          </span>
                        ),
                      ],
                      [t('detail.facts.genres'), album.genres.join(', ')],
                    ]}
                  />
                  {album.genres.length > 0 && <GenresCredit attributions={album.attributions} />}
                </div>
              ),
            },
          ]}
        />
      </DetailBody>
    </article>
  )
}

/** From this many albums on, a request is confirmed first. */
const CONFIRM_FROM = 20

/**
 * An artist: round monogram, discography with state, album requests, the follow button (A7). The
 * default view comes first; "Show all" loads the whole discography only when pressed.
 */
export function ArtistDetail({ id }: { id: string }) {
  // "Show all" survives a visit to an album and back.
  const [all, setAll] = useDetailMemory(`artist:${id}:all`, false)
  const artist = useArtist(id)
  const mapped = artist.data?.musicbrainzId
  useOpenMapped('artist', mapped)
  const full = useArtist(id, { all: true, enabled: all })
  if (!artist.data || mapped) {
    return <DetailLoad kind="artist" error={artist.error} onRetry={() => void artist.refetch()} />
  }
  return (
    <ArtistView
      artist={artist.data}
      all={all}
      setAll={setAll}
      full={{
        data: all ? full.data : undefined,
        failed: all && !full.data && full.isError && !full.isFetching,
        retry: () => void full.refetch(),
      }}
    />
  )
}

function ArtistView({
  artist: defaultView,
  all,
  setAll,
  full,
}: {
  artist: ArtistDetails
  all: boolean
  setAll: (all: boolean) => void
  /** The whole discography once loaded ("Show all"). */
  full: { data: ArtistDetails | undefined; failed: boolean; retry: () => void }
}) {
  const { t } = useTranslation(['member', 'common'])
  const journeyTitle = useJourneyTitle()
  const create = useCreateRequest()
  const errorMessage = useApiErrorMessage()
  const card = useRef<HTMLElement>(null)
  const [tab, setTab] = useState('discography')
  const [confirming, setConfirming] = useState(false)
  /** Where focus goes once a confirmed request is sent. */
  const selectionBar = useRef<HTMLElement>(null)
  const discographyId = useId()
  // Until the whole discography is there, the default view stays.
  const artist = full.data ?? defaultView
  // An artist without any album of the release types: the server sent the whole discography.
  const onlyOthers =
    defaultView.albums.length > 0 && defaultView.albums.every((a) => !a.inDefaultView)
  const expanded = onlyOthers || (all && full.data !== undefined)
  const loadingAll = all && full.data === undefined && !full.failed
  // Ticks survive a visit to an album and back.
  const [picked, setPicked] = useDetailMemory<string[]>(`artist:${artist.id}:picked`, [])
  useDetailDocumentTitle(artist.name)
  const titleRef = { kind: 'artist', id: artist.id } as const
  const deezerNote = useDeezerNote('artist', artist.musicbrainzMatch)
  // Only what Starr stored could be shown: following works, requesting albums waits.
  const stored = artist.fallback === 'stored'
  // Deezer's albums MusicBrainz does not know (yet) open their own view, never a request.
  const choosable = (a: DiscographyAlbum) =>
    artist.requestable && !stored && !isDeezerId(a.id) && canRequest(a.status, a.requestedByMe)
  // Only what can still be chosen counts: a request may have taken some meanwhile.
  const selected = new Set(
    picked.filter((pid) => artist.albums.some((a) => a.id === pid && choosable(a))),
  )
  // "Most played" needs listens (ListenBrainz); without any the order stays newest first.
  const [chosenOrder, setOrder] = useDetailMemory<DiscographyOrder>(
    `artist:${artist.id}:order`,
    'newest',
  )
  const anyListens = artist.albums.some((a) => a.listens != null)
  const order = anyListens ? chosenOrder : 'newest'
  const groups = discographyGroups(artist.albums, expanded, order)
  const anyChoosable = artist.albums.some(choosable)
  const state = unitsState(artist.journeys, { tracks: false })

  // Showing fewer drops the hidden albums from the choice: nothing goes out unseen.
  const collapse = () => {
    if (all) {
      const shown = new Set(artist.albums.filter((a) => a.inDefaultView).map((a) => a.id))
      setPicked([...selected].filter((pid) => shown.has(pid)))
    }
    setAll(!all)
  }
  const toggleLabel = t(all && !loadingAll ? 'music.showFewer' : 'music.showAllReleases')
  const toggle = (albumId: string, on: boolean) => {
    const next = new Set(selected)
    if (on) next.add(albumId)
    else next.delete(albumId)
    setPicked([...next])
  }
  const submit = (focusAfter: HTMLElement | null) =>
    create.mutate(
      {
        kind: 'artist',
        titleId: artist.id,
        // Discography order, newest first.
        albums: artist.albums.filter((a) => selected.has(a.id)).map((a) => a.id),
      },
      {
        onSuccess: ({ request }) => {
          setPicked([])
          const pending = request.state === 'pending_approval'
          toast(
            t(pending ? 'discover.card.requestedPending' : 'discover.card.requestedApproved', {
              title: artist.name,
            }),
          )
          if (focusAfter?.isConnected) focusElement(focusAfter, { quiet: true })
        },
        onError: (error) => toast.error(errorMessage(error)),
      },
    )

  const quotaNote = (
    <QuotaNote
      category="music"
      units={artist.albums.filter((a) => selected.has(a.id) && a.status !== 'requested').length}
      joined={artist.albums.filter((a) => selected.has(a.id) && a.status === 'requested').length}
    />
  )
  const cardNote = deezerNote ?? (!artist.requestable ? t('music.notRequestable') : null)

  return (
    <article>
      <DetailHeader
        backdrop={null}
        square
        cover={
          <MorphTarget>
            <ArtistPicture
              name={artist.name}
              picture={artist.cover}
              sizes="(min-width: 640px) 176px, 112px"
              className="text-4xl sm:text-5xl"
            />
          </MorphTarget>
        }
      >
        <CategoryLine category="music" extra={t('journey.artist', { ns: 'common' })} />
        <DetailTitle note={artist.disambiguation}>{artist.name}</DetailTitle>
        {/* Stored data holds only the recent albums: no count that reads as the whole discography.
            The count is what the discography shows by default; "Show all" does not change it. */}
        {!stored && (
          <Facts>
            <span className="type-data text-text">
              {t('detail.releases', { count: defaultReleaseCount(defaultView.albums) })}
            </span>
          </Facts>
        )}
        {artist.requestable && <FollowButton titleRef={titleRef} name={artist.name} />}
      </DetailHeader>

      <DetailBody
        aside={
          // Nothing to say yet (no state, no note, no requests): no empty card. Picking albums
          // is the discography's own bar.
          (state ||
            cardNote ||
            artist.journeys.length > 0 ||
            artist.musicbrainzMatch === 'notFound') && (
            <RequestCard
              cardRef={card}
              target={titleRef}
              state={state}
              note={cardNote}
              journeyTitle={journeyTitle(artist.name, 'artist')}
              journeys={artist.journeys}
              // Each album's journey lives on its page: here only which albums, linked.
              summary={<RequestedAlbums journeys={artist.journeys} />}
            >
              {artist.musicbrainzMatch === 'notFound' && (
                <AddToMusicBrainz kind="artist" id={artist.id} />
              )}
            </RequestCard>
          )
        }
      >
        <DetailTabs
          value={tab}
          onValueChange={setTab}
          tabs={[
            {
              value: 'discography',
              label: t('detail.tabs.discography'),
              content: (
                <section
                  aria-labelledby={discographyId}
                  aria-busy={loadingAll || undefined}
                  className="flex flex-col gap-6"
                >
                  <div className="flex flex-wrap items-baseline justify-between gap-2">
                    <SectionHeading id={discographyId}>{t('music.discography')}</SectionHeading>
                    <div className="flex flex-wrap items-center gap-2">
                      {anyListens && <OrderChoice value={order} onChange={setOrder} />}
                      {artist.showAll && !onlyOthers && (all || artist.albums.length > 0) && (
                        <ActionButton
                          variant="ghost"
                          size="sm"
                          busy={loadingAll}
                          doing="loading"
                          aria-pressed={expanded}
                          onClick={collapse}
                        >
                          {toggleLabel}
                        </ActionButton>
                      )}
                    </div>
                  </div>
                  {full.failed && (
                    <div
                      role="alert"
                      className="flex flex-wrap items-center justify-between gap-3 rounded-card border border-line px-4 py-3 text-sm text-text-2"
                    >
                      {t('music.allFailed')}
                      <Button variant="secondary" size="sm" onClick={full.retry}>
                        {t('actions.retry', { ns: 'common' })}
                      </Button>
                    </div>
                  )}
                  {stored && <p className="text-sm text-text-3">{t('music.storedOnly')}</p>}
                  {groups.length === 0 && !stored && (
                    <p className="rounded-card border border-dashed border-line px-4 py-8 text-center text-text-3">
                      {t('music.noReleases')}
                    </p>
                  )}
                  {groups.length > 0 && (
                    <Glide state={expanded} className="flex flex-col gap-6">
                      {groups.map(([group, items]) => {
                        const open = items.filter(choosable).map((a) => a.id)
                        const selectAll = open.every((albumId) => selected.has(albumId))
                          ? t('title.selectNone')
                          : t('title.selectAll')
                        return (
                          <div key={group} className="flex flex-col gap-3">
                            <div className="flex items-center justify-between gap-3">
                              <h4 className="text-sm font-medium text-text-2">
                                {t(`music.groups.${group}`)}
                              </h4>
                              {open.length > 1 && (
                                <Button
                                  size="sm"
                                  variant="ghost"
                                  aria-label={t('music.selectGroup', {
                                    action: selectAll,
                                    group: t(`music.groups.${group}`),
                                  })}
                                  onClick={() => setPicked([...toggleGroup(open, selected)])}
                                >
                                  {selectAll}
                                </Button>
                              )}
                            </div>
                            <ul className="grid grid-cols-2 gap-x-3 gap-y-5 sm:grid-cols-4">
                              {items.map((album) => (
                                <li key={album.id}>
                                  <AlbumTile
                                    album={album}
                                    showListens={order === 'played'}
                                    selected={choosable(album) ? selected.has(album.id) : null}
                                    onSelect={(on) => toggle(album.id, on)}
                                  />
                                </li>
                              ))}
                            </ul>
                          </div>
                        )
                      })}
                    </Glide>
                  )}
                  {/* Only an artist known by MBID: what is noted is looked for there. */}
                  {artist.requestable && !isDeezerId(artist.id) && (
                    <>
                      <MissingAlbums artistId={artist.id} />
                      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
                        <p className="text-sm text-text-2">{t('missing.artistHint')}</p>
                        <MissingAlbumButton artist={{ id: artist.id, name: artist.name }} />
                      </div>
                    </>
                  )}
                  {artist.requestable && !stored && (
                    <SelectionBar
                      quota={anyChoosable && quotaNote}
                      action={
                        selected.size > 0 && (
                          <ActionButton
                            variant="primary"
                            size="sm"
                            busy={create.isPending}
                            doing="requesting"
                            onClick={(event) => {
                              const button = event.currentTarget
                              const bar = button.closest<HTMLElement>('[data-selection-bar]')
                              if (selected.size >= CONFIRM_FROM) {
                                // Safari doesn't focus a clicked button: the dialog gives focus back.
                                button.focus({ preventScroll: true })
                                selectionBar.current = bar
                                setConfirming(true)
                                return
                              }
                              submit(button === document.activeElement ? bar : null)
                            }}
                          >
                            {t('music.requestAlbums', { count: selected.size })}
                          </ActionButton>
                        )
                      }
                    >
                      {selected.size > 0
                        ? t('detail.albums.selected', { count: selected.size })
                        : anyChoosable
                          ? t('detail.albums.selectHint')
                          : artist.albums.some((a) => isDeezerId(a.id))
                            ? t('detail.albums.deezerOnly')
                            : artist.albums.every((a) => a.status === 'available')
                              ? t('detail.albums.allAvailable')
                              : t('detail.albums.allTaken')}
                    </SelectionBar>
                  )}
                </section>
              ),
            },
            {
              value: 'details',
              label: t('detail.tabs.details'),
              content: (
                <div className="flex flex-col gap-6">
                  <FactList
                    rows={[
                      [t('detail.facts.disambiguation'), artist.disambiguation],
                      [t('detail.facts.genres'), artist.genres.join(', ')],
                      [
                        t('detail.facts.releases'),
                        !stored && (
                          <span key="n" className="type-data">
                            {formatNumber(artist.albums.length)}
                          </span>
                        ),
                      ],
                    ]}
                  />
                  {artist.genres.length > 0 && <GenresCredit attributions={artist.attributions} />}
                </div>
              ),
            },
          ]}
        />
      </DetailBody>
      <SimilarArtists id={artist.id} followable={artist.requestable} />
      <ConfirmDialog
        // A refetch may take the last chosen album away: nothing left to confirm.
        open={confirming && selected.size > 0}
        onOpenChange={setConfirming}
        tone="primary"
        title={t('music.confirmMany.title', { count: selected.size })}
        description={t('music.confirmMany.description', { artist: artist.name })}
        confirmLabel={t('music.requestAlbums', { count: selected.size })}
        onConfirm={() => {
          setConfirming(false)
          submit(selectionBar.current)
        }}
      >
        {quotaNote}
      </ConfirmDialog>
    </article>
  )
}

/**
 * "Similar artists" at the end of an artist's page, each to open or follow from the row. It is
 * there only once it has artists: nothing stands below it, so it moves nothing when it comes, and
 * no gap or error shows when there are none.
 */
function SimilarArtists({ id, followable }: { id: string; followable: boolean }) {
  const { t } = useTranslation('member')
  const { open } = useTitleSheet()
  const headingId = useId()
  const bringsId = useId()
  const categories = useDiscoverCategories()
  const types = categories.data?.find((c) => c.category === 'music')?.releaseTypes
  // A new follow requests something at once: said here, once for all the row's buttons.
  const brings = followable && types ? followBrings(types, t, true) : null
  // Only artists known by MBID have any.
  const similar = useSimilarArtists(id, { enabled: !isDeezerId(id) })
  if (!similar.data?.length) return null
  const title = t('music.similarArtists')
  return (
    <section
      aria-labelledby={headingId}
      className="flex flex-col gap-1 px-gutter pb-[max(--spacing(12),var(--safe-bottom)+--spacing(4))]"
    >
      <SectionHeading id={headingId}>{title}</SectionHeading>
      {brings && (
        <p id={bringsId} className="text-sm text-text-3">
          {t('music.similarFollow', { brings })}
        </p>
      )}
      <ArtistLane
        label={title}
        artists={similar.data.map((card) => ({
          id: card.id,
          titleId: card.id,
          title: card.title,
          poster: card.poster,
          state: cardState(card),
        }))}
        onOpen={open}
        action={
          followable
            ? (artist, tabIndex) => (
                <FollowButton
                  compact
                  describedBy={brings ? bringsId : undefined}
                  titleRef={{ kind: 'artist', id: artist.id }}
                  name={artist.title}
                  tabIndex={tabIndex}
                />
              )
            : undefined
        }
      />
    </section>
  )
}

/**
 * "2 albums requested" and those albums, each opening its own page, where its journey is (the
 * request is the artist's, but what was asked for is the album).
 */
function RequestedAlbums({ journeys }: { journeys: UnitJourney[] }) {
  const { t } = useTranslation('member')
  const { open } = useTitleSheet()
  const albums = journeys.flatMap((j) =>
    j.album ? [{ id: j.album, title: j.albumTitle ?? j.album }] : [],
  )
  return (
    <div className="flex flex-col gap-1.5 text-sm">
      <p className="text-text-2">{t('music.albumsRequested', { count: albums.length })}</p>
      <ul className="flex flex-col items-start">
        {albums.map((album) => (
          <li key={album.id} className="max-w-full">
            <button
              type="button"
              onClick={() => open({ kind: 'album', id: album.id })}
              // 44 px tall below 1024 px (touch rule).
              className="flex min-h-8 max-w-full cursor-pointer items-center rounded-control text-left text-text underline decoration-text-3 underline-offset-4 hover:decoration-text max-lg:min-h-11"
            >
              <span className="truncate">{album.title}</span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  )
}

/** Newest first (as the server sends it) or most played (ListenBrainz listens): two toggle chips. */
function OrderChoice({
  value,
  onChange,
}: {
  value: DiscographyOrder
  onChange: (next: DiscographyOrder) => void
}) {
  const { t } = useTranslation('member')
  return (
    // A segmented outline sets the order apart from the "Show all" toggle beside it.
    <div
      role="group"
      aria-label={t('music.order.label')}
      data-marker-row
      className="isolate flex gap-0.5 rounded-full p-0.5 ring-1 ring-line ring-inset"
    >
      {(['newest', 'played'] as const).map((o) => (
        <button
          key={o}
          type="button"
          aria-pressed={o === value}
          onClick={() => onChange(o)}
          className={cn(
            'relative flex h-7 shrink-0 cursor-pointer items-center rounded-full px-3 text-sm font-medium whitespace-nowrap text-text-2 transition-colors duration-(--dur-1) hover:text-text max-lg:h-11 max-lg:px-4',
            o === value ? 'text-text' : 'hover:bg-night-1',
          )}
        >
          {o === value && <Marker />}
          {t(`music.order.${o}`)}
        </button>
      ))}
    </div>
  )
}

/**
 * An album of the discography: opens the album; with `selected` set (it can be requested) a
 * checkbox picks it; the chip shows its state (the journey is in the request card).
 */
function AlbumTile({
  album,
  showListens,
  selected,
  onSelect,
}: {
  album: DiscographyAlbum
  /** Ordered by listens: the count goes beside the year. */
  showListens: boolean
  selected: boolean | null
  onSelect: (on: boolean) => void
}) {
  const { t } = useTranslation('member')
  const { open } = useTitleSheet()
  return (
    // The checkbox sits outside the tile's `group`: its focus must not light up the cover.
    <div className="relative flex flex-col gap-1.5">
      <div className="group flex flex-col gap-1.5">
        <button
          type="button"
          onClick={(event) => {
            event.currentTarget.focus({ preventScroll: true })
            open({ kind: 'album', id: album.id })
          }}
          className="peer flex w-full cursor-pointer flex-col gap-1.5 rounded-card text-left focus-visible:outline-none"
        >
          <span
            className={cn(
              'block rounded-card ring-polaris ring-offset-2 ring-offset-night-1 group-has-[.peer:focus-visible]:ring-2',
              coverLift('peer'),
            )}
          >
            <Cover kind="album" file={album.cover} title={album.title} sizes="160px" />
          </span>
          <span className="line-clamp-2 text-sm leading-snug font-medium text-text">
            {album.title}
          </span>
          {(album.year != null || (showListens && album.listens != null)) && (
            <span className="type-data text-xs text-text-3">
              {[
                album.year,
                showListens && album.listens != null
                  ? t('music.plays', {
                      count: album.listens,
                      plays: formatNumber(album.listens, { notation: 'compact' }),
                    })
                  : null,
              ]
                .filter((part) => part != null)
                .join(' · ')}
            </span>
          )}
        </button>
        {album.status !== 'new' && (
          <span className="self-start">
            <AvailabilityChip
              status={album.status}
              requestedByMe={album.requestedByMe}
              className="text-xs"
            />
          </span>
        )}
      </div>
      {selected !== null && (
        // Outside the tile's button (no control in a button), over the cover's corner.
        // The whole 32 px circle is the target (WCAG 2.5.8), not only the 16 px box.
        <label className="absolute top-1.5 left-1.5 grid size-8 cursor-pointer place-items-center rounded-full bg-night-0/90">
          <Checkbox
            aria-label={t('music.select', { title: album.title })}
            checked={selected}
            onCheckedChange={(on) => onSelect(on === true)}
          />
        </label>
      )}
    </div>
  )
}

/** A label's years active, as the label view words them; null when unknown. */
function useActiveYears() {
  const { t } = useTranslation('member')
  return (label: LabelDetails) => {
    const years = activeYears(label)
    if (!years) return null
    switch (years.key) {
      case 'since':
        return t('music.label.active.since', { from: years.from })
      case 'range':
        return t('music.label.active.range', { from: years.from, to: years.to })
      case 'until':
        return t('music.label.active.until', { to: years.to })
      case 'endedSince':
        return t('music.label.active.endedSince', { from: years.from })
      case 'ended':
        return t('music.label.active.ended')
    }
  }
}

/**
 * A label: its facts and its newest releases, newest first (A7). Labels are never requested: each
 * release opens its own view, where it can be.
 */
export function LabelDetail({ id }: { id: string }) {
  const label = useLabel(id)
  if (!label.data) {
    return <DetailLoad kind="label" error={label.error} onRetry={() => void label.refetch()} />
  }
  return <LabelView label={label.data} />
}

function LabelView({ label }: { label: LabelDetails }) {
  const { t } = useTranslation(['member', 'common'])
  const [tab, setTab] = useState('albums')
  const albumsId = useId()
  const card = useRef<HTMLElement>(null)
  const years = useActiveYears()(label)
  useDetailDocumentTitle(label.name)
  const typeKey = labelTypeKey(label.labelType)
  const type = typeKey ? t(`music.label.types.${typeKey}`) : label.labelType
  const country = label.country ? formatRegion(label.country) : null

  return (
    <article>
      <DetailHeader
        backdrop={null}
        square
        cover={
          <MorphTarget>
            <Monogram name={label.name} square className="w-full text-4xl sm:text-5xl" />
          </MorphTarget>
        }
      >
        <CategoryLine category="music" extra={t('journey.label', { ns: 'common' })} />
        <DetailTitle note={label.disambiguation}>{label.name}</DetailTitle>
        <Facts>
          {country && <span>{country}</span>}
          {type && <span>{type}</span>}
          {years && <span>{years}</span>}
          <span>{t('music.label.albumsCount', { count: label.albums.length })}</span>
        </Facts>
      </DetailHeader>

      <DetailBody
        aside={
          // Labels are never requested, only followed.
          <RequestCard
            cardRef={card}
            state={null}
            note={t('music.label.notRequestable')}
            heading={t('follows.follow')}
            journeyTitle={label.name}
            journeys={[]}
          >
            {label.followable && (
              <FollowSwitch titleRef={{ kind: 'label', id: label.id }} title={label.name} />
            )}
          </RequestCard>
        }
      >
        <DetailTabs
          value={tab}
          onValueChange={setTab}
          tabs={[
            {
              value: 'albums',
              label: t('detail.tabs.releases'),
              content: (
                <section aria-labelledby={albumsId} className="flex flex-col gap-6">
                  <div className="flex flex-col gap-1.5">
                    <SectionHeading id={albumsId}>{t('music.label.albums')}</SectionHeading>
                    <p className="max-w-prose text-sm text-text-3">{t('music.label.scope')}</p>
                  </div>
                  {label.albums.length === 0 ? (
                    <p className="rounded-card border border-dashed border-line px-4 py-8 text-center text-text-3">
                      {t('music.label.noAlbums')}
                    </p>
                  ) : (
                    <ul className="grid grid-cols-2 gap-x-3 gap-y-5 sm:grid-cols-4">
                      {label.albums.map((album) => (
                        <li key={album.id}>
                          <LabelAlbumTile album={album} />
                        </li>
                      ))}
                    </ul>
                  )}
                </section>
              ),
            },
            {
              value: 'details',
              label: t('detail.tabs.details'),
              content: (
                <FactList
                  rows={[
                    [t('detail.facts.disambiguation'), label.disambiguation],
                    [t('detail.facts.type'), type],
                    [t('detail.facts.country'), country],
                    [t('detail.facts.active'), years],
                  ]}
                />
              ),
            },
          ]}
        />
      </DetailBody>
    </article>
  )
}

/** A release on a label's page: opens its view; the artist under the title, the chip its state. */
function LabelAlbumTile({ album }: { album: LabelAlbum }) {
  const { open } = useTitleSheet()
  return (
    <div className="group flex flex-col gap-1.5">
      <button
        type="button"
        onClick={(event) => {
          event.currentTarget.focus({ preventScroll: true })
          open({ kind: 'album', id: album.id })
        }}
        className="peer flex w-full cursor-pointer flex-col gap-1.5 rounded-card text-left focus-visible:outline-none"
      >
        <span
          className={cn(
            'block rounded-card ring-polaris ring-offset-2 ring-offset-night-1 group-has-[.peer:focus-visible]:ring-2',
            coverLift('peer'),
          )}
        >
          <Cover kind="album" file={album.cover} title={album.title} sizes="160px" />
        </span>
        <span className="line-clamp-2 text-sm leading-snug font-medium text-text">
          {album.title}
        </span>
        {album.artist && (
          <span className="truncate text-xs text-text-2" title={album.artist}>
            {album.artist}
          </span>
        )}
        {album.year != null && <span className="type-data text-xs text-text-3">{album.year}</span>}
      </button>
      {album.status !== 'new' && (
        <span className="self-start">
          <AvailabilityChip
            status={album.status}
            requestedByMe={album.requestedByMe}
            className="text-xs"
          />
        </span>
      )}
    </div>
  )
}
