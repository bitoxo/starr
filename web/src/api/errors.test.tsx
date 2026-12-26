import { screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'

import { renderWithProviders } from '@/test/render'

import { ApiError, useApiErrorMessage } from './errors'

function Message({ code }: { code: string }) {
  const message = useApiErrorMessage()
  return <p>{message(new ApiError(code, 503))}</p>
}

const MEMBER = { kind: 'member', username: 'cara', displayName: 'Cara' }
const ADMIN = { kind: 'admin', username: 'ada', displayName: 'Ada' }
const MEMBER_VIEW = { ...MEMBER, switchedFrom: { displayName: 'Ada', totpEnabled: false } }

describe('useApiErrorMessage', () => {
  it('tells a member something neutral, without the service behind it', () => {
    renderWithProviders(<Message code="catalog.unavailable" />, { me: MEMBER })
    expect(screen.getByText("This can't be loaded right now. Try again in a moment.")).toBeTruthy()
  })

  it.each([
    ['an admin', ADMIN],
    ['an admin in member view', MEMBER_VIEW],
  ])('tells %s what to check', (_, me) => {
    renderWithProviders(<Message code="catalog.unavailable" />, { me })
    expect(screen.getByText(/Check its service under Services/)).toBeTruthy()
  })

  it('stays neutral when nobody is signed in', () => {
    renderWithProviders(<Message code="catalog.unavailable" />)
    expect(screen.getByText("This can't be loaded right now. Try again in a moment.")).toBeTruthy()
  })

  it('tells a member a request error neutrally where an admin variant exists', () => {
    renderWithProviders(<Message code="requests.musicbrainz_unreachable" />, { me: MEMBER })
    expect(
      screen.getByText("This can't be requested right now. Try again in a moment."),
    ).toBeTruthy()
  })

  it('falls back to the shared text where no admin variant exists', () => {
    renderWithProviders(<Message code="requests.not_found" />, { me: ADMIN })
    expect(screen.getByText('This request no longer exists.')).toBeTruthy()
  })

  // Accepting an invitation and setting a password use this mapping too, without a session.
  it.each([
    ['nobody signed in', undefined],
    ['a member', MEMBER],
    ['an admin', ADMIN],
  ])('says that this Starr has another address (%s)', (_, me) => {
    renderWithProviders(<Message code="auth.origin_mismatch" />, { me })
    expect(
      screen.getByText(/set up for another address.*STARR_PUBLIC_URL.*STARR_ADDITIONAL_ORIGINS/),
    ).toBeTruthy()
  })
})
