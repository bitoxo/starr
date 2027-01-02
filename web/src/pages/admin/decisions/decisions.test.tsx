import { useQuery } from '@tanstack/react-query'
import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { useState } from 'react'
import { beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest'

import {
  type AdminRequestItem,
  REQUESTS,
  type RequestEvent,
  type WishlistAlbum,
} from '@/api/requests'
import type {
  AlbumCorrection,
  AlbumQuestion,
  SorterDecision,
  SorterDecisionKind,
  SorterDelivery,
} from '@/api/sorting'
import i18n from '@/i18n'
import { albumStory, outcome } from '@/lib/albumStory'
import { loadLanguage } from '@/lib/language'
import { fail, NO_JOURNEY, ok, renderWithProviders } from '@/test/render'
import { correction, day, decision, delivery, detail, EDITION, question } from '@/test/sorting'

import { AlbumDecisions } from './AlbumDecisions'
import { RequestHistory } from './RequestHistory'
import { AlbumReasons } from './WhatHappened'

const api = vi.hoisted(() => ({ POST: vi.fn(), GET: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))
const toast = vi.hoisted(() => Object.assign(vi.fn(), { error: vi.fn() }))
vi.mock('sonner', () => ({ toast }))

const SORTER = { id: 3, name: 'Sorter', role: 'sorter', state: 'connected' }
let sorter: unknown[] = [SORTER]
let editions: unknown[] = []

beforeEach(() => {
  sorter = [SORTER]
  editions = []
  api.POST.mockReset()
  api.DELETE.mockReset()
  toast.mockReset()
  toast.error.mockReset()
  api.GET.mockReset()
  api.GET.mockImplementation((path: string) => {
    if (path === '/api/v1/admin/acquisition-services') return Promise.resolve(ok(sorter))
    if (path === '/api/v1/categories') {
      return Promise.resolve(ok([{ category: 'music', consumers: [{ serviceName: 'Server A' }] }]))
    }
    if (path === '/api/v1/admin/acquisitions/{id}/editions') {
      return Promise.resolve(ok(editions.length > 1 ? editions.shift() : editions[0]))
    }
    return Promise.resolve(ok([]))
  })
})

interface Given {
  deliveries?: SorterDelivery[]
  corrections?: AlbumCorrection[]
  files?: Parameters<typeof detail>[2]
  item?: Partial<AdminRequestItem>
  listed?: Partial<WishlistAlbum>
  asked?: AlbumQuestion
}

const FILES = [{ acquisitionId: 5, run: 'r1' }]

function ui({ deliveries = [], corrections = [], files = FILES, item, listed, asked }: Given) {
  const album =
    listed && ({ id: 5, title: 'Night Bus', requests: [{}], ...listed } as WishlistAlbum)
  const report = album?.report
  const story = albumStory(detail(deliveries, corrections, files, report, asked), 5)
  return (
    <>
      <AlbumDecisions
        acquisitionId={5}
        album={{ id: 'rg-1', title: 'Night Bus' }}
        item={{
          id: 1,
          decision: 'approved',
          state: 'available',
          journey: NO_JOURNEY,
          ...item,
        }}
        listed={album}
        report={report ?? undefined}
        question={asked}
        story={story}
      />
      <AlbumReasons story={story} report={report ?? undefined} />
    </>
  )
}

const show = (given: Given) => renderWithProviders(ui(given))

const decided = (kind: SorterDecisionKind, patch: Partial<SorterDecision> = {}) => [
  delivery(1, day(1), { decisions: [decision(kind, day(1, 13), patch)] }),
]
const SEVERAL = decided('several_editions', {
  others: [{ ...EDITION, id: 'e-2018', date: '2018' }],
})
/** Opens "Change something" and chooses; the change may come only once the services are known. */
const change = async (name: string | RegExp) => {
  fireEvent.click(await screen.findByRole('button', { name: 'Change something' }))
  fireEvent.click(await screen.findByRole('button', { name }))
}
/** What can be changed, by name; nothing if there is no such part. */
const changes = () => {
  const button = screen.queryByRole('button', { name: 'Change something' })
  if (!button) return []
  if (button.getAttribute('aria-expanded') === 'false') fireEvent.click(button)
  const part = button.closest('section') as HTMLElement
  return within(part)
    .getAllByRole('button')
    .slice(1)
    .map((b) => b.getAttribute('aria-label'))
}

const PUT_BACK = 'Put back the files from before'

const KINDS: SorterDecisionKind[] = [
  'several_editions',
  'edition_chosen',
  'files_left',
  'same_track',
  'lengths_believed',
  'by_number',
  'replaced_old',
  'kept_old',
  'other_length',
  'other_names',
  'too_little',
  'not_all_fit',
  'wrong_album',
  'damaged',
  'no_audio',
  'rejected_before',
  'not_better',
  'admin_chose',
  'admin_replaced',
  'admin_kept_old',
]
const REASONS = [
  'incomplete',
  'other_tracks',
  'worse',
  'no_better',
  'unsure',
  'members_lose',
  'not_allowed',
  'something_new',
]

async function language(lng: string) {
  onTestFinished(async () => {
    await i18n.changeLanguage('en')
  })
  await i18n.changeLanguage(lng)
}

/** The sentence about the decision, below the one about the state. */
const said = (page: HTMLElement) => page.querySelector('.max-w-prose > p')?.textContent ?? ''

describe('the sentence', () => {
  it.each(['en', 'de'])(
    'exists for every decision and reason, without a code (%s)',
    async (lng) => {
      await language(lng)
      const sentences = new Set<string>()
      const all = [
        ...KINDS.filter((k) => k !== 'kept_old').map((kind) => ({ kind, reason: undefined })),
        ...REASONS.map((reason) => ({ kind: 'kept_old' as const, reason })),
      ]
      for (const { kind, reason } of all) {
        const names = { count: 2, first: ['a.flac', 'b.flac'] }
        const view = show({
          deliveries: decided(kind, { reason, left: names, damaged: names, old: names }),
        })
        const text = said(view.container)
        expect(text).toMatch(/\.$/)
        expect(text).not.toMatch(/_|\{\{|decisions\.|undefined|null/)
        sentences.add(text)
        view.unmount()
      }
      expect(sentences.size).toBe(all.length)
      expect(KINDS.every((k) => outcome(k))).toBe(true)
    },
  )

  it('names the edition taken', () => {
    show({ deliveries: SEVERAL })
    expect(
      screen.getByText('Several editions fit. Starr took the likeliest: 2017, 12 tracks.'),
    ).toBeTruthy()
  })

  it('says who chose an edition or let old files go, also where no name was kept', () => {
    const sentence = (kind: SorterDecisionKind, patch: Partial<SorterDecision>) => {
      const view = show({ deliveries: decided(kind, patch) })
      const text = said(view.container)
      view.unmount()
      return text
    }
    expect(sentence('admin_chose', { by: 'mira' })).toBe('mira chose the edition: 2017, 12 tracks.')
    expect(sentence('admin_chose', { edition: { ...EDITION, date: null } })).toBe(
      'An admin chose the edition: 12 tracks.',
    )
    const old = (count: number) => ({ by: 'mira', old: { count, first: [] } })
    expect(sentence('admin_replaced', old(9))).toBe('mira allowed 9 old files to be replaced.')
    expect(sentence('admin_replaced', old(1))).toBe('mira allowed one old file to be replaced.')
    expect(sentence('admin_kept_old', old(9))).toBe(
      'mira kept the 9 old files. The new ones are not needed.',
    )
    expect(sentence('admin_kept_old', old(1))).toBe(
      'mira kept the old file. The new ones are not needed.',
    )
  })

  it('says of a delivery that went back what became of it, until new files are at work', () => {
    const sentBack = [correction('wrong', day(3), { delivery: 1 })]
    const item = { state: 'in_progress' } as const
    const view = show({ corrections: sentBack, item, listed: {} })
    expect(
      screen.getByText('mira sent the delivered files back. The album is wanted again.'),
    ).toBeTruthy()
    view.unmount()
    const report = { status: 'sorting', at: day(4) } as const
    const working = show({ corrections: sentBack, item, listed: { report } })
    expect(screen.getByText('mira sent the delivered files back.')).toBeTruthy()
    expect(screen.queryByText(/wanted again/)).toBeNull()
    working.unmount()
    // Said of files in the folder that Starr does not know, none moves.
    show({ corrections: [correction('wrong', day(3))], item, listed: {} })
    expect(
      screen.getByText(
        'mira said: this is another album. The album is wanted again. No file was moved.',
      ),
    ).toBeTruthy()
  })

  it('leads to the question about an album on the music server instead of to its tags', () => {
    const listed = { notRecognised: true, deliveredAt: day(1), scannedAt: day(2), released: true }
    const item = { state: 'in_progress' } as const
    const view = show({ item: { ...item, needs: 'check_server' }, listed })
    expect(screen.getByText('Needs you')).toBeTruthy()
    expect(screen.getByText(/check the MusicBrainz tags/)).toBeTruthy()
    view.unmount()
    // A service has it again: what became of the files before is no matter now.
    const again = show({ item: { ...item, needs: null }, listed })
    expect(screen.queryByText('Needs you')).toBeNull()
    expect(screen.queryByText(/check the MusicBrainz tags/)).toBeNull()
    again.unmount()
    const asked = show({ item, listed: { ...listed, matchAsked: 'suggested' } })
    expect(screen.getByText(/Is it this one\?/)).toBeTruthy()
    expect(screen.queryByText(/check the MusicBrainz tags/)).toBeNull()
    expect(screen.getByRole('link', { name: 'Answer in the Inbox' }).getAttribute('href')).toBe(
      '/admin/inbox?open=albums-matched',
    )
    asked.unmount()
    // An ended request does not ask what others wait for.
    const ended = show({ item: { state: 'cancelled' }, listed: { matchAsked: 'suggested' } })
    expect(screen.queryByText(/Is it this one\?/)).toBeNull()
    ended.unmount()
    const matched = { automatic: true, title: 'night bus', service: 'Server A' }
    show({ listed: { matched, released: true, matchAsked: 'vanished' } })
    expect(screen.getByText(/Is it still there\?/)).toBeTruthy()
    expect(screen.queryByText(/Recognised as/)).toBeNull()
  })

  it('says where files lie that old ones did not go for', () => {
    show({ deliveries: decided('kept_old', { reason: 'worse' }) })
    expect(
      screen.getByText(
        'Starr kept your old files: the new ones are of lower quality. The new ones went to .starr-returned in the incoming folder for 30 days.',
      ),
    ).toBeTruthy()
  })

  it('begins with a capital letter without the name of the service', () => {
    show({
      deliveries: [
        delivery(1, day(1), { service: null, decisions: [decision('wrong_album', day(1))] }),
      ],
    })
    expect(screen.getByText('A service brought another album. Starr sent it back.')).toBeTruthy()
  })

  it('is not there for a usual album, nor are reasons', () => {
    show({ deliveries: [delivery(1, day(1))] })
    expect(screen.queryByRole('heading', { name: 'Why?' })).toBeNull()
  })

  it('says what is still to be done, and that a paused sorter does nothing', async () => {
    sorter = [{ ...SORTER, state: 'paused' }]
    show({ deliveries: SEVERAL, corrections: [correction('wrong', day(3), { state: 'open' })] })
    expect(screen.getByText(/go to the bin once the sorter is done/)).toBeTruthy()
    expect(await screen.findByText(/The sorter is paused/)).toBeTruthy()
    expect(changes()).toEqual([])
  })

  it.each(['changed', 'gone', 'name_taken', 'own_files', 'not_all_fit', 'something_new'])(
    'says why a word could not be carried out: %s',
    (code) => {
      show({
        deliveries: SEVERAL,
        corrections: [correction('wrong', day(3), { state: 'refused', code })],
      })
      const text = screen.getByText(/That didn't work/).textContent ?? ''
      expect(text).toContain('No file was moved.')
      expect(text).not.toContain('_')
    },
  )

  it('shows the words of the sorter only as technical details', async () => {
    show({
      item: { state: 'approved' },
      listed: {
        report: { status: 'unclear', code: 'too_little', message: 'raw words', at: day(2) },
      },
    })
    expect(screen.getByText("The files don't say which tracks they are.")).toBeTruthy()
    expect(screen.getByText('raw words').closest('details')?.hasAttribute('open')).toBe(false)
  })
})

describe('the reasons', () => {
  it('name service, editions, lengths, doubles and files', () => {
    show({
      deliveries: decided('several_editions', {
        others: [{ id: 'e-2018', date: '2018-01-01', tracks: 14, fit: 12 }],
        allKnown: false,
        left: { count: 22, first: ['Interview.flac'] },
        lengths: [
          {
            file: 'a.flac',
            track: 'One',
            recording: 'r',
            lengthMs: 30_000,
            trackMs: 180_000,
            whole: false,
          },
        ],
        doubles: [{ taken: 'b.flac', left: { count: 1, first: ['b.mp3'] } }],
      }),
    })
    expect(screen.getByText(/From Service A/)).toBeTruthy()
    expect(
      screen.getByRole('link', { name: /^2018, 14 tracks at MusicBrainz/ })?.getAttribute('href'),
    ).toBe('https://musicbrainz.org/release/e-2018')
    expect(screen.getByText(/didn't name all editions/)).toBeTruthy()
    expect(screen.getByText('Interview.flac and 21 more')).toBeTruthy()
    expect(
      screen.getByText(/One: file 30\ss, MusicBrainz 3\smin · The file may be cut off/),
    ).toBeTruthy()
    expect(screen.getByText('Taken: b.flac. Not taken: b.mp3')).toBeTruthy()
    expect(screen.getByText('01 - One.flac')).toBeTruthy()
  })
})

describe('no finished folder', () => {
  const given = (retry: boolean): Given => ({
    item: { state: 'in_progress', needs: 'check_folder' },
    listed: {
      report: { status: 'rejected', code: 'no_files', service: 'Sorter', at: day(2) } as never,
    },
    asked: question({ code: 'no_files', answer: null, retry }),
  })

  it('offers what the Inbox does: another try, and the way to the sorter', async () => {
    api.POST.mockResolvedValue(ok({ albums: 1 }))
    show(given(true))
    const again = screen.getByRole('button', { name: 'Sort Night Bus again' })
    expect(screen.getByRole('link', { name: 'Go to the sorter' }).getAttribute('href')).toMatch(
      /^\/admin\/media\/services#/,
    )
    expect(screen.queryByRole('button', { name: /^Get it again/ })).toBeNull()
    fireEvent.click(again)
    await waitFor(() => expect(toast).toHaveBeenCalledWith(expect.stringMatching(/Night Bus/)))
    expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/sorting/retry', {
      body: { acquisitionId: 5 },
    })
  })

  it('leaves the gold to the album on the server that may be it', () => {
    const { listed, ...rest } = given(true)
    show({ ...rest, listed: { ...listed, matchAsked: 'suggested' } as never })
    const again = screen.getByRole('button', { name: 'Sort Night Bus again' })
    expect(again.className).not.toContain('bg-polaris')
  })

  it('offers no other try once the sorter is at it', () => {
    show(given(false))
    expect(screen.queryByRole('button', { name: 'Sort Night Bus again' })).toBeNull()
  })
})

describe('an album of which some tracks are there', () => {
  const partly = (tracks?: { have: number; total: number }): Given => ({
    item: {
      state: 'partially_available',
      journey: {
        wishlist: true,
        library: 'Server A',
        steps: [{ step: 'ready', status: 'current', tracks }],
      } as never,
    },
  })
  it.each([
    [{ have: 9, total: 10 }, '9 of 10 tracks are in Server A.'],
    [{ have: 1, total: 10 }, '1 of 10 tracks is in Server A.'],
    [undefined, 'Some tracks are in Server A.'],
  ])('says how many, where that is known (%o)', (tracks, sentence) => {
    show({ ...partly(tracks), item: { ...partly(tracks).item, album: { title: 'x' } as never } })
    expect(screen.getByText(sentence)).toBeTruthy()
  })
})

describe('"Change something"', () => {
  it('is closed, and says what comes of each change before anything happens', async () => {
    show({ deliveries: SEVERAL })
    const button = await screen.findByRole('button', { name: 'Change something' })
    expect(button.getAttribute('aria-expanded')).toBe('false')
    expect(screen.queryByRole('button', { name: 'Wrong album' })).toBeNull()
    expect(changes()).toEqual(['Wrong album', 'Wrong edition', 'Poor quality'])
    const then = (name: string) => {
      const id = screen.getByRole('button', { name }).getAttribute('aria-describedby') as string
      return document.getElementById(id)?.textContent
    }
    expect(then('Wrong album')).toBe('The files go to the bin, and your services look again.')
    expect(then('Poor quality')).toMatch(/The ones you have stay until then/)
  })

  it('says what happens before, and sends the state of the files', async () => {
    api.POST.mockResolvedValue(ok({}))
    show({ deliveries: SEVERAL })
    await change('Wrong album')
    const dialog = screen.getByRole('dialog', { name: 'Wrong album: “Night Bus”' })
    expect(within(dialog).getByText(/For 29 days you can put them back/)).toBeTruthy()
    expect(await within(dialog).findByText(/This can be lost.*on Server A/)).toBeTruthy()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Get it again' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/acquisitions/{id}/wrong-album', {
      params: { path: { id: 5 } },
      body: { reason: 'wrong', run: 'r1' },
    })
    expect(toast).toHaveBeenCalledWith('“Night Bus” is wanted again.')
  })

  it('asks for better files with the reason "poor"', async () => {
    api.POST.mockResolvedValue(ok({}))
    show({ deliveries: SEVERAL })
    await change('Poor quality')
    expect(screen.getByText(/The files stay, and the album stays available/)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Look for better ones' }))
    await waitFor(() => expect(api.POST).toHaveBeenCalled())
    expect(api.POST.mock.calls[0]?.[1].body).toEqual({ reason: 'poor', run: 'r1' })
  })

  it('sends back only what the sorter asks about', async () => {
    api.POST.mockResolvedValue(ok({}))
    show({
      item: { state: 'approved' },
      listed: {
        deliveredAt: day(1),
        report: { status: 'unclear', code: 'other_names', at: day(2) },
      },
    })
    await change('Wrong album')
    expect(changes()).not.toContain('Poor quality')
    expect(within(screen.getByRole('dialog')).getByText(/What came goes back/)).toBeTruthy()
    expect(screen.queryByText(/This can be lost/)).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Get it again' }))
    await waitFor(() => expect(api.POST).toHaveBeenCalled())
    expect(api.POST.mock.calls[0]?.[1].body).toEqual({ reason: 'wrong', run: undefined })
  })

  it('takes a delivery that was set aside', async () => {
    api.POST.mockResolvedValue(ok({}))
    show({
      deliveries: [
        delivery(4, day(2), {
          broughtAt: new Date().toISOString(),
          place: null,
          decisions: [decision('other_length', new Date().toISOString())],
        }),
      ],
      files: [],
      item: { state: 'approved' },
    })
    await change('Service A had the right files')
    fireEvent.click(screen.getByRole('button', { name: 'Take these files' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/acquisitions/{id}/put-back', {
        params: { path: { id: 5 } },
        body: { delivery: 4, run: undefined },
      }),
    )
  })

  it.each([
    ['outdated', /changed in the meantime/],
    ['files_in_use', /on their way or being sorted/],
    ['correction_open', /isn't done yet/],
    ['nothing_delivered', /Nothing was delivered/],
    ['no_sorter', /There is no sorter/],
  ])('stays open and says so when it is refused: %s', async (code, text) => {
    api.POST.mockResolvedValue(fail(`acquisitions.${code}`, 409))
    show({ deliveries: SEVERAL })
    await change('Wrong album')
    fireEvent.click(screen.getByRole('button', { name: 'Get it again' }))
    expect((await screen.findByRole('alert')).textContent).toMatch(text)
    expect(screen.getByRole('dialog')).toBeTruthy()
    expect(toast).not.toHaveBeenCalled()
  })
})

describe('files that change while a dialog is open', () => {
  function Changing() {
    const [run, setRun] = useState('r1')
    return (
      <>
        <button onClick={() => setRun('r2')}>new files</button>
        {ui({ deliveries: SEVERAL, files: [{ acquisitionId: 5, run }] })}
      </>
    )
  }

  it('are not what the admin has a word on', async () => {
    renderWithProviders(<Changing />)
    await change('Wrong album')
    fireEvent.click(screen.getByText('new files'))
    fireEvent.click(screen.getByRole('button', { name: 'Get it again' }))
    expect((await screen.findByRole('alert')).textContent).toMatch(/changed in the meantime/)
    expect(api.POST).not.toHaveBeenCalled()
  })
})

it('says that an available album stays so when what came later is wrong', async () => {
  api.POST.mockResolvedValue(ok({}))
  const asked = delivery(2, day(2), { place: null })
  const report = { status: 'unclear', code: 'several_editions' } as WishlistAlbum['report']
  show({ deliveries: [...SEVERAL, asked], listed: { report } })
  await change('Wrong album')
  const dialog = screen.getByRole('dialog')
  expect(dialog.textContent).toContain('The album stays available')
  expect(dialog.textContent).not.toContain('The request is open again')
  fireEvent.click(within(dialog).getByRole('button', { name: 'Get it again' }))
  await waitFor(() => expect(toast).toHaveBeenCalledWith('What came for “Night Bus” goes back.'))
})

it('offers nothing while it is not known whether there is a sorter', async () => {
  sorter = undefined as never
  show({ deliveries: SEVERAL })
  await waitFor(() => expect(api.GET).toHaveBeenCalled())
  expect(changes()).toEqual([])
})

it('ends a search without "Mark arrived" only for an album that is there', async () => {
  const corrections = [correction('poor', day(3), { state: 'open' })]
  show({ deliveries: SEVERAL, corrections, item: { state: 'submitted' }, listed: {} })
  await screen.findByRole('button', { name: 'Change something' })
  expect(changes()).not.toContain('Stop looking')
  expect(changes()).toContain('Mark arrived')
})

describe('what the page must not hide', () => {
  const bin = { files: { count: 9, first: [] }, until: '2099-01-31', same: false }
  const waiting = { state: 'submitted' } as const

  it('offers nothing that ends a word that is still to be done', () => {
    const open = { state: 'open' }
    const corrections = [correction('poor', day(3), open), correction('take', day(4), open)]
    const view = show({ deliveries: SEVERAL, corrections })
    expect(changes()).not.toContain('Stop looking')
    view.unmount()
    show({ deliveries: SEVERAL, corrections, item: waiting, listed: {} })
    expect(changes()).not.toContain('Mark arrived')
  })

  it.each([
    [waiting, false, true],
    [undefined, false, false],
    [waiting, true, false],
  ])('says when putting back tells the members (%#)', async (item, same, tells) => {
    show({ deliveries: SEVERAL, item, files: [{ ...FILES[0]!, bin: { ...bin, same } }] })
    await change(PUT_BACK)
    expect(/gets a message/.test(screen.getByRole('alertdialog').textContent ?? '')).toBe(tells)
  })

  it('does not say an album is wanted that has arrived since', () => {
    const corrections = [correction('wrong', day(3), { movedAt: day(3) })]
    const view = show({ deliveries: SEVERAL, corrections, item: waiting })
    expect(screen.getByText(/went to the bin. The album is wanted again/)).toBeTruthy()
    view.unmount()
    show({ deliveries: SEVERAL, corrections })
    expect(screen.queryByText(/wanted again/)).toBeNull()
  })

  it('does not say so either once nobody wants it, nor that an ended word was done', () => {
    const corrections = [correction('wrong', day(3), { movedAt: day(3) })]
    const view = show({ deliveries: SEVERAL, corrections, item: { state: 'revoked' } })
    expect(screen.getByText(/went to the bin/).textContent).not.toContain('wanted again')
    view.unmount()
    const ended = albumStory(detail([], [correction('take', day(3), { state: 'ended' })]), 5)
    renderWithProviders(<RequestHistory events={[]} stories={[ended]} byHand />)
    expect(screen.getByText(/mira wanted a delivery after all/)).toBeTruthy()
  })

  it('names files that could not be moved', () => {
    const kept = { count: 1, first: ['01 - One.flac'] }
    const corrections = [correction('wrong', day(3), { movedAt: day(3), kept })]
    show({ deliveries: SEVERAL, corrections })
    const text = screen.getByText(/One file couldn't be moved: 01 - One.flac/).textContent
    expect(text).not.toContain('went to the bin')
  })

  it('calls an album available only if it is', async () => {
    show({ deliveries: SEVERAL, item: waiting })
    await change('Poor quality')
    expect(screen.getByText('The files stay until better ones are there.')).toBeTruthy()
    expect(screen.queryByText(/stays available/)).toBeNull()
  })
})

describe('another edition', () => {
  const possible = (id: string, patch = {}) => ({
    edition: { id, title: 'Night Bus', date: '2018', country: 'CH', formats: ['CD'] },
    current: false,
    tracks: 14,
    fit: 12,
    missing: { count: 2, first: ['13 Bonus', '14 Demo'] },
    left: { count: 0, first: [] },
    added: 0,
    renamed: 12,
    retitled: 1,
    lost: [{ server: 'Server A', starsAndCounts: 3, playlistEntries: 1, albumStar: false }],
    ...patch,
  })
  const answer = (state: string, patch = {}) => ({
    state,
    run: 'r1',
    editions: [],
    editionsKnown: true,
    ...patch,
  })
  const known = answer('known', { editions: [possible('e1', { current: true }), possible('e2')] })
  const open = async () => {
    show({ deliveries: SEVERAL })
    await change('Wrong edition')
  }

  it('asks the sorter, waits, and says what each edition costs', async () => {
    api.POST.mockResolvedValue(ok({}, 202))
    editions = [answer('none'), known]
    await open()
    expect(await screen.findByText(/The sorter is looking/)).toBeTruthy()
    const other = await screen.findAllByRole('radio')
    expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/acquisitions/{id}/editions', {
      params: { path: { id: 5 } },
      body: { run: 'r1' },
    })
    expect(other[0]).toHaveProperty('disabled', true)
    const scroll = vi.fn(() => Promise.resolve())
    Element.prototype.scrollIntoView = scroll as never
    onTestFinished(() => {
      delete (Element.prototype as Partial<Element>).scrollIntoView
    })
    fireEvent.click(other[1] as HTMLElement)
    // What it does comes into view, also where scrolling answers with a promise.
    expect(scroll).toHaveBeenCalled()
    expect(screen.getByText('Missing then: 13 Bonus, 14 Demo')).toBeTruthy()
    expect(
      screen.getByText(
        "Server A may lose: stars and play counts of 3 tracks and one track in playlists. Starr can't bring that back.",
      ),
    ).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Choose this edition' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenLastCalledWith('/api/v1/admin/acquisitions/{id}/edition', {
        params: { path: { id: 5 } },
        body: { run: 'r1', edition: 'e2' },
      }),
    )
  })

  it('says that the edition is taken, also when the dialog was closed meanwhile', async () => {
    api.POST.mockImplementation(
      () => new Promise((done) => setTimeout(() => done(ok({}, 202)), 50)),
    )
    editions = [known]
    await open()
    fireEvent.click((await screen.findAllByRole('radio'))[1] as HTMLElement)
    fireEvent.click(screen.getByRole('button', { name: 'Choose this edition' }))
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    await waitFor(() =>
      expect(toast).toHaveBeenCalledWith(
        i18n.t('admin:decisions.editions.done', { title: 'Night Bus' }),
      ),
    )
  })

  it('asks anew when the answer was about other files', async () => {
    api.POST.mockResolvedValue(ok({}, 202))
    editions = [{ ...known, run: 'r0' }, answer('asked')]
    await open()
    await waitFor(() => expect(api.POST).toHaveBeenCalledTimes(1))
    expect(screen.queryAllByRole('radio')).toHaveLength(0)
  })

  it('says why the sorter cannot tell, and lets the admin ask again', async () => {
    api.POST.mockResolvedValue(ok({}, 202))
    editions = [answer('refused', { code: 'own_files' })]
    await open()
    expect(await screen.findByText(/there is music in the album's folder/)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Ask again' }))
    await waitFor(() => expect(api.POST).toHaveBeenCalledTimes(1))
  })

  it('does not ask over and over when asking is refused', async () => {
    api.POST.mockResolvedValue(fail('acquisitions.correction_open', 409))
    editions = [answer('none')]
    await open()
    expect((await screen.findByRole('alert')).textContent).toMatch(/isn't done yet/)
    expect(api.POST).toHaveBeenCalledTimes(1)
  })
})

describe('beside it', () => {
  it('puts old files back, with the day until which that works', async () => {
    api.POST.mockResolvedValue(ok({}))
    show({
      deliveries: decided('replaced_old', { old: { count: 9, first: [] } }),
      files: [
        {
          acquisitionId: 5,
          run: 'r1',
          bin: { files: { count: 9, first: [] }, until: '2099-01-31', same: false },
        },
      ],
    })
    await change(PUT_BACK)
    expect(screen.getByText(/^Possible until .*2099/)).toBeTruthy()
    const dialog = screen.getByRole('alertdialog')
    expect(within(dialog).getByText(/The 9 files that went to the bin last return/)).toBeTruthy()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Put back' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/acquisitions/{id}/put-back', {
        params: { path: { id: 5 } },
        body: { run: 'r1' },
      }),
    )
  })

  it('ends the search for better files', async () => {
    api.POST.mockResolvedValue(ok({}))
    show({ deliveries: SEVERAL, corrections: [correction('poor', day(3), { state: 'open' })] })
    await change('Stop looking')
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/wishlist/{id}/arrived', {
        params: { path: { id: 5 } },
      }),
    )
  })

  it('marks as arrived, takes a match back and names the next try', async () => {
    const view = show({
      item: {
        state: 'approved',
        whereabouts: {
          station: 'not_found',
          nextTryAt: new Date(Date.now() + 3 * 86_400_000 + 60_000).toISOString(),
        },
      },
      listed: {},
    })
    expect(screen.getByText('No service has found it. They look again in 3 days.')).toBeTruthy()
    await change('Mark arrived')
    expect(screen.getByRole('alertdialog')?.textContent).toContain('Mark “Night Bus” as arrived?')
    view.unmount()

    api.DELETE.mockResolvedValue(ok({}))
    show({
      listed: {
        marked: { by: 'Starr', at: day(2) },
        matched: { title: 'Night Bus (Live)', service: 'Server A', automatic: true },
      } as Partial<WishlistAlbum>,
    })
    expect(screen.getByText('Recognised as “Night Bus (Live)” on Server A')).toBeTruthy()
    await change('Undo the match')
    await waitFor(() => expect(api.DELETE).toHaveBeenCalled())
  })
})

describe('a button that is gone once the requests are read again', () => {
  /** What is shown before the answer, and what the server says after it. */
  function AsRead({ states }: { states: Given[] }) {
    const { data } = useQuery({
      queryKey: [...REQUESTS, 'as-read'],
      queryFn: () => Promise.resolve(states.length > 1 ? states.shift()! : states[0]!),
    })
    // The list beside it takes longer: the button is gone before all is read.
    useQuery({
      queryKey: [...REQUESTS, 'slower'],
      queryFn: () => new Promise((done) => setTimeout(() => done(1), 100)),
    })
    return data ? ui(data) : null
  }
  const press = async (name: string, before: Given, after: Given) => {
    renderWithProviders(<AsRead states={[before, after]} />)
    await change(name)
    await waitFor(() => expect(screen.queryByRole('button', { name })).toBeNull())
  }
  const open = { item: { state: 'approved' as const }, listed: {} }
  const marked = { by: 'Starr', at: day(2) }

  it('still says that the album is wanted again', async () => {
    api.DELETE.mockResolvedValue(ok({}))
    await press('Take back “Mark arrived”', { listed: { marked } }, open)
    await waitFor(() => expect(toast).toHaveBeenCalledWith('“Night Bus” is wanted again.'))
  })

  it('still says so when a match is undone', async () => {
    api.DELETE.mockResolvedValue(ok({}))
    const matched = { title: 'Night Bus (Live)', service: 'Server A', automatic: true }
    const listed = { marked, matched } as Partial<WishlistAlbum>
    await press('Undo the match', { listed }, open)
    await waitFor(() => expect(toast).toHaveBeenCalledWith('“Night Bus” is wanted again.'))
  })

  it('still says why it could not be taken back', async () => {
    api.DELETE.mockResolvedValue(fail('acquisitions.outdated', 409))
    await press('Take back “Mark arrived”', { listed: { marked } }, open)
    await waitFor(() => expect(toast.error).toHaveBeenCalledTimes(1))
  })

  it('still says that better files are no longer looked for', async () => {
    api.POST.mockResolvedValue(ok({}))
    const corrections = [correction('poor', day(2), { state: 'open' })]
    await press(i18n.t('admin:decisions.searching.stop'), { corrections }, {})
    await waitFor(() =>
      expect(toast).toHaveBeenCalledWith(i18n.t('admin:decisions.searching.stopped')),
    )
  })
})

describe('an open album nobody asks about', () => {
  const services = (...list: object[]) => {
    const others = api.GET.getMockImplementation()!
    api.GET.mockImplementation((path: string) =>
      path === '/api/v1/admin/acquisition-services' ? Promise.resolve(ok(list)) : others(path),
    )
  }
  const sorter = { id: 1, name: 'Sorter', role: 'sorter', state: 'connected' }
  const open = { item: { state: 'submitted' as const }, listed: { released: true } }

  it('takes files of the admin while there is a sorter', async () => {
    services(sorter)
    show(open)
    await change('Use my files')
    const dialog = within(await screen.findByRole('dialog'))
    expect(dialog.getByText('touch incoming/own/5/.done')).toBeTruthy()
    expect(dialog.getByText(/^The sorter finds them by itself and sorts them/)).toBeTruthy()
    expect(dialog.queryByText(/question/)).toBeNull()
  })

  it('has no such way without one, nor once the album is there', async () => {
    const view = show(open)
    await screen.findByRole('button', { name: 'Change something' })
    expect(changes()).toEqual(['Mark arrived'])
    view.unmount()
    services(sorter)
    show({ listed: { marked: { by: 'mira', at: day(2) }, released: true } })
    await screen.findByRole('button', { name: 'Change something' })
    expect(changes()).toEqual(['Take back “Mark arrived”'])
  })

  it('says of an ended request that it has ended, not what is asked about the album', () => {
    show({
      item: { state: 'revoked', decision: 'revoked' },
      listed: {
        released: true,
        report: { status: 'unclear', code: 'other_names', at: day(2) },
      },
    })
    expect(screen.getByText('Revoked')).toBeTruthy()
    expect(screen.queryByText(/name another artist/)).toBeNull()
  })

  it('leaves an ended request alone while others still wait for the album', () => {
    services(sorter)
    show({
      item: { state: 'submitted', decision: 'revoked' },
      listed: { released: true, report: { status: 'downloading', at: day(2) } },
    })
    expect(changes()).toEqual([])
    expect(screen.queryByText(/Your service/)).toBeNull()
  })

  it('says of a partly there one what the service said, and when it looks again', () => {
    const item = (nextTryAt?: string) => ({
      state: 'partially_available' as const,
      whereabouts: { station: 'partly_there' as const, nextTryAt },
    })
    const said = (status: 'failed' | 'unavailable', message?: string) => ({
      released: true,
      report: { status, message, at: day(2) },
    })
    const view = show({ item: item(), listed: said('failed', 'login <b>expired</b>') })
    expect(screen.getByText(/^Your service reports a problem/)).toBeTruthy()
    expect(screen.getByText('login <b>expired</b>')).toBeTruthy()
    expect(screen.getByText(/^As of /)).toBeTruthy()
    view.unmount()
    const next = new Date(Date.now() + 3 * 86_400_000 + 60_000).toISOString()
    const again = show({ item: item(next), listed: said('unavailable', 'only a live version') })
    expect(screen.getByText(/They are asked again in 3 days/)).toBeTruthy()
    expect(screen.getByText('only a live version')).toBeTruthy()
    expect(screen.queryByText(/They are asked again later/)).toBeNull()
    again.unmount()
    show({ item: item(), listed: said('unavailable') })
    expect(screen.getByText(/They are asked again later/)).toBeTruthy()
  })

  it('says when it comes out, and that its files were not recognised', () => {
    show({
      ...open,
      item: { ...open.item, needs: 'check_server' },
      listed: {
        released: false,
        releaseDate: '2099-01-01',
        releaseDatePrecision: 'year',
        notRecognised: true,
        deliveredAt: day(2),
      },
    })
    // Only the year is known: no made-up day.
    expect(screen.getByText("It isn't out yet. It comes out: 2099.")).toBeTruthy()
    expect(
      screen.getByText(/^The files should have been there since .*recognise.*MusicBrainz tags/),
    ).toBeTruthy()
  })
})

// Of this year, as only then the date ends with the month.
const year = new Date().getFullYear()

it.each([
  [undefined, 'Noch nicht erschienen (Termin: 31. Dez.).'],
  ['month', `Noch nicht erschienen (Termin: Dezember ${year}).`],
  ['year', `Noch nicht erschienen (Termin: ${year}).`],
] as const)(
  'says once when it comes out, with one full stop also after a shortened month: %s',
  async (precision, text) => {
    await loadLanguage('de')
    await language('de')
    show({
      item: { state: 'submitted' },
      listed: {
        released: false,
        releaseDate: `${year}-12-31`,
        releaseDatePrecision: precision,
      },
    })
    expect(screen.getAllByText(text)).toHaveLength(1)
  },
)

describe('the history', () => {
  it('does not say an album waited for files while its former source searched', async () => {
    const event = (patch: Partial<RequestEvent>): RequestEvent => ({
      at: day(1),
      fromState: 'approved',
      toState: 'submitted',
      trigger: 'system',
      ...patch,
    })
    const events = [
      event({}),
      event({
        at: day(2),
        fromState: 'submitted',
        detail: '“Night Bus” moved from a removed source to Starr',
      }),
      event({ at: day(3), fromState: 'submitted', toState: 'available' }),
    ]
    const view = renderWithProviders(<RequestHistory events={events} stories={[]} byHand />)
    const rows = () => screen.getAllByRole('listitem').map((row) => row.textContent)
    expect(rows()[0]).toContain('Approved → Searching')
    expect(rows()[1]).toMatch(/^Waiting for files/)
    expect(rows()[1]).toContain('moved from a source that was removed to Starr')
    expect(rows()[2]).toContain('Waiting for files → Available')
    view.unmount()
    await loadLanguage('de')
    await language('de')
    renderWithProviders(<RequestHistory events={events} stories={[]} byHand />)
    expect(rows()[1]).toContain('bisher eine entfernte Quelle, jetzt Starr')
  })

  it('strikes through what was taken back and says it in words', () => {
    const story = albumStory(
      detail(
        SEVERAL.map((one) => ({ ...one, place: 'bin' })),
        [correction('wrong', day(3), { movedAt: day(3, 13) })],
      ),
      5,
    )
    renderWithProviders(
      <RequestHistory events={[]} stories={[story]} titles={new Map([[5, 'Night Bus']])} byHand />,
    )
    const rows = screen.getAllByRole('listitem')
    expect(rows).toHaveLength(3)
    expect(rows[0]?.textContent).toContain('Service A brought one file.')
    expect(rows[1]?.querySelector('del')?.textContent).toMatch(/Several editions fit/)
    expect(rows[1]?.textContent).toMatch(/Taken back by mira, /)
    expect(rows[2]?.textContent).toContain('mira said: this is another album.')
    expect(rows[2]?.textContent).toContain('Night Bus')
  })
})
