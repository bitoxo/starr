import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest'

import type { AlbumQuestion } from '@/api/sorting'
import i18n from '@/i18n'
import { answersTo } from '@/lib/albumQuestion'
import { ATTENTION_KEY } from '@/lib/attention'
import { fail, ok, renderWithProviders } from '@/test/render'
import { question } from '@/test/sorting'

import { AskedAnswers, AskedText, AskedWhy } from './AskedAlbum'
import { QuestionBlock } from './QuestionBlock'

const api = vi.hoisted(() => ({ POST: vi.fn(), GET: vi.fn(), PUT: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))
const toast = vi.hoisted(() => Object.assign(vi.fn(), { error: vi.fn() }))
vi.mock('sonner', () => ({ toast }))
const undo = vi.hoisted(() => ({ showUndoToast: vi.fn() }))
vi.mock('@/lib/undo', () => undo)

const SORTER = { id: 3, name: 'Sorter', role: 'sorter', state: 'connected' }
const ADAPTER = { id: 1, name: 'Service A', role: 'adapter', state: 'connected' }
const names = (...first: string[]) => ({ count: first.length, first })
const candidate = (id: string, date: string, fit: number, tracks = 12) => ({
  edition: { id, title: 'Night Bus', date, country: 'XW', formats: ['CD'] },
  tracks,
  fit,
  missing: names('Eleven', 'Twelve'),
  left: names('bonus.flac'),
  reason: 'not_all_fit',
})
const EDITIONS = {
  id: 'q1',
  changed: false,
  candidates: [candidate('e-2017', '2017', 10), candidate('e-2018', '2018', 9, 14)],
  editionsKnown: true,
}
const OLD = {
  id: 'q2',
  changed: false,
  candidates: [],
  replacement: {
    edition: candidate('e-2017', '2017', 12).edition,
    folder: 'The Placeholders/Night Bus',
    count: 2,
    files: ['a.mp3', 'cover.jpg'],
  },
  editionsKnown: true,
}
const IN_THE_WAY = {
  code: 'unknown_files',
  answer: { question: 'q2', editions: 0, oldFiles: 2 },
}

let services: unknown[] = []
let sorting: unknown = null
const onAnswered = vi.fn()

beforeEach(() => {
  services = [ADAPTER, SORTER]
  sorting = EDITIONS
  onAnswered.mockReset()
  toast.mockReset()
  for (const call of [api.POST, api.PUT, api.GET]) call.mockReset()
  api.GET.mockImplementation((path: string) => {
    if (path === '/api/v1/admin/acquisition-services') return Promise.resolve(ok(services))
    if (path === '/api/v1/admin/acquisitions/{id}/sorting') {
      return Promise.resolve(ok({ question: sorting }))
    }
    if (path === '/api/v1/categories') {
      return Promise.resolve(ok([{ category: 'music', consumers: [{ serviceName: 'Server A' }] }]))
    }
    return Promise.resolve(ok([]))
  })
})

const show = (patch: Partial<AlbumQuestion> = {}) => {
  const asked = question(patch)
  return renderWithProviders(
    <>
      <AskedText question={asked} againId="again" />
      <AskedWhy question={asked} />
      <AskedAnswers question={asked} againId="again" main="primary" onAnswered={onAnswered} />
    </>,
  )
}
const press = async (name: string) => {
  fireEvent.click(await screen.findByRole('button', { name: `${name}: Night Bus` }))
  return within(await screen.findByRole('dialog'))
}

describe('the answers', () => {
  const none = { answer: null }
  const few = {
    answer: {
      question: 'q',
      editions: 1,
      edition: { id: 'e', tracks: 12, fit: 3, left: 0, missing: { count: 9, first: [] } },
    },
  }
  it.each<[string, Partial<AlbumQuestion>, boolean, string[], string | null]>([
    ['most of an edition', {}, true, ['take', 'own', 'again'], 'take'],
    ['little of an edition', few, true, ['again', 'take', 'own'], 'again'],
    ['little of it, and nobody to look', few, false, ['take', 'own', 'again'], 'take'],
    ['own files with little of it', { ...few, came: 'own' }, true, ['own', 'take'], 'own'],
    [
      'own files that are nothing',
      { ...none, came: 'own', code: 'wrong_album' },
      true,
      ['own'],
      'own',
    ],
    ['nothing to take', { ...none, code: 'unreadable' }, true, ['again', 'own'], 'again'],
    [
      'nothing to take, and nobody to look',
      { ...none, code: 'unreadable' },
      false,
      ['own', 'again'],
      'own',
    ],
    ['old files in the way', IN_THE_WAY, true, ['take', 'again'], 'take'],
    ['old files and own ones', { ...IN_THE_WAY, came: 'own' }, true, ['take'], 'take'],
    [
      'old files that cannot be replaced',
      { ...none, code: 'unknown_files' },
      true,
      ['again'],
      'again',
    ],
    ['the same with own files', { ...none, code: 'unknown_files', came: 'own' }, true, [], null],
    ['no edition at all', { ...none, needs: 'add_edition' }, true, ['again'], null],
    [
      'a name in the way of own files',
      { ...none, needs: 'rename_file', came: 'own' },
      true,
      [],
      null,
    ],
  ])('are only those there are, the suggested one first: %s', (_, patch, looks, offered, first) => {
    expect(answersTo(question(patch), looks)).toMatchObject({ offered, suggested: first })
  })

  const kinds: Partial<AlbumQuestion>[] = [
    {},
    { came: 'own' },
    { came: 'revived' },
    { came: 'taken' },
    { service: null },
  ]
  it.each(['en', 'de'])('have a sentence for each, without a code (%s)', async (lng) => {
    onTestFinished(async () => void (await i18n.changeLanguage('en')))
    await i18n.changeLanguage(lng)
    for (const [code, needs = 'answer'] of [
      ['no_editions', 'add_edition'],
      ['library_unreadable', 'check_music_file'],
      ['name_taken', 'rename_file'],
      ['other_edition'],
      ['wrong_album'],
      ['incomplete'],
      ['new_code'],
    ] as const) {
      for (const patch of kinds) {
        const view = show({ code, needs, answer: null, available: true, ...patch })
        const text = view.container.textContent ?? ''
        expect(text).not.toMatch(/_|\{\{|decisions\.|undefined|null|ß/)
        view.unmount()
      }
    }
  })
})

describe('old files in the way', () => {
  it('can stay, with the words and the undo of the Inbox', async () => {
    undo.showUndoToast.mockReset()
    api.POST.mockResolvedValue(
      ok({
        results: [{ acquisitionId: 5, result: 'taken' }],
        undo: { id: 'u-1', seconds: 10 },
      }),
    )
    show(IN_THE_WAY)
    const labels = (await screen.findAllByRole('button', { name: /: Night Bus$/ })).map((b) =>
      b.getAttribute('aria-label')?.replace(': Night Bus', ''),
    )
    expect(labels).toEqual(['Take the new ones', 'Keep the old ones', 'Get it again'])
    fireEvent.click(screen.getByRole('button', { name: 'Keep the old ones: Night Bus' }))
    await waitFor(() => expect(onAnswered).toHaveBeenCalledOnce())
    expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/sorting/answers', {
      body: { answers: [{ answer: 'keep_old', acquisitionId: 5, question: 'q2' }] },
    })
    expect(undo.showUndoToast.mock.calls[0]?.[0].message).toBe(
      'The old files stay for “Night Bus”.',
    )
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('says beside the answers why they could not stay', async () => {
    api.POST.mockResolvedValue(
      ok({
        results: [{ acquisitionId: 5, result: 'impossible', code: 'sorting.no_old_files' }],
      }),
    )
    const { client } = show(IN_THE_WAY)
    client.setQueryData(ATTENTION_KEY, {
      items: [{ id: 'album-question:5', albumQuestion: question(IN_THE_WAY) }],
    })
    fireEvent.click(await screen.findByRole('button', { name: 'Keep the old ones: Night Bus' }))
    expect(await screen.findByRole('alert')).toBeTruthy()
    expect(onAnswered).not.toHaveBeenCalled()
  })
})

describe('"Take as is"', () => {
  it('begins with the likeliest edition and says what is missing and left', async () => {
    api.PUT.mockResolvedValue(ok(undefined))
    show()
    expect(screen.getByText('Suggestion: take it as is. 10 of 12 tracks have a file.')).toBeTruthy()
    const dialog = await press('Take as is')
    const likely = (await dialog.findByRole('radio', { name: /2017/ })) as HTMLInputElement
    expect(likely.checked).toBe(true)
    expect(dialog.getByText('Missing then: Eleven, Twelve')).toBeTruthy()
    expect(dialog.getByText(/stay in the incoming folder: bonus.flac/)).toBeTruthy()
    expect(dialog.queryByText(/go to the bin/)).toBeNull()
    fireEvent.click(dialog.getByRole('radio', { name: /2018/ }))
    expect(api.PUT).not.toHaveBeenCalled()
    fireEvent.click(dialog.getByRole('button', { name: 'Take as is' }))
    await waitFor(() => expect(onAnswered).toHaveBeenCalled())
    expect(api.PUT).toHaveBeenCalledWith('/api/v1/admin/acquisitions/{id}/sorting/edition', {
      params: { path: { id: 5 } },
      body: { question: 'q1', edition: 'e-2018' },
    })
  })

  it('says of an album that is there what goes for it', async () => {
    show({ available: true })
    const dialog = await press('Take as is')
    expect(await dialog.findByText(/Files Starr put there before go to the bin/)).toBeTruthy()
    expect(await dialog.findByText(/This can be lost.*on Server A/)).toBeTruthy()
  })

  it('promises only to fill an album that is there from own files', async () => {
    show({ available: true, came: 'own', searching: true, service: null })
    const dialog = await press('Take as is')
    expect(await dialog.findByText(/Only tracks the album lacks are added/)).toBeTruthy()
    expect(dialog.getByText('The search for better files ends.')).toBeTruthy()
    expect(dialog.queryByText(/go to the bin|This can be lost|Missing then/)).toBeNull()
  })

  it('does not call an album settled that lacks tracks', async () => {
    show()
    const dialog = await press('Take as is')
    expect(await dialog.findByText(/stays wanted until the missing tracks are there/)).toBeTruthy()
    expect(dialog.queryByText(/counts as settled/)).toBeNull()
  })

  it('stays open until the server has answered', async () => {
    let answer = (_: unknown) => {}
    api.PUT.mockReturnValue(new Promise((resolve) => (answer = resolve)))
    show()
    const dialog = await press('Take as is')
    await dialog.findByRole('radio', { name: /2017/ })
    fireEvent.click(dialog.getByRole('button', { name: 'Take as is' }))
    await waitFor(() => expect(api.PUT).toHaveBeenCalled())
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' })
    expect(screen.getByRole('dialog')).toBeTruthy()
    answer(fail('sorting.outdated', 409))
    expect(await dialog.findByRole('alert')).toBeTruthy()
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  })

  it('names every old file before any goes', async () => {
    sorting = OLD
    api.POST.mockResolvedValue(ok(undefined))
    show(IN_THE_WAY)
    const dialog = await press('Take the new ones')
    const list = await dialog.findByRole('list', { name: /2 files go, from The Placeholders/ })
    expect(
      within(list)
        .getAllByRole('listitem')
        .map((li) => li.textContent),
    ).toEqual(['a.mp3', 'cover.jpg'])
    fireEvent.click(dialog.getByRole('button', { name: 'Replace old files' }))
    await waitFor(() => expect(onAnswered).toHaveBeenCalled())
    expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/acquisitions/{id}/sorting/replace', {
      params: { path: { id: 5 } },
      body: { question: 'q2' },
    })
  })

  it('shows what is asked now when the question has changed, and only then answers', async () => {
    api.PUT.mockResolvedValueOnce(fail('sorting.outdated', 409))
    show()
    const dialog = await press('Take as is')
    await dialog.findByRole('radio', { name: /2017/ })
    sorting = { ...EDITIONS, id: 'q9', candidates: [candidate('e-2020', '2020', 12)] }
    fireEvent.click(dialog.getByRole('button', { name: 'Take as is' }))
    expect((await dialog.findByRole('alert')).textContent).toMatch(/asks something else by now/)
    expect(onAnswered).not.toHaveBeenCalled()
    expect(dialog.getByRole('radio', { name: /2017/ })).toBeTruthy()
    fireEvent.click(dialog.getByRole('button', { name: 'Look again' }))
    expect(await dialog.findByRole('radio', { name: /2020/ })).toBeTruthy()
    api.PUT.mockResolvedValue(ok(undefined))
    fireEvent.click(dialog.getByRole('button', { name: 'Take as is' }))
    await waitFor(() => expect(onAnswered).toHaveBeenCalled())
    expect(api.PUT.mock.lastCall?.[1].body).toEqual({ question: 'q9', edition: 'e-2020' })
  })

  it('cannot be confirmed when nothing is asked any more', async () => {
    sorting = null
    show()
    const dialog = await press('Take as is')
    expect((await dialog.findByRole('alert')).textContent).toMatch(/nothing any more/)
    const confirm = dialog.getByRole('button', { name: 'Take as is' }) as HTMLButtonElement
    expect(confirm.disabled).toBe(true)
  })

  it('says that a paused sorter does nothing yet', async () => {
    services = [ADAPTER, { ...SORTER, state: 'paused' }]
    show()
    const dialog = await press('Take as is')
    expect(await dialog.findByText(/The sorter is paused/)).toBeTruthy()
  })
})

/** As the opened request shows it. */
const open = (patch: Partial<AlbumQuestion> = {}) =>
  renderWithProviders(<QuestionBlock question={question(patch)} onAnswered={onAnswered} />)
const described = (button: HTMLElement) =>
  document.getElementById(button.getAttribute('aria-describedby') ?? '')?.textContent

describe('"Get it again"', () => {
  const AGAIN = 'Get it again: Night Bus'

  it('is given at once and can be undone, with what comes of it said before', async () => {
    undo.showUndoToast.mockReset()
    api.POST.mockResolvedValue(
      ok({
        results: [{ acquisitionId: 5, result: 'taken' }],
        undo: { id: 'u-1', seconds: 10 },
      }),
    )
    show()
    const again = screen.getByRole('button', { name: AGAIN })
    expect(described(again)).toBe(
      'Get it again: What came goes back, and your services look once more.',
    )
    fireEvent.click(again)
    await waitFor(() => expect(onAnswered).toHaveBeenCalledOnce())
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/sorting/answers', {
      body: { answers: [{ answer: 'again', acquisitionId: 5, delivery: 3 }] },
    })
    expect(undo.showUndoToast.mock.calls[0]?.[0].message).toBe('“Night Bus” is fetched again.')
  })

  it('promises no search where nobody looks', async () => {
    services = [{ ...ADAPTER, state: 'paused' }, SORTER]
    show()
    expect(
      await screen.findByText(/none of your services looks for the album right now/),
    ).toBeTruthy()
    expect(screen.queryByText(/services look once more/)).toBeNull()
  })

  it('goes on with the search while better files are wanted', () => {
    show({ available: true, searching: true })
    expect(screen.getByText(/the search for better files goes on/)).toBeTruthy()
  })

  it('is "Send it back" for an album that is there and nobody wants better', () => {
    show({ ...IN_THE_WAY, available: true, came: 'taken' })
    expect(screen.queryByRole('button', { name: AGAIN })).toBeNull()
    expect(screen.getByRole('button', { name: 'Send it back: Night Bus' })).toBeTruthy()
    expect(
      screen.getByText('Send it back: What came goes back, and nobody looks for other files.'),
    ).toBeTruthy()
    expect(screen.queryByText(/search for better files goes on/)).toBeNull()
  })

  it('promises nothing either where better files are wanted and nobody looks', async () => {
    services = [SORTER]
    show({ available: true, searching: true })
    expect(
      await screen.findByText(/none of your services looks for better files right now/),
    ).toBeTruthy()
  })

  it('has everything that comes of it under "Why?"', async () => {
    open()
    const all = 'The same files are not taken for this album again.'
    expect(screen.queryByText(all)).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Why? Night Bus' }))
    const list = screen.getByRole('list', { name: 'Get it again: What happens then' })
    expect(
      within(list)
        .getAllByRole('listitem')
        .map((li) => li.textContent),
    ).toEqual([
      'What came goes back. Files in your music folder stay as they are.',
      'The request is open again, and your services look once more. Nobody gets a message.',
      all,
    ])
  })

  it('says nothing of it where it is no answer', () => {
    open({ came: 'own', service: null })
    fireEvent.click(screen.getByRole('button', { name: 'Why? Night Bus' }))
    expect(screen.queryByText(/What happens then/)).toBeNull()
  })
})

describe('an album the sorter gave up', () => {
  const RETRY = 'Sort Night Bus again'
  const names = () =>
    screen.getAllByRole('button').map((b) => b.getAttribute('aria-label') ?? b.textContent)
  const gold = () =>
    screen
      .getAllByRole('button')
      .filter((b) => b.className.includes('bg-polaris'))
      .map((b) => b.getAttribute('aria-label'))

  it('can be tried again first, where the admin had to do something by hand', async () => {
    api.POST.mockResolvedValue(ok({ albums: 1 }))
    open({ code: 'no_editions', needs: 'add_edition', answer: null, retry: true })
    expect(names().slice(0, 2)).toEqual([RETRY, 'Get it again: Night Bus'])
    expect(gold()).toEqual([RETRY])
    fireEvent.click(screen.getByRole('button', { name: RETRY }))
    await waitFor(() => expect(onAnswered).toHaveBeenCalledOnce())
    expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/sorting/retry', {
      body: { acquisitionId: 5 },
    })
  })

  it('leaves the gold to what Starr suggests', () => {
    open({ code: 'unreadable', answer: null, retry: true })
    expect(gold()).toEqual(['Get it again: Night Bus'])
    expect(names()).toContain(RETRY)
  })

  it('has no such button while the sorter only asks', () => {
    open({ code: 'no_editions', needs: 'add_edition', answer: null })
    expect(screen.queryByRole('button', { name: RETRY })).toBeNull()
  })
})

describe('"Use my files"', () => {
  it('names the folder and the mark, and sends nothing', async () => {
    show()
    const dialog = await press('Use my files')
    expect(dialog.getByText('incoming/own/5/')).toBeTruthy()
    expect(dialog.getByText('touch incoming/own/5/.done')).toBeTruthy()
    expect(dialog.getByRole('button', { name: 'Copy the folder' })).toBeTruthy()
    fireEvent.click(dialog.getAllByRole('button', { name: 'Close' })[0]!)
    expect(api.POST).not.toHaveBeenCalled()
    expect(onAnswered).not.toHaveBeenCalled()
  })

  it('says of files that are there already how to try again', async () => {
    show({ came: 'own', service: null })
    const dialog = await press('Use my files')
    expect(dialog.getByText('rm incoming/own/5/.done; touch incoming/own/5/.done')).toBeTruthy()
  })
})

it('says whose files are another album, and that an admin wanted them', () => {
  const { unmount } = show({ code: 'wrong_album', answer: null })
  expect(screen.getByText('The files are another album.')).toBeTruthy()
  unmount()
  show({ ...IN_THE_WAY, came: 'taken' })
  expect(screen.getByText(/An admin wants files after all/)).toBeTruthy()
  expect(screen.queryByText(/None of your services had anything better/)).toBeNull()
})

it('keeps the words of the sorter behind "Why?"', async () => {
  show({ requestId: null })
  expect(screen.queryByText('raw words')).toBeNull()
  fireEvent.click(screen.getByRole('button', { name: 'Why? Night Bus' }))
  expect(await screen.findByText('Technical details')).toBeTruthy()
})
