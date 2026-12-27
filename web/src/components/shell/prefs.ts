import { useMemo, useSyncExternalStore } from 'react'

import { type AppChoice, type AppId, appOf, type AppUse } from '@/lib/openIn'

/*
 * Per-browser shell preferences. They live in localStorage only, never on the server; every access
 * is guarded because storage can be missing or throw (private windows, blocked site data). Absent
 * means the default.
 */

export type SidebarMode = 'expanded' | 'rail'

const SIDEBAR_KEY = 'starr.sidebar'
const SHORTCUTS_KEY = 'starr.shortcuts'
const TRANSPARENCY_KEY = 'starr.transparency'
const APP_KEYS: Record<AppUse, string> = {
  watch: 'starr.app.watch',
  listen: 'starr.app.listen',
}

function read(key: string): string | null {
  try {
    return localStorage.getItem(key)
  } catch {
    return null
  }
}

function write(key: string, value: string | null) {
  try {
    if (value === null) localStorage.removeItem(key)
    else localStorage.setItem(key, value)
  } catch {
    // Not remembered then; the choice still holds for this page.
  }
}

/** The sidebar mode chosen at ≥ 1280 px, or `null` for the default (expanded). */
export function readSidebarMode(): SidebarMode | null {
  const value = read(SIDEBAR_KEY)
  return value === 'expanded' || value === 'rail' ? value : null
}

export function writeSidebarMode(mode: SidebarMode) {
  write(SIDEBAR_KEY, mode)
}

const listeners = new Set<() => void>()

function subscribe(listener: () => void) {
  listeners.add(listener)
  // Another tab changed something; whoever reads the same as before does not render again.
  window.addEventListener('storage', listener)
  return () => {
    listeners.delete(listener)
    window.removeEventListener('storage', listener)
  }
}

const shortcutsEnabled = () => read(SHORTCUTS_KEY) !== 'off'

/** Single-key shortcuts (`[`, `/`): on unless switched off in this browser (WCAG 2.1.4). */
export function useShortcutsEnabled(): boolean {
  return useSyncExternalStore(subscribe, shortcutsEnabled, () => true)
}

export function setShortcutsEnabled(enabled: boolean) {
  write(SHORTCUTS_KEY, enabled ? null : 'off')
  for (const listener of listeners) listener()
}

const lessTransparency = () => read(TRANSPARENCY_KEY) === 'less'

/**
 * Solid surfaces instead of glass for the phone's menu and header. Safari tells no website about
 * the same setting of the phone, so Starr has its own.
 */
export function useLessTransparency(): boolean {
  return useSyncExternalStore(subscribe, lessTransparency, () => false)
}

export function setLessTransparency(less: boolean) {
  write(TRANSPARENCY_KEY, less ? 'less' : null)
  for (const listener of listeners) listener()
}

const watchApp = () => appOf(read(APP_KEYS.watch), 'watch')
const listenApp = () => appOf(read(APP_KEYS.listen), 'listen')

/**
 * The apps the member opens titles in on this device, for watching and for listening; `null`: in
 * the browser, also for an app this release does not know.
 */
export function useAppChoice(): AppChoice {
  const watch = useSyncExternalStore(subscribe, watchApp, () => null)
  const listen = useSyncExternalStore(subscribe, listenApp, () => null)
  return useMemo(() => ({ watch, listen }), [watch, listen])
}

export function setAppChoice(use: AppUse, app: AppId | null) {
  write(APP_KEYS[use], app)
  for (const listener of listeners) listener()
}

/**
 * Whether a key press may act as a single-key shortcut: not while typing (text fields, selects,
 * editable content), not inside a dialog or menu (nor while a modal is open), and not with
 * Ctrl or Cmd, so browser and screen-reader keys stay untouched. Option (macOS) and AltGr stay
 * allowed: on German layouts `[` is Option+5 or AltGr+8.
 */
export function isShortcutTarget(event: KeyboardEvent): boolean {
  if (event.defaultPrevented || event.metaKey) return false
  const altGraph =
    typeof event.getModifierState === 'function' && event.getModifierState('AltGraph')
  if (event.ctrlKey && !altGraph) return false
  if (document.querySelector('[aria-modal="true"]')) return false
  const target = event.target
  if (!(target instanceof HTMLElement)) return true
  if (target.isContentEditable) return false
  return !target.closest(
    'input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]',
  )
}
