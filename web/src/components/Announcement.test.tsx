import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { Link } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { fail, ok, renderWithProviders } from '@/test/render'

import { AnnouncementStrip } from './Announcement'
import { NotificationHistory } from './NotificationBell'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn(), PUT: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const LONG = 'x'.repeat(400)
const announcement = {
  id: 7,
  title: '<b>Down</b> on Sunday',
  text: `From 10 to 12.\n<img src=x onerror=alert(1)>\n${LONG}`,
  link: 'https://status.example.org/',
}

describe('AnnouncementStrip', () => {
  beforeEach(() => vi.resetAllMocks())

  it('shows the words as text, says it once, and opens the whole of it', async () => {
    api.GET.mockResolvedValue(ok({ announcement }))
    renderWithProviders(<AnnouncementStrip />)
    const strip = await screen.findByRole('region', { name: 'Announcement' })
    expect(within(strip).getByText('<b>Down</b> on Sunday')).toBeTruthy()
    expect(screen.getAllByRole('status')).toHaveLength(1)
    expect(screen.getByRole('status').textContent).toBe('Announcement: <b>Down</b> on Sunday')

    fireEvent.click(within(strip).getByRole('button', { name: /^Read/ }))
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText(/onerror=alert/).textContent).toBe(announcement.text)
    expect(dialog.querySelector('img')).toBeNull()
    const link = within(dialog).getByRole('link', { name: /status\.example\.org/ })
    expect(link.getAttribute('href')).toBe(announcement.link)
    expect(link.getAttribute('rel')).toContain('noreferrer')
    expect(api.PUT).not.toHaveBeenCalled()
  })

  it('goes for good when closed, and focus stays on the page', async () => {
    api.GET.mockResolvedValue(ok({ announcement }))
    api.PUT.mockResolvedValue(ok(undefined, 204))
    renderWithProviders(
      <>
        <AnnouncementStrip />
        <main id="main" tabIndex={-1} />
      </>,
    )
    fireEvent.click(await screen.findByRole('button', { name: 'Close announcement' }))
    await waitFor(() => expect(screen.queryByRole('region')).toBeNull())
    expect(api.PUT).toHaveBeenCalledWith('/api/v1/me/announcement/{id}/dismissed', {
      params: { path: { id: 7 } },
    })
    expect(document.activeElement?.id).toBe('main')
  })

  it('goes as well when it was taken back meanwhile', async () => {
    api.GET.mockResolvedValue(ok({ announcement }))
    api.PUT.mockResolvedValue(fail('announcements.not_found', 404))
    renderWithProviders(<AnnouncementStrip />)
    fireEvent.click(await screen.findByRole('button', { name: 'Close announcement' }))
    await waitFor(() => expect(screen.queryByRole('region')).toBeNull())
  })

  describe('on a page somebody is reading', () => {
    const CURRENT = ['announcement', 'current']
    function page() {
      return renderWithProviders(
        <>
          <AnnouncementStrip />
          <Link to="/requests">Next page</Link>
          <Link to="?title=movie-1">Details</Link>
        </>,
      )
    }
    /** The strip takes no place in the page: it lies over it. */
    const lies = (strip: HTMLElement) => strip.closest('.absolute') !== null
    const place = (container: HTMLElement) => container.querySelector('section')

    it('has its place at once when it is there from the start', async () => {
      api.GET.mockResolvedValue(ok({ announcement }))
      page()
      expect(lies(await screen.findByRole('region'))).toBe(false)
    })

    it('shows a new one at once without moving the page, and gives it a place on the next', async () => {
      api.GET.mockResolvedValue(ok({ announcement: null }))
      const { client, container } = page()
      await waitFor(() => expect(client.getQueryData(CURRENT)).toEqual({ announcement: null }))
      act(() => client.setQueryData(CURRENT, { announcement }))
      expect(lies(await screen.findByRole('region'))).toBe(true)
      expect(screen.getByRole('status').textContent).toContain('on Sunday')
      // The overlay of a title is no other page.
      fireEvent.click(screen.getByRole('link', { name: 'Details' }))
      expect(lies(screen.getByRole('region'))).toBe(true)
      fireEvent.click(screen.getByRole('link', { name: 'Next page' }))
      expect(lies(screen.getByRole('region'))).toBe(false)
      expect(place(container)).not.toBeNull()
      // Below 1024 px it scrolls away with the page: the bell has it.
      expect(place(container)?.closest('.sticky, .fixed') ?? null).toBeNull()
    })

    it('lies over the page as well when the first answer takes long', async () => {
      const now = vi.spyOn(Date, 'now').mockReturnValue(1_000_000)
      let answer: (value: unknown) => void = () => undefined
      api.GET.mockReturnValue(new Promise((resolve) => (answer = resolve)))
      page()
      now.mockReturnValue(1_010_000)
      await act(async () => answer(ok({ announcement })))
      now.mockRestore()
      expect(lies(await screen.findByRole('region'))).toBe(true)
    })

    it('hands the focus to the page when it is taken back', async () => {
      api.GET.mockResolvedValue(ok({ announcement }))
      const { client } = renderWithProviders(
        <>
          <AnnouncementStrip />
          <main id="main" tabIndex={-1} />
        </>,
      )
      const close = await screen.findByRole('button', { name: 'Close announcement' })
      close.focus()
      act(() => client.setQueryData(CURRENT, { announcement: null }))
      await waitFor(() => expect(document.activeElement?.id).toBe('main'))
    })

    it('leaves the place of one that was taken back empty until the next page', async () => {
      api.GET.mockResolvedValue(ok({ announcement }))
      const { client, container } = page()
      await screen.findByRole('region')
      act(() => client.setQueryData(CURRENT, { announcement: null }))
      await waitFor(() => expect(screen.queryByText(announcement.title)).toBeNull())
      expect(place(container)?.closest('.invisible')).not.toBeNull()
      expect(place(container)?.closest('[aria-hidden=true]')).not.toBeNull()
      fireEvent.click(screen.getByRole('link', { name: 'Next page' }))
      expect(place(container)).toBeNull()
    })
  })

  it('is nothing without one', async () => {
    api.GET.mockResolvedValue(ok({ announcement: null }))
    renderWithProviders(<AnnouncementStrip />)
    await waitFor(() => expect(api.GET).toHaveBeenCalled())
    expect(screen.queryByRole('region')).toBeNull()
    expect(screen.getByRole('status').textContent).toBe('')
  })
})

describe('an announcement in the bell', () => {
  beforeEach(() => vi.resetAllMocks())

  it('opens in place and is read then', async () => {
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(
        ok(
          path === '/api/v1/notifications'
            ? {
                unread: 1,
                nextBefore: null,
                items: [
                  {
                    id: 3,
                    kind: 'announcement',
                    category: null,
                    title: announcement.title,
                    seasons: [],
                    services: [],
                    read: false,
                    createdAt: '2026-12-20T10:00:00Z',
                    announcement,
                  },
                ],
              }
            : [],
        ),
      ),
    )
    api.POST.mockResolvedValue(ok({}))
    renderWithProviders(<NotificationHistory />)
    const row = await screen.findByRole('button', { name: /Down.*on Sunday/ })
    expect(row.getAttribute('aria-expanded')).toBe('false')
    expect(screen.queryByText(/From 10 to 12/)).toBeNull()
    fireEvent.click(row)
    expect(screen.getByText(/From 10 to 12/)).toBeTruthy()
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/notifications/read', { body: { ids: [3] } }),
    )
  })
})
