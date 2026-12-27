import { type ReactNode, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { NavLink, Outlet } from 'react-router'

import { useHasForYou } from '@/api/forYou'
import { hasMixes, useMyMixes } from '@/api/mixes'
import { useHasListening } from '@/api/plays'
import { PageHeader } from '@/components/AppShell'
import { Marker } from '@/components/Marker'
import { KEEP_PLACE } from '@/lib/scrollPlaces'
import { cn } from '@/lib/utils'
import { NotFound } from '@/pages/ErrorPage'

/** Like the tabs of a detail view, but these are pages: links. */
const tabClass = ({ isActive }: { isActive: boolean }) =>
  cn(
    'relative inline-flex h-11 shrink-0 items-center rounded-t-control text-base font-semibold whitespace-nowrap transition-colors duration-(--dur-1) focus-visible:-outline-offset-2',
    isActive ? 'text-text' : 'text-text-2 hover:text-text',
  )

function TabText({ marked, children }: { marked: boolean; children: ReactNode }) {
  return (
    <>
      {marked && <Marker line />}
      {children}
    </>
  )
}

/** "For you": the mixes and the listening profile under one heading, with a tab for each. */
export default function ForYouLayout() {
  const { t } = useTranslation('member')
  const forYou = useHasForYou()
  // Once shown it stays, as after deleting a history.
  const [shown, setShown] = useState(false)
  if (forYou && !shown) setShown(true)
  const listening = useHasListening()
  const mixes = useMyMixes().data
  if (forYou === false && !shown) return <NotFound />
  return (
    <div className="flex max-w-6xl flex-col gap-11">
      <div className="flex flex-col gap-4">
        <PageHeader variant="member" title={t('forYou.title')} className="mb-0" />
        {listening && mixes && hasMixes(mixes) && (
          <nav
            aria-label={t('forYou.tabs.label')}
            data-marker-row
            className="isolate flex gap-7 overflow-x-auto overflow-y-hidden shadow-[inset_0_-1px_0_var(--color-line)] [scrollbar-width:none]"
          >
            <NavLink to="/for-you" end state={KEEP_PLACE} className={tabClass}>
              {({ isActive }) => <TabText marked={isActive}>{t('forYou.tabs.mixes')}</TabText>}
            </NavLink>
            <NavLink to="/for-you/listening" state={KEEP_PLACE} className={tabClass}>
              {({ isActive }) => <TabText marked={isActive}>{t('forYou.tabs.listening')}</TabText>}
            </NavLink>
          </nav>
        )}
      </div>
      <Outlet />
    </div>
  )
}
