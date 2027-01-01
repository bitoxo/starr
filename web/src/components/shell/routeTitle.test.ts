import { describe, expect, it } from 'vitest'

import { routeTitleKey } from './routeTitle'

describe('routeTitleKey (a title per route)', () => {
  it.each([
    ['/', 'nav.discover'],
    ['/discover/movies', 'categories.movies'],
    ['/discover/music', 'categories.music'],
    ['/search', 'nav.search'],
    ['/requests', 'nav.requests'],
    ['/for-you', 'nav.forYou'],
    ['/for-you/mixes/onRepeat', 'nav.forYou'],
    ['/for-you/mixes/yourMixes/2', 'nav.forYou'],
    ['/for-you/listening', 'nav.listening'],
    ['/for-you/artists', 'nav.followArtists'],
    ['/services', 'nav.myServices'],
    ['/profile', 'nav.profile'],
    ['/profile/preferences', 'nav.profile'],
    ['/admin/inbox', 'nav.inbox'],
    ['/admin/requests', 'nav.adminRequests'],
    ['/admin/downloads', 'nav.downloads'],
    ['/admin/album-notes', 'nav.albumNotes'],
    ['/admin/people/members', 'nav.members'],
    ['/admin/people/members/3', 'nav.members'],
    ['/admin/people/invitations', 'nav.invitations'],
    ['/admin/people/announcements', 'nav.announcements'],
    ['/admin/people/announcements/new', 'nav.announcements'],
    ['/admin/people/admins', 'nav.admins'],
    ['/admin/media/services', 'nav.services'],
    ['/admin/media/categories', 'nav.settings'],
    ['/admin/media/categories/series', 'categories.series'],
    ['/admin/media/categories/audiobooks', 'categories.audiobooks'],
    // Its name stays out of the tab here too.
    ['/admin/media/categories/adult', 'nav.settings'],
    ['/admin/media/accounts', 'nav.accounts'],
    ['/admin/system/runs', 'nav.runs'],
    ['/admin/system/notifications', 'nav.notifications'],
    ['/admin/system/security', 'nav.security'],
    ['/admin/system/about', 'nav.about'],
  ])('%s → %s', (path, key) => {
    expect(routeTitleKey(path)).toBe(key)
  })

  it('stays neutral for the whole private area, whatever is open there', () => {
    for (const path of ['/private', '/private/scenes/abc', '/private/performers/x', '/private/']) {
      expect(routeTitleKey(path)).toBeNull()
    }
  })

  it('gives unknown paths no title, the same as a closed private area', () => {
    expect(routeTitleKey('/nope')).toBeNull()
    expect(routeTitleKey('/discover/adult')).toBeNull()
    expect(routeTitleKey('/admin/nope')).toBeNull()
  })
})
