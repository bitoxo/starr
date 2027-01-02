import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { CATEGORY_FLOWS, ok, renderWithProviders } from '@/test/render'
import { setWidth } from '@/test/width'

import InvitationsPage from './InvitationsPage'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

function invitation(id: number, extra: object = {}) {
  return {
    id,
    state: 'pending',
    createdAt: `2026-11-0${id}T08:00:00Z`,
    createdBy: 'lena',
    expiresAt: '2026-11-14T08:00:00Z',
    presetEntitlements: [],
    presetAccounts: [],
    presetArtistCount: 0,
    ...extra,
  }
}

describe('Invitations', () => {
  beforeEach(() => vi.resetAllMocks())

  it('tells invitations apart by created date and hides the expiry once revoked', async () => {
    api.GET.mockResolvedValue(
      ok([
        invitation(1, { state: 'revoked', revokedAt: '2026-11-02T09:00:00Z' }),
        invitation(3, { presetEmail: 'dora@example.org' }),
      ]),
    )
    renderWithProviders(<InvitationsPage />, { path: '/admin/people/invitations' })
    const revoked = (await screen.findByText('Revoked Nov 2, 2026')).closest('tr') as HTMLElement
    expect(within(revoked).getByText('Nov 1, 2026')).toBeTruthy()
    expect(within(revoked).queryByRole('button', { name: /Revoke/ })).toBeNull()
    const open = screen.getByText('dora@example.org').closest('tr') as HTMLElement
    expect(within(open).getByText('Nov 3, 2026')).toBeTruthy()
  })

  it.each([390, 768, 1024])('shows each value once at %i px', async (width) => {
    setWidth(width)
    api.GET.mockResolvedValue(ok([invitation(3, { presetEmail: 'dora@example.org' })]))
    renderWithProviders(<InvitationsPage />, { path: '/admin/people/invitations' })
    const row = (await screen.findByText('dora@example.org')).closest('tr') as HTMLElement
    const heads = screen.getAllByRole('columnheader').map((h) => h.textContent)
    expect(heads.includes('Created')).toBe(width !== 768)
    expect(within(row).getAllByText(/Nov 3, 2026/)).toHaveLength(1)
    expect(within(row).queryAllByText('Created Nov 3, 2026')).toHaveLength(width === 768 ? 1 : 0)
  })

  it('asks before revoking', async () => {
    api.GET.mockResolvedValue(ok([invitation(3, { presetUsername: 'dora' })]))
    api.POST.mockResolvedValue(ok(invitation(3, { state: 'revoked' })))
    renderWithProviders(<InvitationsPage />, { path: '/admin/people/invitations' })
    fireEvent.click(await screen.findByRole('button', { name: 'Revoke the invitation for dora' }))
    expect(api.POST).not.toHaveBeenCalled()
    const dialog = await screen.findByRole('alertdialog')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Revoke' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/invitations/{id}/revoke', {
        params: { path: { id: 3 } },
      }),
    )
  })

  it('still warns when only categories without requests are switched on', async () => {
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(ok(path === '/api/v1/categories' ? CATEGORY_FLOWS : [])),
    )
    renderWithProviders(<InvitationsPage />, { path: '/admin/people/invitations' })
    fireEvent.click((await screen.findAllByRole('button', { name: 'Create invitation' }))[0])
    const dialog = await screen.findByRole('dialog')
    const warning = /No category is switched on/
    expect(within(dialog).getByText(warning)).toBeTruthy()
    fireEvent.click(within(dialog).getByRole('switch', { name: 'Podcasts enabled' }))
    expect(within(dialog).getByText(warning)).toBeTruthy()
    fireEvent.click(within(dialog).getByRole('switch', { name: 'Movies enabled' }))
    await waitFor(() => expect(within(dialog).queryByText(warning)).toBeNull())
  })

  it('says how many artists an invitation follows', async () => {
    api.GET.mockResolvedValue(
      ok([
        invitation(1, { presetUsername: 'dora', presetArtistCount: 40 }),
        invitation(3, { presetUsername: 'emil' }),
      ]),
    )
    renderWithProviders(<InvitationsPage />, { path: '/admin/people/invitations' })
    const dora = (await screen.findByText('dora')).closest('tr') as HTMLElement
    expect(within(dora).getByText('follows 40 artists')).toBeTruthy()
    const emil = screen.getByText('emil').closest('tr') as HTMLElement
    expect(within(emil).queryByText(/follows/)).toBeNull()
  })
})

describe('Artists to follow from the start', () => {
  const A = 'a74b1b7f-71a5-4011-9441-d0b5e4122711'
  const B = '0f0e0d0c-0b0a-4908-8706-050403020100'
  const PASTE = 'Artist links or IDs'
  const SEARCH = 'Search artists'

  beforeEach(() => {
    vi.resetAllMocks()
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(
        path === '/api/v1/catalog/artists'
          ? ok([{ id: A, name: 'Artist A', disambiguation: 'a band' }])
          : ok(path === '/api/v1/categories' ? CATEGORY_FLOWS : []),
      ),
    )
    api.POST.mockResolvedValue(
      ok(
        {
          invitation: invitation(9),
          link: { url: '/invite/x', expiresAt: '2026-11-14T08:00:00Z' },
        },
        201,
      ),
    )
  })

  async function openDialog(music = true) {
    renderWithProviders(<InvitationsPage />, { path: '/admin/people/invitations' })
    fireEvent.click((await screen.findAllByRole('button', { name: 'Create invitation' }))[0])
    const dialog = within(await screen.findByRole('dialog'))
    if (music) fireEvent.click(dialog.getByRole('switch', { name: 'Music enabled' }))
    return dialog
  }
  type Dialog = Awaited<ReturnType<typeof openDialog>>
  const paste = (dialog: Dialog, value: string) =>
    fireEvent.change(dialog.getByLabelText(PASTE), { target: { value } })
  const submit = (dialog: Dialog) =>
    fireEvent.click(dialog.getByRole('button', { name: 'Create link' }))
  const sentArtists = () => api.POST.mock.calls[0][1].body.artists

  it('is offered only with music, and sends nothing without it', async () => {
    const dialog = await openDialog(false)
    expect(dialog.queryByLabelText(PASTE)).toBeNull()
    const music = dialog.getByRole('switch', { name: 'Music enabled' })
    fireEvent.click(music)
    paste(dialog, A)
    fireEvent.click(music)
    expect(dialog.queryByLabelText(PASTE)).toBeNull()
    submit(dialog)
    await waitFor(() => expect(api.POST).toHaveBeenCalled())
    expect(sentArtists()).toEqual([])
  })

  it('sends artists picked by search and pasted, each once', async () => {
    const dialog = await openDialog()
    fireEvent.change(dialog.getByLabelText(SEARCH), { target: { value: 'artist a' } })
    fireEvent.click(await dialog.findByRole('button', { name: 'Add Artist A (a band)' }))
    expect(dialog.getByRole('button', { name: 'Remove Artist A (a band)' })).toBeTruthy()
    paste(dialog, `https://musicbrainz.org/artist/${A}\n${B}\n${B}`)
    expect(dialog.getByText('2 of at most 100 artists')).toBeTruthy()
    submit(dialog)
    await waitFor(() => expect(api.POST).toHaveBeenCalled())
    expect(sentArtists()).toEqual([{ id: A, name: 'Artist A' }, { id: B }])
  })

  it('takes a picked artist out again', async () => {
    const dialog = await openDialog()
    fireEvent.change(dialog.getByLabelText(SEARCH), { target: { value: 'artist a' } })
    fireEvent.click(await dialog.findByRole('button', { name: 'Add Artist A (a band)' }))
    fireEvent.click(dialog.getByRole('button', { name: 'Remove Artist A (a band)' }))
    expect(document.activeElement).toBe(dialog.getByLabelText(SEARCH))
    submit(dialog)
    await waitFor(() => expect(api.POST).toHaveBeenCalled())
    expect(sentArtists()).toEqual([])
  })

  it('names lines that are no artist and waits until they are fixed', async () => {
    const dialog = await openDialog()
    paste(dialog, `${A}\nSome Band`)
    expect(dialog.getByText(/Not an artist link or ID/).textContent).toContain('Some Band')
    submit(dialog)
    await waitFor(() => expect(document.activeElement).toBe(dialog.getByLabelText(PASTE)))
    expect(api.POST).not.toHaveBeenCalled()
    paste(dialog, A)
    expect(dialog.queryByText(/Not an artist link or ID/)).toBeNull()
    submit(dialog)
    await waitFor(() => expect(api.POST).toHaveBeenCalled())
    expect(sentArtists()).toEqual([{ id: A }])
  })

  it('refuses more than 100 artists', async () => {
    const dialog = await openDialog()
    const ids = Array.from(
      { length: 101 },
      (_, n) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`,
    )
    paste(dialog, ids.join('\n'))
    expect(
      dialog.getByText('101 artists: that is more than the 100 an invitation can carry.'),
    ).toBeTruthy()
    submit(dialog)
    await waitFor(() => expect(document.activeElement).toBe(dialog.getByLabelText(PASTE)))
    expect(api.POST).not.toHaveBeenCalled()
  })

  it('searches on Enter without sending the form', async () => {
    const dialog = await openDialog()
    const search = dialog.getByLabelText(SEARCH)
    fireEvent.change(search, { target: { value: 'artist a' } })
    expect(fireEvent.keyDown(search, { key: 'Enter' })).toBe(false)
  })
})
