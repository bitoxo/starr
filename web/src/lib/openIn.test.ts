import { describe, expect, it } from 'vitest'

import { appOf, APPS, openTargets, type OpenInLink, sortedApps } from './openIn'

const kino: OpenInLink = {
  service: 'jellyfin',
  name: 'Kino',
  url: 'https://kino.example.org/1',
  apps: [
    { app: 'infuse', url: 'infuse://movie/27205' },
    { app: 'moonfin', url: 'moonfin://item?id=1', androidUrl: 'intent://item?id=1#Intent;end' },
  ],
}
const emby: OpenInLink = {
  service: 'emby',
  name: 'Emby',
  url: 'https://emby.example.org/1',
  apps: [
    { app: 'infuse', url: 'infuse://movie/27205' },
    { app: 'emby_ios', url: 'emby://items?serverId=s&itemId=1' },
  ],
}
const NONE = { watch: null, listen: null }

const urls = (...args: Parameters<typeof openTargets>) => openTargets(...args).map((t) => t.url)

describe('openTargets', () => {
  it('leaves everything as it is while no app is chosen', () => {
    expect(openTargets([kino, emby], NONE, false)).toEqual([
      { app: null, url: kino.url, name: 'Kino', server: 'Kino', service: 'jellyfin', web: [] },
      { app: null, url: emby.url, name: 'Emby', server: 'Emby', service: 'emby', web: [] },
    ])
  })

  it('puts the chosen app first and keeps the web page beside it', () => {
    const choice = { ...NONE, watch: 'emby_ios' } as const
    const [app, page] = openTargets([kino, emby], choice, false)
    expect(app).toMatchObject({
      app: 'emby_ios',
      url: 'emby://items?serverId=s&itemId=1',
      name: 'Emby',
      web: [emby],
    })
    expect(page).toMatchObject({ app: null, url: kino.url })
  })

  it('opens an app once for servers it reaches by the same link', () => {
    const targets = openTargets([kino, emby], { ...NONE, watch: 'infuse' }, false)
    expect(targets).toHaveLength(1)
    expect(targets[0]?.web).toEqual([kino, emby])
  })

  it('stays with the web page where the app cannot open the title', () => {
    const plain = { ...kino, apps: undefined }
    expect(urls([plain], { ...NONE, watch: 'infuse' }, false)).toEqual([kino.url])
    // Chosen for listening only: watching is untouched.
    expect(urls([kino], { ...NONE, listen: 'finamp' }, false)).toEqual([kino.url])
  })

  it('takes the link with a fallback on Android, where there is one', () => {
    const moonfin = { ...NONE, watch: 'moonfin' } as const
    expect(urls([kino], moonfin, true)).toEqual(['intent://item?id=1#Intent;end'])
    expect(urls([kino], moonfin, false)).toEqual(['moonfin://item?id=1'])
    expect(urls([kino], { ...NONE, watch: 'infuse' }, true)).toEqual(['infuse://movie/27205'])
  })

  it('ignores an app a newer server names', () => {
    const odd = { ...kino, apps: [{ app: 'later', url: 'later://1' }] } as unknown as OpenInLink
    expect(urls([odd], { ...NONE, watch: 'infuse' }, false)).toEqual([kino.url])
  })
})

describe('the apps', () => {
  it('reads a stored choice only where it fits', () => {
    expect(appOf('infuse', 'watch')).toBe('infuse')
    expect(appOf('infuse', 'listen')).toBeNull()
    for (const odd of [null, '', 'dropped', 'toString', '__proto__']) {
      expect(appOf(odd, 'watch')).toBeNull()
    }
  })

  it('says of each whether it was tried on a device', () => {
    const tested = Object.entries(APPS).filter(([, a]) => a.tested)
    expect(tested.map(([id]) => id)).toEqual(['infuse', 'emby_ios'])
  })

  it('lists them in one order, each once', () => {
    expect(sortedApps(['tempus', 'infuse', 'tempus', 'finamp'])).toEqual([
      'infuse',
      'finamp',
      'tempus',
    ])
  })
})
