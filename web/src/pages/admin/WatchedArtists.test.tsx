import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { toast } from 'sonner'
import { useState } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { LeavingLidarrState } from '@/api/leavingLidarr'
import type { WatchedArtist, WatchedArtists as Watched } from '@/api/watchedArtists'
import { fail, ok, renderWithProviders } from '@/test/render'

import { WatchedArtists } from './WatchedArtists'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn(), PUT: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))
vi.mock('sonner', () => ({ toast: { error: vi.fn() } }))

const LIST = '/api/v1/services/{id}/watched-artists'
const at = '2026-12-01T10:00:00Z'

const artist = (name: string, over: Partial<WatchedArtist> = {}): WatchedArtist => ({
  name,
  mbid: `id-${name}`,
  followers: 0,
  obstacle: null,
  ...over,
})
const ADA = artist('Ada')
const BO = artist('Bo')
const CY = artist('Cy', { followers: 2 })
const UNTAGGED = artist('Untagged', { mbid: null, obstacle: 'noMusicbrainzId' })
const VARIOUS = artist('Various Artists', { obstacle: 'variousArtists' })
const READ: Watched = {
  artists: [ADA, BO, CY, UNTAGGED, VARIOUS],
  fetchedAt: at,
  attemptedAt: at,
}
const UNREAD: Watched = { artists: [] }

const member = (id: number, displayName: string, music: object = {}, over: object = {}) => ({
  id,
  username: displayName.toLowerCase(),
  displayName,
  status: 'active',
  entitlements: [{ category: 'music', enabled: true, requestMode: 'approval', ...music }],
  ...over,
})
const MEMBERS = [
  member(1, 'Anna'),
  member(2, 'Lena', { requestMode: 'auto' }),
  member(3, 'Ben', { enabled: false }),
  member(4, 'Zoe', {}, { status: 'suspended' }),
]

const lidarr = (
  id: number,
  name: string,
  over: object = {},
): LeavingLidarrState['lidarr'][number] => ({
  id,
  name,
  open: [],
  artists: { fetchedAt: at, total: 5, followed: 1, left: 2, unfollowable: 2, ...over },
})

/** What the server knows of each Lidarr; a test changes it as the server would. */
let lists: Record<number, Watched>
let members: object[]
let run: () => object | Promise<object>

beforeEach(() => {
  lists = { 5: structuredClone(READ) }
  members = MEMBERS
  run = () => ({ id: 1, state: 'succeeded' })
  api.GET.mockReset().mockImplementation(
    async (path: string, options?: { params: { path: { id: number } } }) => {
      if (path === LIST) return ok(structuredClone(lists[options!.params.path.id]))
      if (path === '/api/v1/members') return ok(members)
      if (path === '/api/v1/runs') return ok({ runs: [await run()] })
      return ok([])
    },
  )
  api.POST.mockReset().mockResolvedValue(ok({ jobId: 7 }, 202))
  api.PUT.mockReset()
})

/** Opened by a button elsewhere (`LeavingLidarr`). */
function Opener({ all }: { all: ReturnType<typeof lidarr>[] }) {
  const [open, setOpen] = useState(false)
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Choose artists
      </button>
      <WatchedArtists
        lidarr={all}
        open={open}
        onOpenChange={setOpen}
        onCloseAutoFocus={() => undefined}
      />
    </>
  )
}

const open = async (all = [lidarr(5, 'Lidarr')]) => {
  const view = renderWithProviders(<Opener all={all} />)
  fireEvent.click(screen.getByRole('button', { name: 'Choose artists' }))
  await screen.findByRole('dialog', { name: 'Take over the artists' })
  return view
}
const press = (name: string | RegExp) => fireEvent.click(screen.getByRole('button', { name }))
const box = (name: string) => screen.getByRole('checkbox', { name })
const rows = () =>
  within(screen.getByRole('list', { name: 'Artists' }))
    .getAllByRole('checkbox')
    .map((c) => document.getElementById(c.getAttribute('aria-labelledby')!)?.textContent)
const asked = (path: string) => api.GET.mock.calls.filter(([p]) => p === path).length

describe('Taking over the artists of Lidarr', () => {
  it('offers to read them when nobody has yet, and shows them after', async () => {
    lists[5] = UNREAD
    let finish = (_: object) => {}
    run = () => new Promise((resolve) => (finish = resolve))
    await open()
    expect(await screen.findByText(/^Starr hasn't read yet/)).toBeTruthy()
    expect(screen.queryByRole('searchbox')).toBeNull()
    expect(screen.queryByRole('button', { name: 'Leave the rest' })).toBeNull()

    press('Read from Lidarr')
    expect(await screen.findByText('Starr is reading the artists from Lidarr.')).toBeTruthy()
    expect(api.POST).toHaveBeenCalledWith(`${LIST}/refresh`, { params: { path: { id: 5 } } })
    await waitFor(() => expect(asked('/api/v1/runs')).toBe(1))
    lists[5] = structuredClone(READ)
    await act(async () => finish({ id: 1, state: 'succeeded' }))
    expect(await screen.findByRole('checkbox', { name: 'Ada' })).toBeTruthy()
    expect(screen.queryByText('Starr is reading the artists from Lidarr.')).toBeNull()
    expect(asked('/api/v1/admin/leaving-lidarr')).toBe(0) // Nobody watches it here.
  })

  it('says why reading failed, and lets an admin go on without the list', async () => {
    lists[5] = UNREAD
    await open()
    await screen.findByText(/^Starr hasn't read yet/)
    lists[5] = { artists: [], error: 'transient', attemptedAt: at }
    press('Read from Lidarr')
    const alert = await screen.findByRole('alert')
    expect(alert.textContent).toMatch(/^Reading from Lidarr didn't work\. Starr could not reach/)
    press('Do without the list')
    const ask = within(await screen.findByRole('alertdialog'))
    expect(ask.getByText(/^Starr doesn't know the artists/)).toBeTruthy()
  })

  it('keeps the older list when reading again fails', async () => {
    lists[5] = { ...READ, error: 'transient' }
    await open()
    expect(await screen.findByRole('checkbox', { name: 'Ada' })).toBeTruthy()
    expect(screen.getByRole('alert').textContent).toMatch(/The list is older/)
  })

  it('says so when reading could not even start', async () => {
    api.POST.mockResolvedValue(fail('services.not_found', 404))
    await open()
    await screen.findByRole('checkbox', { name: 'Ada' })
    press('Read again')
    expect((await screen.findByRole('alert')).textContent).toMatch(/This service no longer exists/)
  })

  it('shows those nobody follows, on request all, and why some are out', async () => {
    await open()
    await screen.findByRole('checkbox', { name: 'Ada' })
    expect(rows()).toEqual(['Ada', 'Bo', 'Untagged', 'Various Artists'])
    expect(box('Untagged').hasAttribute('disabled')).toBe(true)
    expect(screen.getByText('No MusicBrainz ID')).toBeTruthy()
    expect(screen.getByText('Stands for compilations')).toBeTruthy()
    expect(screen.getByText(/^2 artists can't be followed/)).toBeTruthy()

    fireEvent.click(screen.getByRole('radio', { name: 'All' }))
    expect(rows()).toEqual(['Ada', 'Bo', 'Cy', 'Untagged', 'Various Artists'])
    expect(screen.getByText('2 members follow')).toBeTruthy()

    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'c' } })
    expect(rows()).toEqual(['Cy'])
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'nobody' } })
    expect(screen.getByText('No artist matches “nobody”.')).toBeTruthy()
  })

  it('selects all shown and keeps the choice while searching', async () => {
    await open()
    await screen.findByRole('checkbox', { name: 'Ada' })
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'bo' } })
    fireEvent.click(box('Select all (1)'))
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: '' } })
    expect(box('Bo').getAttribute('aria-checked')).toBe('true')
    expect(box('Ada').getAttribute('aria-checked')).toBe('false')
    expect(box('Select all (2)').getAttribute('aria-checked')).toBe('mixed')
    fireEvent.click(box('Select all (2)'))
    expect(screen.getByRole('button', { name: 'Follow 2 artists' })).toBeTruthy()
    fireEvent.click(box('Select all (2)'))
    expect(screen.getByText('0 selected')).toBeTruthy()
  })

  it('does not count what the chosen view hides', async () => {
    await open()
    await screen.findByRole('checkbox', { name: 'Ada' })
    fireEvent.click(screen.getByRole('radio', { name: 'All' }))
    fireEvent.click(box('Cy'))
    fireEvent.click(box('Ada'))
    expect(screen.getByText('2 selected')).toBeTruthy()
    fireEvent.click(screen.getByRole('radio', { name: 'Nobody follows' }))
    expect(screen.getByText('1 selected')).toBeTruthy()
  })

  it('follows for a member and names those that failed', async () => {
    await open()
    await screen.findByRole('checkbox', { name: 'Ada' })
    fireEvent.click(box('Select all (2)'))
    press('Follow 2 artists')
    const ask = within(await screen.findByRole('alertdialog', { name: /^Who should follow 2/ }))
    const who = await ask.findByRole('combobox', { name: 'Member' })
    // Only active members who may request music.
    await waitFor(() =>
      expect(
        within(who)
          .getAllByRole('option')
          .map((o) => o.textContent),
      ).toEqual(['Choose a member', 'Anna', 'Lena']),
    )
    const confirm = ask.getByRole('button', { name: 'Follow' })
    expect(confirm.hasAttribute('disabled')).toBe(true)
    fireEvent.change(who, { target: { value: '2' } })
    expect(ask.getByText(/in the name of Lena.*nothing older/)).toBeTruthy()
    expect(ask.getByText(/approved automatically/)).toBeTruthy()
    fireEvent.change(who, { target: { value: '1' } })
    expect(ask.getByText(/wait for approval/)).toBeTruthy()

    api.POST.mockResolvedValue(
      ok({
        results: [
          { mbid: ADA.mbid, outcome: 'followed' },
          { mbid: BO.mbid, outcome: 'notPossible', obstacle: 'notStored' },
        ],
      }),
    )
    lists[5]!.artists[0]!.followers = 1
    fireEvent.click(confirm)
    const result = await screen.findByText('Anna now follows 1 artist.')
    expect(api.POST).toHaveBeenLastCalledWith(`${LIST}/follows`, {
      params: { path: { id: 5 } },
      body: { memberId: 1, mbids: [ADA.mbid, BO.mbid] },
    })
    const box_ = result.closest('section')!
    expect(box_.textContent).toMatch(/1 artist couldn't be followed/)
    expect(box_.textContent).toMatch(/Bo.*Couldn't be saved/)
    // Bo stays chosen, to try again; Ada is dealt with.
    await waitFor(() => expect(screen.queryByRole('checkbox', { name: 'Ada' })).toBeNull())
    expect(box('Bo').getAttribute('aria-checked')).toBe('true')
  })

  it('keeps the question open when nobody could be followed at all', async () => {
    await open()
    await screen.findByRole('checkbox', { name: 'Ada' })
    fireEvent.click(box('Ada'))
    press('Follow 1 artist')
    const ask = within(await screen.findByRole('alertdialog'))
    fireEvent.change(await ask.findByRole('combobox'), { target: { value: '1' } })
    api.POST.mockResolvedValue(fail('requests.not_entitled', 422))
    fireEvent.click(ask.getByRole('button', { name: 'Follow' }))
    expect((await ask.findByRole('alert')).textContent).toBe('This member may not request music.')
  })

  it('stays open and keeps its question until the follow is done', async () => {
    await open()
    await screen.findByRole('checkbox', { name: 'Ada' })
    fireEvent.click(box('Ada'))
    press('Follow 1 artist')
    const ask = within(await screen.findByRole('alertdialog'))
    fireEvent.change(await ask.findByRole('combobox'), { target: { value: '1' } })
    let answer = (_: object) => {}
    api.POST.mockReturnValue(new Promise((resolve) => (answer = resolve)))
    fireEvent.click(ask.getByRole('button', { name: 'Follow' }))
    await waitFor(() => expect(api.POST).toHaveBeenCalled())
    await waitFor(() =>
      expect(ask.getByRole('button', { name: 'Cancel' }).hasAttribute('disabled')).toBe(true),
    )
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    // The new list is there before the rest is done.
    lists[5]!.artists[0]!.followers = 1
    const titles = new Set<string | null>()
    const watch = new MutationObserver(() =>
      titles.add(document.querySelector('[role=alertdialog] h2')?.textContent ?? null),
    )
    watch.observe(document.body, { childList: true, subtree: true, characterData: true })
    await act(async () => answer(ok({ results: [{ mbid: ADA.mbid, outcome: 'followed' }] })))
    expect(await screen.findByText('Anna now follows 1 artist.')).toBeTruthy()
    watch.disconnect()
    titles.delete(null)
    expect([...titles].filter((x) => x !== 'Who should follow 1 artist?')).toEqual([])

    // Leaving the rest makes that old news.
    const settled = { ...lists[5]!, settledAt: at, settledBy: 'admin' }
    api.PUT.mockImplementation(async () => ok((lists[5] = settled)))
    press('Leave the rest')
    fireEvent.click(await screen.findByRole('button', { name: 'Leave them' }))
    expect(await screen.findByText(/left on purpose/)).toBeTruthy()
    expect(screen.queryByText('Anna now follows 1 artist.')).toBeNull()
  })

  it('goes on reading when one look at the job fails', async () => {
    lists[5] = UNREAD
    let looks = 0
    run = () => {
      looks += 1
      if (looks === 1) throw new TypeError('network')
      lists[5] = READ
      return { id: 1, state: 'succeeded' }
    }
    await open()
    await screen.findByText(/^Starr hasn't read yet/)
    press('Read from Lidarr')
    expect(await screen.findByRole('checkbox', { name: 'Ada' }, { timeout: 3000 })).toBeTruthy()
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('says when leaving the rest did not work', async () => {
    await open()
    await screen.findByRole('checkbox', { name: 'Ada' })
    api.PUT.mockResolvedValue(fail('services.not_found', 404))
    press('Leave the rest')
    fireEvent.click(await screen.findByRole('button', { name: 'Leave them' }))
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith('This service no longer exists.'))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(screen.getByRole('button', { name: 'Leave the rest' })).toBeTruthy()
  })

  it('does not say all are followed when some cannot be', async () => {
    lists[5] = { ...READ, artists: [CY, UNTAGGED] }
    await open()
    expect(
      await screen.findByText('Somebody follows every artist that can be followed.'),
    ).toBeTruthy()
  })

  it('says when no member may request music', async () => {
    members = [MEMBERS[2]!, MEMBERS[3]!]
    await open()
    await screen.findByRole('checkbox', { name: 'Ada' })
    fireEvent.click(box('Ada'))
    press('Follow 1 artist')
    const ask = within(await screen.findByRole('alertdialog'))
    expect(await ask.findByText(/^No active member may request music/)).toBeTruthy()
    expect(ask.queryByRole('combobox')).toBeNull()
  })

  it('leaves the rest on purpose and takes that back', async () => {
    await open()
    await screen.findByRole('checkbox', { name: 'Ada' })
    press('Leave the rest')
    const ask = within(await screen.findByRole('alertdialog'))
    expect(ask.getByText(/^2 artists are followed by nobody.*won't come any more/)).toBeTruthy()
    const settled = { ...READ, settledAt: at, settledBy: 'admin' }
    api.PUT.mockImplementation(async (_, { body }) => {
      lists[5] = body.settled ? settled : READ
      return ok(lists[5])
    })
    fireEvent.click(ask.getByRole('button', { name: 'Leave them' }))
    expect(await screen.findByText(/left on purpose/)).toBeTruthy()
    expect(api.PUT).toHaveBeenLastCalledWith(`${LIST}/settled`, {
      params: { path: { id: 5 } },
      body: { settled: true },
    })
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(screen.queryByRole('button', { name: 'Leave the rest' })).toBeNull()

    press('Take back')
    expect(await screen.findByRole('button', { name: 'Leave the rest' })).toBeTruthy()
    expect(document.activeElement?.textContent).toBe('Take over the artists')
    expect(api.PUT).toHaveBeenLastCalledWith(`${LIST}/settled`, {
      params: { path: { id: 5 } },
      body: { settled: false },
    })
  })

  it('has nothing to leave once somebody follows everyone', async () => {
    lists[5] = { ...READ, artists: [CY] }
    await open()
    expect(await screen.findByText('Somebody follows every one of them.')).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Leave the rest' })).toBeNull()
  })

  it('starts with the Lidarr that is still open and can change to the other', async () => {
    lists = { 5: { ...READ, artists: [CY] }, 6: READ }
    await open([lidarr(5, 'Lidarr', { left: 0 }), lidarr(6, 'Lidarr lossless')])
    expect(await screen.findByRole('checkbox', { name: 'Ada' })).toBeTruthy()
    expect(
      screen.getByRole('radio', { name: 'Lidarr lossless' }).getAttribute('aria-checked'),
    ).toBe('true')
    fireEvent.click(screen.getByRole('radio', { name: 'Lidarr' }))
    expect(await screen.findByText('Somebody follows every one of them.')).toBeTruthy()
  })
})
