import type { components } from '@/api/schema'

export type OpenInLink = components['schemas']['OpenInLink']
export type AppId = components['schemas']['App']

/** What an app is chosen for: each has its own choice, as the servers differ. */
export type AppUse = 'watch' | 'listen'

type AppInfo = {
  name: string
  use: AppUse
  /** Where it runs; key of `openApp.platform`. */
  platform: 'apple' | 'ios' | 'android' | 'all'
  /** Its link was tried on a real device. */
  tested: boolean
}

/** The apps a title can be opened in, in the order they are offered. */
export const APPS: Record<AppId, AppInfo> = {
  infuse: { name: 'Infuse', use: 'watch', platform: 'apple', tested: true },
  emby_ios: { name: 'Emby', use: 'watch', platform: 'ios', tested: true },
  emby_android: { name: 'Emby', use: 'watch', platform: 'android', tested: false },
  moonfin: { name: 'Moonfin', use: 'watch', platform: 'all', tested: false },
  fladder: { name: 'Fladder', use: 'watch', platform: 'all', tested: false },
  swiftfin: { name: 'Swiftfin', use: 'watch', platform: 'ios', tested: false },
  finamp: { name: 'Finamp', use: 'listen', platform: 'all', tested: false },
  tempus: { name: 'Tempus', use: 'listen', platform: 'android', tested: false },
}

/** `apps` in the order of `APPS`, each once, without those this release does not know. */
export function sortedApps(apps: readonly AppId[]): AppId[] {
  return (Object.keys(APPS) as AppId[]).filter((id) => apps.includes(id))
}

/** The app `value` names, if this release offers it for `use`. */
export function appOf(value: string | null, use: AppUse): AppId | null {
  if (value === null || !Object.hasOwn(APPS, value)) return null
  const id = value as AppId
  return APPS[id].use === use ? id : null
}

/** The member's app per use; `null`: in the browser. */
export type AppChoice = Record<AppUse, AppId | null>

/** Where one "Open in" button leads. */
export type OpenTarget = {
  /** The chosen app; `null`: the web page. */
  app: AppId | null
  url: string
  /** What it opens in: the app, else the server as the admin named it. */
  name: string
  /** The server the title is on. */
  server: string
  /** The server's type. */
  service: string
  /** The web pages an app link stands in for: they stay one tap away. */
  web: OpenInLink[]
}

/**
 * Where a title's links lead with the member's apps: the chosen app first, where it can open the
 * title, else the web page as ever. Servers an app opens by the same link share one button.
 */
export function openTargets(
  links: readonly OpenInLink[],
  choice: AppChoice,
  android = isAndroid(),
): OpenTarget[] {
  const apps: OpenTarget[] = []
  const pages: OpenTarget[] = []
  for (const link of links) {
    const { name: server, service } = link
    const app = link.apps?.find((a) => APPS[a.app] && choice[APPS[a.app].use] === a.app)
    if (!app) {
      pages.push({ app: null, url: link.url, name: server, server, service, web: [] })
      continue
    }
    const same = apps.find((t) => t.app === app.app && t.url === appUrl(app, android))
    if (same) same.web.push(link)
    else {
      apps.push({
        app: app.app,
        url: appUrl(app, android),
        name: APPS[app.app].name,
        server,
        service,
        web: [link],
      })
    }
  }
  return [...apps, ...pages]
}

function appUrl(link: components['schemas']['AppLink'], android: boolean): string {
  return (android && link.androidUrl) || link.url
}

function isAndroid(): boolean {
  return /android/i.test(navigator.userAgent)
}
