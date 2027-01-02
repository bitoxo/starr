import type { QueryClient } from '@tanstack/react-query'
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { AttentionItem } from '@/api/attention'
import type { AlbumQuestion, SortingCandidate } from '@/api/sorting'
import { ATTENTION_KEY } from '@/lib/attention'
import { expectFocusNotOnBody } from '@/test/focus'
import { fail, nothingAt, ok, renderWithProviders } from '@/test/render'
import { question } from '@/test/sorting'

import InboxPage from '../InboxPage'

const api = vi.hoisted(() => ({ POST: vi.fn(), GET: vi.fn(), PUT: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))
const toast = vi.hoisted(() =>
  Object.assign(vi.fn(), { error: vi.fn(), dismiss: vi.fn(), custom: vi.fn() }),
)
vi.mock('sonner', () => ({ toast }))
const undo = vi.hoisted(() => ({ showUndoToast: vi.fn() }))
vi.mock('@/lib/undo', () => undo)

const candidate = (edition: object, tracks: number): SortingCandidate => ({
  edition: { id: '', formats: [], ...edition } as SortingCandidate['edition'],
  tracks,
  fit: 11,
  missing: { count: tracks - 11, first: [] },
  left: { count: 0, first: [] },
  reason: 'not_all_fit',
})

const NO_TRACK = { count: 0, first: [] }
const ANSWERS = '/api/v1/admin/sorting/answers'

/** An album whose files fit an edition but for a track. */
function unsure(id: number, patch: Partial<AlbumQuestion> = {}): AttentionItem {
  const asked = question()
  return {
    id: `album-question:${id}`,
    kind: 'album_question',
    section: 'decide',
    since: '2026-11-04T10:00:00Z',
    redacted: false,
    albumQuestion: {
      ...asked,
      acquisitionId: id,
      requestId: id,
      title: `Album ${id}`,
      available: false,
      answer: {
        question: `q-${id}`,
        editions: 1,
        edition: {
          id: `e-${id}`,
          tracks: 12,
          fit: 11,
          left: 0,
          missing: { count: 1, first: ['4 Lantern'] },
        },
      },
      ...patch,
    },
  }
}
/** Nothing fits: get it again. */
const wrong = (id: number) => unsure(id, { code: 'no_match', answer: undefined })
const replacing = (id: number) =>
  unsure(id, {
    available: true,
    answer: {
      question: `q-${id}`,
      editions: 1,
      oldFiles: 9,
      edition: { id: `e-${id}`, tracks: 12, fit: 12, left: 0, missing: NO_TRACK },
    },
  })

function serve(items: AttentionItem[], adapter = true) {
  let list = items
  api.GET.mockImplementation((path: string) => {
    if (path === '/api/v1/admin/attention') {
      const counted = list.filter((i) => !i.settlesItself)
      return Promise.resolve(
        ok({
          total: counted.length,
          sections: { decide: counted.length, fix: 0, paused: 0, setup: 0 },
          items: list,
          soundAnalysisHint: false,
          wishlist: false,
          albumNotes: false,
        }),
      )
    }
    if (path === '/api/v1/admin/acquisition-services') {
      return Promise.resolve(
        ok(adapter ? [{ id: 1, name: 'Service A', role: 'adapter', state: 'connected' }] : []),
      )
    }
    if (path === '/api/v1/admin/acquisitions/{id}/sorting') {
      return Promise.resolve(
        ok({
          state: 'unclear',
          delivery: 3,
          deliveries: [],
          question: {
            id: 'q-1',
            changed: false,
            editionsKnown: true,
            candidates: [
              candidate({ id: 'e-1' }, 12),
              candidate({ id: 'e-other', date: '2019-01-01' }, 14),
            ],
          },
        }),
      )
    }
    return Promise.resolve(ok(nothingAt(path)))
  })
  return {
    set: (next: AttentionItem[]) => {
      list = next
    },
  }
}

type Result = { acquisitionId: number; result: string; code?: string }
const taken = (...ids: number[]): Result[] =>
  ids.map((acquisitionId) => ({ acquisitionId, result: 'taken' }))
const answered = (results: Result[], seconds = 10) =>
  ok({ results, undo: seconds ? { id: 'u-1', seconds } : null })
const sent = (call = 0) =>
  (api.POST.mock.calls[call]?.[1] as { body: { answers: object[] } }).body.answers
const show = () => renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
const undoOf = () =>
  undo.showUndoToast.mock.calls[0]?.[0] as { message: string; until: number; onUndo: () => void }

/** As in the app, the list is read again before an answer's feedback. */
const readsFirst = ({ client }: { client: QueryClient }) => {
  client.getMutationCache().config.onSettled = () =>
    client.invalidateQueries({ queryKey: ATTENTION_KEY })
}
const withQuestion = (item: AttentionItem, patch: Partial<AlbumQuestion>): AttentionItem => ({
  ...item,
  albumQuestion: { ...item.albumQuestion!, ...patch },
})
const NEXT = { delivery: 9 }
const none = () => screen.findByRole('button', { name: 'Nothing ticked' })

beforeEach(() => {
  for (const mock of [
    api.GET,
    api.POST,
    api.PUT,
    api.DELETE,
    toast,
    toast.error,
    undo.showUndoToast,
  ]) {
    mock.mockReset()
  }
})

describe('suggestions', () => {
  it('takes all suggestions with one button that says how many of each', async () => {
    const inbox = serve([wrong(3), unsure(1), unsure(2)])
    api.POST.mockImplementation(() => {
      inbox.set([])
      return Promise.resolve(answered(taken(1, 2, 3)))
    })
    show()
    const card = await screen.findByRole('region', { name: "Starr isn't sure about 3 albums" })
    expect(within(card).getByRole('heading', { name: 'Take as is' })).toBeTruthy()
    expect(within(card).getByRole('heading', { name: 'Get it again' })).toBeTruthy()
    expect(within(card).getAllByText(/Missing: “?Lantern”?\./)).toHaveLength(2)
    fireEvent.click(within(card).getByRole('button', { name: 'Take 2, get 1 again' }))
    await waitFor(() => expect(undo.showUndoToast).toHaveBeenCalledTimes(1))
    expect(api.POST).toHaveBeenCalledWith(ANSWERS, {
      body: {
        answers: [
          { answer: 'take', acquisitionId: 1, question: 'q-1', edition: 'e-1' },
          { answer: 'take', acquisitionId: 2, question: 'q-2', edition: 'e-2' },
          { answer: 'again', acquisitionId: 3, delivery: question().delivery },
        ],
      },
    })
    expect(undoOf().message).toBe('3 taken.')
    expect(undoOf().until).toBeGreaterThan(Date.now() + 5000)
    expect(await screen.findByText('All clear')).toBeTruthy()
    expectFocusNotOnBody()
  })

  it('never sends what came in or changed while the admin was reading', async () => {
    const inbox = serve([unsure(1), unsure(2)])
    api.POST.mockResolvedValue(answered(taken(1)))
    const { client } = show()
    await screen.findByRole('button', { name: 'Take 2' })
    const changed = unsure(2)
    inbox.set([
      unsure(1),
      {
        ...changed,
        albumQuestion: { ...changed.albumQuestion!, answer: unsure(9).albumQuestion!.answer },
      },
      unsure(3),
    ])
    await act(async () => client.invalidateQueries({ queryKey: ATTENTION_KEY }))
    expect(await screen.findByText(/Album 3/)).toBeTruthy()
    expect(screen.getAllByText('New')).toHaveLength(2)
    fireEvent.click(screen.getByRole('button', { name: 'Take 1' }))
    await waitFor(() => expect(api.POST).toHaveBeenCalled())
    expect(sent()).toEqual([{ answer: 'take', acquisitionId: 1, question: 'q-1', edition: 'e-1' }])
  })

  it('counts another answer at once and leaves the line and the focus in place', async () => {
    serve([unsure(1), unsure(2)])
    api.POST.mockResolvedValue(answered(taken(1, 2)))
    show()
    fireEvent.click(await screen.findByRole('button', { name: /^More about .*Album 1/ }))
    const row = document.querySelector<HTMLElement>('[data-item="album-question:1"]')
    const again = within(row!).getByRole('radio', { name: /again/i })
    again.focus()
    fireEvent.click(again)
    expect(screen.getByRole('button', { name: 'Take 1, get 1 again' })).toBeTruthy()
    expect(document.querySelector('[data-item="album-question:1"]')).toBe(row)
    expect(document.activeElement).toBe(again)
    fireEvent.click(screen.getByRole('button', { name: 'Take 1, get 1 again' }))
    await waitFor(() => expect(api.POST).toHaveBeenCalled())
    expect(sent()).toContainEqual({
      answer: 'again',
      acquisitionId: 1,
      delivery: question().delivery,
    })
  })

  it('takes the files as another edition the admin chose', async () => {
    serve([unsure(1)])
    api.POST.mockResolvedValue(answered(taken(1)))
    show()
    fireEvent.click(await screen.findByRole('button', { name: /^More about/ }))
    const group = await screen.findByText(/2019/)
    fireEvent.click(group.closest('label')!)
    fireEvent.click(screen.getByRole('button', { name: 'Take 1' }))
    await waitFor(() => expect(api.POST).toHaveBeenCalled())
    expect(sent()).toEqual([
      { answer: 'take', acquisitionId: 1, question: 'q-1', edition: 'e-other' },
    ])
  })

  it('says in one sentence what was taken and what was not, and why at its line', async () => {
    const inbox = serve([unsure(1), unsure(2), unsure(3)])
    api.POST.mockImplementation(() => {
      inbox.set([unsure(3)])
      return Promise.resolve(
        answered([
          ...taken(1),
          { acquisitionId: 2, result: 'outdated' },
          { acquisitionId: 3, result: 'impossible', code: 'acquisitions.files_in_use' },
        ]),
      )
    })
    show()
    fireEvent.click(await screen.findByRole('button', { name: 'Take 3' }))
    await waitFor(() => expect(undo.showUndoToast).toHaveBeenCalledTimes(1))
    expect(undoOf().message).toBe("1 taken, 1 had changed meanwhile, 1 wasn't possible.")
    const row = document.querySelector<HTMLElement>('[data-item="album-question:3"]')
    expect(within(row!).getByRole('alert').textContent).toMatch(/^That did not work: New files/)
    // The next press is not about it again.
    expect(
      (screen.getByRole('button', { name: 'Nothing ticked' }) as HTMLButtonElement).disabled,
    ).toBe(true)
  })

  it('brings the questions back with their ticks on undo', async () => {
    const inbox = serve([unsure(1), unsure(2)])
    api.POST.mockImplementation(() => {
      inbox.set([unsure(2)])
      return Promise.resolve(answered(taken(1)))
    })
    api.DELETE.mockImplementation(() => {
      inbox.set([unsure(1), unsure(2)])
      return Promise.resolve(ok(undefined, 204))
    })
    show()
    fireEvent.click(await screen.findByRole('checkbox', { name: /Album 2/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Take 1' }))
    await waitFor(() => expect(undo.showUndoToast).toHaveBeenCalled())
    ;(document.activeElement as HTMLElement).blur()
    await act(async () => undoOf().onUndo())
    expect(api.DELETE).toHaveBeenCalledWith(`${ANSWERS}/{id}`, {
      params: { path: { id: 'u-1' } },
    })
    expect(await screen.findByRole('button', { name: 'Take 1' })).toBeTruthy()
    expect(screen.getByRole('checkbox', { name: /Album 1/ }).getAttribute('data-state')).toBe(
      'checked',
    )
    expect(screen.getByRole('checkbox', { name: /Album 2/ }).getAttribute('data-state')).toBe(
      'unchecked',
    )
    // The press was on the message, which is gone.
    await waitFor(() =>
      expect(document.activeElement).toBe(document.querySelector('[data-item$=":1"]')),
    )
  })

  it('says when it is too late to undo, and offers no undo that is over', async () => {
    serve([unsure(1)])
    api.POST.mockResolvedValueOnce(answered(taken(1))).mockResolvedValueOnce(answered(taken(1), 0))
    api.DELETE.mockResolvedValue(fail('sorting.too_late', 409))
    show()
    fireEvent.click(await screen.findByRole('button', { name: 'Take 1' }))
    await waitFor(() => expect(undo.showUndoToast).toHaveBeenCalledTimes(1))
    await act(async () => undoOf().onUndo())
    await waitFor(() =>
      expect(toast).toHaveBeenCalledWith(expect.stringMatching(/too late to undo/)),
    )
    fireEvent.click(await screen.findByRole('button', { name: 'Take 1' }))
    await waitFor(() => expect(toast).toHaveBeenCalledWith(expect.stringMatching(/Album 1/)))
    expect(undo.showUndoToast).toHaveBeenCalledTimes(1)
  })

  it('keeps everything as it was when nothing was sent', async () => {
    serve([unsure(1), unsure(2)])
    api.POST.mockResolvedValue(fail('unavailable', 503))
    show()
    fireEvent.click(await screen.findByRole('button', { name: 'Take 2' }))
    expect(await screen.findByRole('alert')).toBeTruthy()
    expect(screen.getByRole('button', { name: 'Take 2' })).toBeTruthy()
    expect(undo.showUndoToast).not.toHaveBeenCalled()
  })
})

describe('only the admin knows', () => {
  it('asks about old files one by one, with what can be lost, outside the button', async () => {
    serve([unsure(1), replacing(4)])
    api.POST.mockResolvedValue(answered(taken(4)))
    show()
    const place = await screen.findByRole('region', { name: /^Only you know/ })
    expect(within(place).getByText(/9 old files would go to the bin/)).toBeTruthy()
    expect(screen.getByRole('button', { name: 'Take 1' })).toBeTruthy()
    // Replacing asks back, as it cannot be undone.
    fireEvent.click(within(place).getByRole('button', { name: /^Take the new ones/ }))
    expect(screen.getByRole('dialog')).toBeTruthy()
    expect(api.POST).not.toHaveBeenCalled()
    fireEvent.click(
      within(screen.getByRole('dialog')).getAllByRole('button', { name: /Cancel|Close/ })[0]!,
    )
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    fireEvent.click(within(place).getByRole('button', { name: /^Keep the old ones/ }))
    await waitFor(() => expect(undo.showUndoToast).toHaveBeenCalledTimes(1))
    expect(sent()).toEqual([{ answer: 'keep_old', acquisitionId: 4, question: 'q-4' }])
  })

  it('tries again where the sorter gave up', async () => {
    const stuck = unsure(7, {
      code: 'library_unreadable',
      needs: 'check_music_file',
      answer: undefined,
      retry: true,
    })
    const inbox = serve([stuck])
    api.POST.mockImplementation(() => {
      inbox.set([])
      return Promise.resolve(ok({ albums: 1 }))
    })
    show()
    const place = await screen.findByRole('region', { name: /^Stuck/ })
    fireEvent.click(within(place).getByRole('button', { name: /^Sort .*again/ }))
    await waitFor(() => expect(toast).toHaveBeenCalled())
    expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/sorting/retry', {
      body: { acquisitionId: 7 },
    })
    expect(await screen.findByText('All clear')).toBeTruthy()
  })

  it.each([
    ['no_files', true],
    [undefined, false],
  ])('lets the sorter go on after its set-up is right (%s)', async (code, goes) => {
    const failed: AttentionItem = {
      id: 'own-service-failed:sorter',
      kind: 'own_service_failed',
      section: 'fix',
      redacted: false,
      ownService: 'Sorter',
      ownServiceRole: 'sorter',
      count: 2,
      code,
      message: 'raw words',
    }
    const inbox = serve([failed, unsure(1)])
    api.POST.mockImplementation(() => {
      if (goes) inbox.set([unsure(1)])
      return Promise.resolve(ok({ albums: 2 }))
    })
    show()
    const place = await screen.findByRole('region', { name: /^Stuck/ })
    fireEvent.click(within(place).getByRole('button', { name: 'Try again' }))
    await waitFor(() => expect(toast).toHaveBeenCalledWith(expect.stringMatching(/2 albums/)))
    expect(api.POST.mock.calls[0]?.[1]).toEqual({ body: {} })
    await waitFor(() =>
      expect(screen.queryByRole('region', { name: /^Stuck/ }) === null).toBe(goes),
    )
  })
})

describe('when it changes while the admin reads', () => {
  it('drops "take as is" once files of the music folder would go for it', async () => {
    const few = withQuestion(unsure(1), {
      answer: {
        question: 'q-1',
        editions: 1,
        edition: { id: 'e-1', tracks: 12, fit: 3, left: 0, missing: NO_TRACK },
      },
    })
    const inbox = serve([few])
    const { client } = show()
    fireEvent.click(await screen.findByRole('button', { name: /^More about/ }))
    fireEvent.click(screen.getAllByRole('radio', { name: /^Take as is/ })[0]!)
    expect(screen.getByRole('button', { name: 'Take 1' })).toBeTruthy()
    inbox.set([withQuestion(few, { available: true, searching: true })])
    await act(async () => client.invalidateQueries({ queryKey: ATTENTION_KEY }))
    expect(await none()).toBeTruthy()
    expect(screen.getByText('New')).toBeTruthy()
  })

  it('does not send back what was to be looked for again', async () => {
    const better = withQuestion(wrong(1), { available: true, searching: true })
    const inbox = serve([better])
    const { client } = show()
    await screen.findByRole('button', { name: 'Get 1 again' })
    inbox.set([withQuestion(better, { searching: false })])
    await act(async () => client.invalidateQueries({ queryKey: ATTENTION_KEY }))
    expect(await none()).toBeTruthy()
  })

  it.each([
    ['the button for all', 'Take 1', unsure(1)],
    ['a row', /^Keep the old ones/, replacing(1)],
  ])('keeps the focus when somebody else has answered: %s', async (_name, button, item) => {
    const inbox = serve([item, unsure(2), replacing(3)])
    api.POST.mockImplementation(() => {
      inbox.set([unsure(2), replacing(3)])
      return Promise.resolve(answered([{ acquisitionId: 1, result: 'outdated' }], 0))
    })
    readsFirst(show())
    if (item.albumQuestion?.answer?.oldFiles == null) {
      fireEvent.click(await screen.findByRole('checkbox', { name: /Album 2/ }))
    }
    const press = (await screen.findAllByRole('button', { name: button }))[0]!
    press.focus()
    fireEvent.click(press)
    await waitFor(() =>
      expect(toast).toHaveBeenCalledWith(expect.stringMatching(/^Not taken: .*Album 1/)),
    )
    await waitFor(() => expect(document.querySelector('[data-item="album-question:1"]')).toBeNull())
    expectFocusNotOnBody()
  })

  it.each([
    ['the button for all', 'Take 1', unsure(1)],
    ['a row', /^Keep the old ones/, replacing(1)],
  ])('tells what was not possible if its place is gone: %s', async (_name, button, item) => {
    const inbox = serve([item])
    api.POST.mockImplementation(() => {
      inbox.set([])
      return Promise.resolve(
        answered(
          [{ acquisitionId: 1, result: 'impossible', code: 'acquisitions.files_in_use' }],
          0,
        ),
      )
    })
    readsFirst(show())
    fireEvent.click(await screen.findByRole('button', { name: button }))
    await waitFor(() => expect(toast.error).toHaveBeenCalledTimes(1))
    expect(toast.error.mock.calls[0]?.[0]).toBe('Album 1')
    await waitFor(expectFocusNotOnBody)
  })

  it('marks a question of a row that is another one by now', async () => {
    const inbox = serve([replacing(4)])
    const { client } = show()
    await screen.findByText(/9 old files/)
    expect(screen.queryByText('New')).toBeNull()
    inbox.set([
      withQuestion(replacing(4), {
        answer: {
          question: 'second',
          editions: 1,
          oldFiles: 2,
          edition: { id: 'e-4', tracks: 12, fit: 12, left: 0, missing: NO_TRACK },
        },
      }),
    ])
    await act(async () => client.invalidateQueries({ queryKey: ATTENTION_KEY }))
    expect(await screen.findByText(/2 old files/)).toBeTruthy()
    expect(screen.getByText('New')).toBeTruthy()
  })

  it('leaves the focus on the button for all when a row is done', async () => {
    let answer: (value: unknown) => void = () => {}
    api.POST.mockReturnValue(new Promise((resolve) => (answer = resolve)))
    const inbox = serve([unsure(1), replacing(4), replacing(5)])
    show()
    fireEvent.click((await screen.findAllByRole('button', { name: /^Keep the old ones/ }))[0]!)
    const all = screen.getByRole('button', { name: 'Take 1' })
    all.focus()
    inbox.set([unsure(1), replacing(5)])
    await act(async () => answer(answered(taken(4))))
    await waitFor(() => expect(document.querySelector('[data-item="album-question:4"]')).toBeNull())
    expect(document.activeElement).toBe(all)
  })

  it('does not bring an answered album back with a list asked for before', async () => {
    serve([unsure(1)])
    api.POST.mockResolvedValue(answered(taken(1)))
    show()
    await screen.findByText(/Album 1/)
    const base = api.GET.getMockImplementation()
    let late: (value: unknown) => void = () => {}
    api.GET.mockImplementation((path: string, init: unknown) =>
      path === '/api/v1/admin/attention'
        ? new Promise((resolve) => (late = resolve))
        : base?.(path, init),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Refresh the inbox' }))
    const old = late
    fireEvent.click(screen.getByRole('button', { name: 'Take 1' }))
    await waitFor(() => expect(screen.queryByText(/Album 1/)).toBeNull())
    await act(async () =>
      old(
        ok({
          total: 1,
          sections: { decide: 1, fix: 0, paused: 0, setup: 0 },
          items: [unsure(1)],
        }),
      ),
    )
    expect(screen.queryByText(/Album 1/)).toBeNull()
  })

  it('opens a suggestion and a quiet line that are linked to', async () => {
    const quiet: AttentionItem = {
      id: 'quiet',
      kind: 'own_service_failed',
      section: 'fix',
      redacted: false,
      ownService: 'First',
      ownServiceRole: 'adapter',
      count: 1,
      message: 'broken off',
      settlesItself: true,
    }
    serve([unsure(1), quiet])
    const one = renderWithProviders(<InboxPage />, {
      path: '/admin/inbox?open=album-question%3A1',
    })
    const arrow = await screen.findByRole('button', { name: /^More about .*Album 1/ })
    await waitFor(() => expect(arrow.getAttribute('aria-expanded')).toBe('true'))
    one.unmount()
    renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=quiet' })
    await waitFor(() =>
      expect(document.querySelector('[data-item="quiet"] details')?.hasAttribute('open')).toBe(
        true,
      ),
    )
  })

  it.each([
    ['from a row to the suggestions', /^Keep the old ones/, replacing(1), unsure(1, NEXT)],
    ['from the suggestions to a row', 'Take 1', unsure(1), withQuestion(replacing(1), NEXT)],
  ])('follows an entry that changes its place: %s', async (_name, button, item, next) => {
    const inbox = serve([item, replacing(3)])
    api.POST.mockImplementation(() => {
      inbox.set([next, replacing(3)])
      return Promise.resolve(answered([{ acquisitionId: 1, result: 'outdated' }], 0))
    })
    readsFirst(show())
    const press = (await screen.findAllByRole('button', { name: button }))[0]!
    press.focus()
    fireEvent.click(press)
    await waitFor(() => expect(toast).toHaveBeenCalled())
    await waitFor(() =>
      expect(document.activeElement?.closest('[data-item="album-question:1"]')).toBeTruthy(),
    )
  })

  it('reads the editions of a new question', async () => {
    const inbox = serve([withQuestion(unsure(1), { answer: unsure(7).albumQuestion!.answer })])
    const { client } = show()
    fireEvent.click(await screen.findByRole('button', { name: /^More about/ }))
    await screen.findByText(/asks something else/)
    inbox.set([unsure(1)])
    await act(async () => client.invalidateQueries({ queryKey: ATTENTION_KEY }))
    expect(await screen.findByText(/2019/)).toBeTruthy()
    const reads = api.GET.mock.calls.filter(([path]) => path.endsWith('/sorting'))
    expect(reads.length).toBeLessThan(5)
  })

  it('tells what was not possible on another page too', async () => {
    let answer: (value: unknown) => void = () => {}
    api.POST.mockReturnValue(new Promise((resolve) => (answer = resolve)))
    serve([unsure(1)])
    const view = show()
    fireEvent.click(await screen.findByRole('button', { name: 'Take 1' }))
    await waitFor(() => expect(api.POST).toHaveBeenCalled())
    view.unmount()
    await act(async () =>
      answer(
        answered(
          [{ acquisitionId: 1, result: 'impossible', code: 'acquisitions.files_in_use' }],
          0,
        ),
      ),
    )
    await waitFor(() => expect(toast.error).toHaveBeenCalledTimes(1))
  })

  it('does not put an old reason beside a new question', async () => {
    const inbox = serve([replacing(1)])
    api.POST.mockImplementation(() => {
      inbox.set([withQuestion(replacing(1), { delivery: 9 })])
      return Promise.resolve(
        answered(
          [{ acquisitionId: 1, result: 'impossible', code: 'acquisitions.files_in_use' }],
          0,
        ),
      )
    })
    readsFirst(show())
    fireEvent.click(await screen.findByRole('button', { name: /^Keep the old ones/ }))
    await waitFor(() => expect(toast.error).toHaveBeenCalledTimes(1))
    expect(screen.queryByRole('alert')).toBeNull()
  })
})
