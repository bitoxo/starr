import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import type { ReactNode } from 'react'
import { Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import {
  ALEX,
  JELLYFIN,
  MATRIX,
  NAVIDROME,
  SAM,
  WATCHED,
  foreign,
  jellyfin,
  linked,
  matrixOf,
  navidrome,
  undecided,
} from '@/test/accountWrites'
import { docsLinks } from '@/test/docs'
import { fail, nothingAt, ok, renderWithProviders } from '@/test/render'

import AccountsPage from './AccountsPage'
import CategoriesPage from './CategoriesPage'
import InvitationsPage from './InvitationsPage'
import MemberDetailPage from './MemberDetailPage'

const api = vi.hoisted(() => ({
  GET: vi.fn(),
  POST: vi.fn(),
  PUT: vi.fn(),
  PATCH: vi.fn(),
  DELETE: vi.fn(),
}))
vi.mock('@/api/client', () => ({ api }))

/** What each path answers; a test replaces what it is about. */
let answers: Record<string, unknown>

const ACCOUNT = {
  enabled: true,
  privileged: false,
  lockedByService: false,
  lockedByStarr: false,
  serviceUser: false,
  missingRuns: 0,
}
const FOREIGN = {
  serviceId: 0,
  accounts: [{ ...ACCOUNT, remoteId: 'r-old', username: 'old-friend' }],
}

beforeEach(() => {
  vi.resetAllMocks()
  answers = {
    '/api/v1/categories': WATCHED,
    '/api/v1/services': [jellyfin(), navidrome()],
    '/api/v1/service-types': ['jellyfin', 'navidrome'].map((typeId) => ({
      typeId,
      displayName: typeId,
      capabilities: ['accounts', 'libraries'],
      categories: ['movies', 'series', 'music'],
    })),
    '/api/v1/accounts/matrix': MATRIX,
    '/api/v1/members': [ALEX, SAM],
    '/api/v1/members/{id}': { ...ALEX, sessions: [], quotas: [], adultSince: null },
    '/api/v1/services/{id}/accounts': FOREIGN,
    '/api/v1/services/{id}/libraries': {
      libraries: ['Films', 'Kids'].map((name) => ({
        id: `lib-${name}`,
        name,
        content: 'movies',
        category: 'movies',
      })),
      listedAt: '2026-11-01T12:00:00Z',
    },
    '/api/v1/auth/me': {
      kind: 'admin',
      id: 1,
      username: 'root',
      displayName: 'Root',
      totpEnabled: true,
    },
  }
  api.GET.mockImplementation((path: string) =>
    Promise.resolve(
      answers[path] === null ? fail('internal', 500) : ok(answers[path] ?? nothingAt(path)),
    ),
  )
  for (const write of [api.POST, api.PUT, api.PATCH, api.DELETE]) {
    write.mockResolvedValue(ok(WATCHED[0]))
  }
})

const at = (pattern: string, element: ReactNode, path: string) =>
  renderWithProviders(
    <Routes>
      <Route path={pattern} element={element} />
    </Routes>,
    { path },
  )

const PAUSE_FIRST = /select “Pause writes” for the server under People → Accounts/
const RANDOM = /sets a random password. The old password of a linked account is gone for good/

describe('switching a category off', () => {
  async function ask(category: string, name: string) {
    at(
      '/admin/media/categories/:category',
      <CategoriesPage />,
      `/admin/media/categories/${category}`,
    )
    fireEvent.click(await screen.findByRole('switch', { name: `Offer ${name} to members` }))
    return screen.findByRole('alertdialog', { name: `Switch ${name} off?` })
  }

  it('says how many accounts change on a live server, and how to look first', async () => {
    const dialog = await ask('movies', 'Movies')
    expect(await within(dialog).findByText(/^Jellyfin: 1 account is disabled/)).toBeTruthy()
    expect(within(dialog).getByText(/^Jellyfin: 1 account keeps only the libraries/)).toBeTruthy()
    expect(within(dialog).getByText(PAUSE_FIRST)).toBeTruthy()
    expect(docsLinks(dialog)).toEqual(['/accounts/#pause-and-resume'])
    // Only where the server has no off switch.
    expect(within(dialog).queryByText(RANDOM)).toBeNull()
    expect(within(dialog).queryByText(/brings everything back/)).toBeNull()
  })

  it('says that Navidrome loses the old password', async () => {
    const dialog = await ask('music', 'Music')
    expect(await within(dialog).findByText(/^Navidrome: 1 account is disabled/)).toBeTruthy()
    expect(within(dialog).getByText(RANDOM)).toBeTruthy()
  })

  it.each([
    ['plan only', navidrome('planOnly'), /not live there/],
    ['paused', navidrome('paused'), /waits in the plan until you resume/],
    ['too old', navidrome('live', 'version_unsupported'), /older than Starr supports/],
  ])('says that nothing changes now on a server that is %s', async (_, server, text) => {
    answers['/api/v1/services'] = [jellyfin(), server]
    const dialog = await ask('music', 'Music')
    expect((await within(dialog).findByText(text)).textContent).toMatch(
      /^Navidrome: no account changes now/,
    )
    expect(within(dialog).queryByText(PAUSE_FIRST)).toBeNull()
    expect(within(dialog).queryByText(RANDOM)).toBeNull()
  })

  it('warns without numbers when the accounts cannot be read', async () => {
    answers['/api/v1/accounts/matrix'] = null
    const dialog = await ask('music', 'Music')
    expect(await within(dialog).findByText(/^Navidrome: accounts can lose libraries/)).toBeTruthy()
    expect(within(dialog).getByText(RANDOM)).toBeTruthy()
  })

  it('warns when it cannot tell which servers are live', async () => {
    answers['/api/v1/services'] = null
    const dialog = await ask('music', 'Music')
    expect(
      await within(dialog).findByText(/cannot check your media servers right now/),
    ).toBeTruthy()
  })

  it('says that a plan with many changes normally waits for the admin', async () => {
    const many = Array.from({ length: 6 }, (_, i) => ({ ...SAM, id: 100 + i, username: `m${i}` }))
    answers['/api/v1/members'] = many
    answers['/api/v1/accounts/matrix'] = matrixOf(
      ...many.map((m): [typeof SAM, object[]] => [m, [linked(JELLYFIN, m.username)]]),
    )
    const dialog = await ask('movies', 'Movies')
    expect(await within(dialog).findByText(/^Jellyfin: 6 accounts are disabled/)).toBeTruthy()
    expect(within(dialog).getByText(/more than 5 changes at once/)).toBeTruthy()
  })

  it('stays as short as before when no account changes', async () => {
    const dialog = await ask('podcasts', 'Podcasts')
    await waitFor(() => expect(api.GET).toHaveBeenCalledWith('/api/v1/accounts/matrix'))
    expect(within(dialog).queryByText('Accounts on your media servers')).toBeNull()
  })
})

describe('changing what a category uses on a server', () => {
  const open = (category: string) =>
    at(
      '/admin/media/categories/:category',
      <CategoriesPage />,
      `/admin/media/categories/${category}`,
    )

  it('names the accounts that lose libraries when a server is removed', async () => {
    open('movies')
    fireEvent.click(
      await screen.findByRole('button', { name: 'Remove Jellyfin from this category' }),
    )
    const dialog = await screen.findByRole('alertdialog')
    expect(await within(dialog).findByText(/^Jellyfin: 1 account is disabled/)).toBeTruthy()
    expect(within(dialog).getByText(PAUSE_FIRST)).toBeTruthy()
  })

  it('says that accounts stay when no category uses the server any more', async () => {
    open('music')
    fireEvent.click(
      await screen.findByRole('button', { name: 'Remove Navidrome from this category' }),
    )
    const dialog = await screen.findByRole('alertdialog')
    expect(await within(dialog).findByText(/^Navidrome: accounts stay as they are/)).toBeTruthy()
    expect(within(dialog).queryByText(PAUSE_FIRST)).toBeNull()
    expect(within(dialog).queryByText(RANDOM)).toBeNull()
  })

  it('counts the accounts that lose a library only once one is unticked', async () => {
    open('movies')
    fireEvent.click(await screen.findByRole('button', { name: 'Choose libraries' }))
    const dialog = await screen.findByRole('dialog')
    const kids = await within(dialog).findByRole('checkbox', { name: /Kids/ })
    expect(within(dialog).queryByText('Accounts on your media servers')).toBeNull()
    fireEvent.click(kids)
    expect(
      await within(dialog).findByText(/^Jellyfin: 2 accounts then see only the libraries chosen/),
    ).toBeTruthy()
    fireEvent.click(kids)
    expect(within(dialog).queryByText('Accounts on your media servers')).toBeNull()
  })
})

describe('adding a server to “Open in” that no category uses', () => {
  beforeEach(() => {
    answers['/api/v1/categories'] = WATCHED.map((c) =>
      c.category === 'music' ? { ...c, consumers: [] } : c,
    )
    answers['/api/v1/services/{id}/accounts'] = {
      serviceId: NAVIDROME,
      accounts: [foreign(ALEX), foreign(SAM)],
    }
  })

  async function choose() {
    at(
      '/admin/media/categories/:category',
      <CategoriesPage />,
      '/admin/media/categories/music?section=services',
    )
    fireEvent.change(await screen.findByRole('combobox', { name: 'Add a media server' }), {
      target: { value: String(NAVIDROME) },
    })
  }

  it('says who is disabled before the server is added, and that there is no plan yet', async () => {
    await choose()
    expect(
      await screen.findByText(/^Navidrome: 1 account is disabled. Its member has no category/),
    ).toBeTruthy()
    expect(screen.getByText(RANDOM)).toBeTruthy()
    expect(screen.getByText(/^No category uses this server right now/)).toBeTruthy()
    // The server is not under Accounts yet: its writes cannot be paused there.
    expect(screen.queryByText(PAUSE_FIRST)).toBeNull()
    expect(docsLinks()).toContain('/accounts/#when-starr-waits-for-your-approval')
    expect(api.POST).not.toHaveBeenCalled()
  })

  it('says nothing where no account changes', async () => {
    answers['/api/v1/services/{id}/accounts'] = { accounts: [foreign(ALEX)] }
    await choose()
    await waitFor(() => expect(api.GET).toHaveBeenCalledWith('/api/v1/members', expect.anything()))
    expect(screen.queryByText('Accounts on your media servers')).toBeNull()
  })

  it('says that nothing changes now where account writes are not live', async () => {
    answers['/api/v1/services'] = [jellyfin(), navidrome('paused')]
    await choose()
    expect(await screen.findByText(/^Navidrome: no account changes now/)).toBeTruthy()
    expect(screen.queryByText(/^No category uses this server right now/)).toBeNull()
  })

  it('warns without numbers when the accounts cannot be read', async () => {
    answers['/api/v1/services/{id}/accounts'] = null
    await choose()
    expect(await screen.findByText(/^Navidrome: accounts can lose libraries/)).toBeTruthy()
  })

  it('names the accounts again when the first libraries are chosen', async () => {
    answers['/api/v1/categories'] = WATCHED.map((c) =>
      c.category === 'music'
        ? { ...c, consumers: c.consumers.map((r) => ({ ...r, libraries: [] })) }
        : c,
    )
    answers['/api/v1/services/{id}/libraries'] = {
      libraries: [{ id: 'lib-Songs', name: 'Songs', content: 'music', category: null }],
    }
    at(
      '/admin/media/categories/:category',
      <CategoriesPage />,
      '/admin/media/categories/music?section=services',
    )
    fireEvent.click(await screen.findByRole('button', { name: 'Choose libraries' }))
    const dialog = await screen.findByRole('dialog')
    fireEvent.click(await within(dialog).findByRole('checkbox', { name: /Songs/ }))
    expect(
      await within(dialog).findByText(/^Navidrome: 1 account then sees only the libraries chosen/),
    ).toBeTruthy()
  })
})

describe('taking a category from a member', () => {
  async function turnOff(...names: string[]) {
    at('/admin/people/members/:id', <MemberDetailPage />, '/admin/people/members/7')
    for (const name of names) {
      fireEvent.click(await screen.findByRole('switch', { name: `${name} enabled` }))
    }
    return screen.getByRole('button', { name: 'Save entitlements' })
  }

  it('warns before saving and asks once a live server is affected', async () => {
    const save = await turnOff('Series', 'Music')
    expect(
      await screen.findByText(/^Jellyfin: the account of Alex keeps only the libraries/),
    ).toBeTruthy()
    expect(screen.getByText(/^Navidrome: the account of Alex is disabled/)).toBeTruthy()
    expect(screen.getByText(RANDOM)).toBeTruthy()
    fireEvent.click(save)
    const dialog = await screen.findByRole('alertdialog')
    expect(within(dialog).getByText(/^Navidrome: the account of Alex is disabled/)).toBeTruthy()
    expect(api.PUT).not.toHaveBeenCalled()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Save entitlements' }))
    await waitFor(() => expect(api.PUT).toHaveBeenCalledTimes(1))
  })

  it('saves at once, saying so, where account writes are not live', async () => {
    answers['/api/v1/services'] = [jellyfin(), navidrome('paused')]
    const save = await turnOff('Music')
    expect(await screen.findByText(/^Navidrome: no account changes now/)).toBeTruthy()
    fireEvent.click(save)
    await waitFor(() => expect(api.PUT).toHaveBeenCalledTimes(1))
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('asks when it cannot tell which servers are live', async () => {
    answers['/api/v1/services'] = null
    const save = await turnOff('Music')
    expect(screen.getByText(/cannot check your media servers right now/)).toBeTruthy()
    fireEvent.click(save)
    expect(await screen.findByRole('alertdialog')).toBeTruthy()
    expect(api.PUT).not.toHaveBeenCalled()
  })

  it('saves at once when something is added', async () => {
    const save = await turnOff('Podcasts')
    fireEvent.click(save)
    await waitFor(() => expect(api.PUT).toHaveBeenCalledTimes(1))
    expect(screen.queryByText('Accounts on your media servers')).toBeNull()
  })
})

describe('linking an account', () => {
  const suggestion = (serviceId: number, name: string) =>
    undecided(serviceId, { suggestion: { remoteId: `r-${name}`, username: name } })

  async function row(name: string) {
    renderWithProviders(<AccountsPage />, { path: '/admin/media/accounts' })
    const table = await screen.findByRole('table')
    return within(table).getByRole('link', { name }).closest('tr') as HTMLElement
  }

  async function choose(name: string, server: string, item: string) {
    const button = within(await row(name)).getByRole('button', {
      name: `Decide for ${name.toLowerCase()} in ${server}`,
    })
    // Radix opens its menu on pointerdown or a key, not on click.
    fireEvent.keyDown(button, { key: 'Enter' })
    fireEvent.click(await screen.findByRole('menuitem', { name: item }))
  }

  beforeEach(() => {
    answers['/api/v1/accounts/matrix'] = matrixOf(
      [ALEX, [suggestion(JELLYFIN, 'alex'), linked(NAVIDROME, 'alex')]],
      [SAM, [linked(JELLYFIN, 'sam'), suggestion(NAVIDROME, 'sam')]],
    )
    // Signed in again a moment ago: no question in between.
    answers['/api/v1/auth/me'] = {
      ...(answers['/api/v1/auth/me'] as object),
      elevatedUntil: new Date(Date.now() + 240_000).toISOString(),
    }
  })

  it('says which libraries are left before it links a suggestion on a live server', async () => {
    await choose('Alex', 'Jellyfin', 'Link “alex”')
    const dialog = await screen.findByRole('alertdialog', { name: 'Link “alex” in Jellyfin?' })
    expect(within(dialog).getByText(/Films, Kids, Shows\.$/)).toBeTruthy()
    expect(within(dialog).getByText(PAUSE_FIRST)).toBeTruthy()
    expect(api.PUT).not.toHaveBeenCalled()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Link' }))
    await waitFor(() => expect(api.PUT).toHaveBeenCalledTimes(1))
  })

  it('says that the account is disabled without a category there, password included', async () => {
    fireEvent.click(
      within(await row('Sam')).getByRole('button', {
        name: 'Confirm the suggested accounts of sam',
      }),
    )
    const dialog = await screen.findByRole('alertdialog')
    expect(within(dialog).getByText(/because sam has no category there/)).toBeTruthy()
    expect(within(dialog).getByText(RANDOM)).toBeTruthy()
    expect(api.POST).not.toHaveBeenCalled()
  })

  it('claims nothing about the categories of a member it cannot read, but still asks', async () => {
    answers['/api/v1/members'] = null
    await choose('Alex', 'Jellyfin', 'Link “alex”')
    const dialog = await screen.findByRole('alertdialog')
    expect(within(dialog).getByText(/or is disabled if there are none/)).toBeTruthy()
    expect(within(dialog).queryByText(/has no category there/)).toBeNull()
    expect(api.PUT).not.toHaveBeenCalled()
  })

  it('links a suggestion without a question while the server is plan only', async () => {
    answers['/api/v1/services'] = [jellyfin('planOnly'), navidrome('planOnly')]
    await choose('Alex', 'Jellyfin', 'Link “alex”')
    await waitFor(() => expect(api.PUT).toHaveBeenCalledTimes(1))
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it.each([
    ['live', navidrome(), /within minutes the account is disabled/],
    ['plan only', navidrome('planOnly'), /no account changes now/],
    ['paused', navidrome('paused'), /no account changes now/],
  ])('says it in the dialog that lists every account: %s', async (state, server, text) => {
    answers['/api/v1/services'] = [jellyfin(), server]
    await choose('Sam', 'Navidrome', 'Link another account…')
    const dialog = await screen.findByRole('dialog', { name: 'Link an account in Navidrome' })
    expect(within(dialog).getByText(text)).toBeTruthy()
    // It does not keep a password that is about to be lost.
    expect(within(dialog).queryByText(/keeps its password/) === null).toBe(state === 'live')
  })
})

describe('naming an account in an invitation', () => {
  async function pick() {
    renderWithProviders(<InvitationsPage />, { path: '/admin/people/invitations' })
    fireEvent.click((await screen.findAllByRole('button', { name: 'Create invitation' }))[0])
    const dialog = within(await screen.findByRole('dialog'))
    const select = await dialog.findByLabelText('Jellyfin')
    await within(select).findByRole('option', { name: 'old-friend' })
    expect(dialog.queryByText(/Jellyfin is live/)).toBeNull()
    fireEvent.change(select, { target: { value: 'r-old' } })
    return dialog
  }

  it('follows the categories of the invitation on a live server', async () => {
    const dialog = await pick()
    expect(dialog.getByText(/once they accept, the account is disabled/)).toBeTruthy()
    fireEvent.click(dialog.getByRole('switch', { name: 'Series enabled' }))
    expect(dialog.getByText(/once they accept, the account sees only.*: Shows\.$/)).toBeTruthy()
  })

  it('says that nothing changes now while the server is plan only', async () => {
    answers['/api/v1/services'] = [jellyfin('planOnly'), navidrome()]
    const dialog = await pick()
    expect(dialog.getByText(/^Jellyfin: no account changes now/)).toBeTruthy()
    expect(dialog.queryByText(PAUSE_FIRST)).toBeNull()
  })
})
