import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { fail, ok, renderWithProviders } from '@/test/render'

import AnnouncementsPage from './AnnouncementsPage'
import NewAnnouncementPage from './NewAnnouncementPage'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const sent = {
  id: 4,
  title: 'Down on Sunday',
  text: 'From 10 to 12.',
  link: 'https://status.example.org/',
  audience: { kind: 'members', members: [1, 9] },
  members: [{ id: 1, username: 'mia', displayName: 'Mia' }],
  byEmail: true,
  endsAt: null,
  recipients: 2,
  emails: 1,
  sentBy: 'lena',
  sentAt: '2026-12-20T10:00:00Z',
  takenBackBy: null,
  takenBackAt: null,
}
const categories = [
  { category: 'movies', enabled: true },
  { category: 'music', enabled: false },
  { category: 'adult', enabled: true },
]
const members = [
  { id: 1, username: 'mia', displayName: 'Mia' },
  { id: 2, username: 'noah', displayName: 'Noah' },
]
let reach: object

function serve() {
  api.GET.mockImplementation((path: string) =>
    Promise.resolve(
      ok(
        path === '/api/v1/categories' ? categories : path === '/api/v1/members' ? members : [sent],
      ),
    ),
  )
  api.POST.mockImplementation((path: string) =>
    Promise.resolve(ok(path.endsWith('/reach') ? reach : { ...sent, id: 5 })),
  )
}
const sends = () =>
  api.POST.mock.calls
    .filter(([path]) => path === '/api/v1/admin/announcements')
    .map(([, options]) => (options as { body: Record<string, unknown> }).body)

beforeEach(() => {
  vi.resetAllMocks()
  reach = { recipients: 12, emails: 8, emailAvailable: true, severalLanguages: false }
  serve()
})

describe('Announcements', () => {
  it('lists what was sent and asks before taking it back', async () => {
    renderWithProviders(<AnnouncementsPage />)
    const row = (await screen.findByText('Down on Sunday')).closest('tr') as HTMLElement
    expect(within(row).getByText('2 members · 1 email')).toBeTruthy()
    fireEvent.click(within(row).getByRole('button', { name: 'Take back “Down on Sunday”' }))
    const dialog = await screen.findByRole('alertdialog')
    expect(within(dialog).getByText(/Emails already sent can't be taken back/)).toBeTruthy()
    expect(api.POST).not.toHaveBeenCalled()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Take back' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/announcements/{id}/take-back', {
        params: { path: { id: 4 } },
      }),
    )
  })
})

describe('a new announcement', () => {
  const write = async () => {
    fireEvent.change(await screen.findByLabelText(/^Title/), { target: { value: 'New here' } })
    fireEvent.change(screen.getByLabelText(/^Text/), { target: { value: 'Podcasts.' } })
  }

  it('says how many get it and sends only when pressed, with one key', async () => {
    api.POST.mockImplementation((path: string) =>
      Promise.resolve(path.endsWith('/reach') ? ok(reach) : fail('unavailable', 500)),
    )
    renderWithProviders(<NewAnnouncementPage />)
    await write()
    const button = await screen.findByRole('button', { name: 'Send to 12 members' })
    expect(sends()).toEqual([])
    fireEvent.click(button)
    await screen.findByRole('alert')
    fireEvent.click(button)
    await waitFor(() => expect(sends()).toHaveLength(2))
    const [first, second] = sends()
    expect(first).toEqual(second)
    expect(first).toMatchObject({
      title: 'New here',
      text: 'Podcasts.',
      link: null,
      audience: { kind: 'everybody' },
      byEmail: false,
    })
    // A week from now unless changed.
    const days = (new Date(String(first?.endsAt)).getTime() - Date.now()) / 86_400_000
    expect(days).toBeGreaterThan(6.9)
    expect(days).toBeLessThan(8.1)
  })

  it('never offers the private category', async () => {
    renderWithProviders(<NewAnnouncementPage />)
    fireEvent.click(await screen.findByRole('radio', { name: 'By category' }))
    expect(screen.getAllByRole('checkbox').map((c) => c.closest('label')?.textContent)).toEqual([
      'Movies',
    ])
    expect(document.body.textContent).not.toContain('Private')
  })

  it('marks what is missing instead of sending', async () => {
    renderWithProviders(<NewAnnouncementPage />)
    fireEvent.change(await screen.findByLabelText(/^Link/), {
      target: { value: 'javascript:alert(1)' },
    })
    fireEvent.click(screen.getByRole('radio', { name: 'Picked members' }))
    fireEvent.click(screen.getByRole('button', { name: 'Send' }))
    expect(screen.getByText('This field is required.')).toBeTruthy()
    expect(screen.getByText('Enter a text.')).toBeTruthy()
    expect(screen.getByText(/Enter a full web address/)).toBeTruthy()
    expect(screen.getByText('Choose at least one.')).toBeTruthy()
    expect(sends()).toEqual([])
  })

  it('takes the focus to the members when nobody is chosen', async () => {
    renderWithProviders(<NewAnnouncementPage />)
    await write()
    fireEvent.click(screen.getByRole('radio', { name: 'Picked members' }))
    fireEvent.click(screen.getByRole('button', { name: 'Send' }))
    await waitFor(() => expect(document.activeElement?.textContent).toBe('Choose'))
  })

  it('has no email without a server and notes several languages', async () => {
    reach = { recipients: 2, emails: 0, emailAvailable: false, severalLanguages: true }
    renderWithProviders(<NewAnnouncementPage />)
    expect(await screen.findByText(/There is no email server yet/)).toBeTruthy()
    expect(screen.getByRole<HTMLButtonElement>('switch').disabled).toBe(true)
    expect(screen.getByText(/in different languages/)).toBeTruthy()
  })

  it('starts from an earlier one, for whoever of its members is still there', async () => {
    renderWithProviders(<NewAnnouncementPage />, {
      path: '/admin/people/announcements/new?from=4',
    })
    expect((await screen.findByLabelText<HTMLInputElement>(/^Title/)).value).toBe('Down on Sunday')
    fireEvent.click(await screen.findByRole('button', { name: 'Send to 12 members' }))
    await waitFor(() => expect(sends()).toHaveLength(1))
    expect(sends()[0]).toMatchObject({
      link: 'https://status.example.org/',
      audience: { kind: 'members', members: [1] },
    })
  })
})
