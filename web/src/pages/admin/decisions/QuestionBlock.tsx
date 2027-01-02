import { useId } from 'react'

import type { AlbumQuestion } from '@/api/sorting'

import { AskedAnswers, AskedText, AskedWhy } from './AskedAlbum'

/**
 * What the sorter asks about one album, answered where it stands: what came and what is wrong with
 * it, what Starr suggests, the answers, and why it asks. It knows nothing of the page it is on.
 */
export function QuestionBlock({
  question,
  main = 'primary',
  onAnswered,
}: {
  question: AlbumQuestion
  /** Of the suggested answer: gold where the question is what the page is about. */
  main?: 'primary' | 'secondary'
  onAnswered: () => void
}) {
  const againId = useId()
  return (
    <div className="flex flex-col items-start gap-3">
      <AskedText question={question} againId={againId} />
      <div className="flex flex-wrap items-center gap-2">
        <AskedAnswers question={question} main={main} againId={againId} onAnswered={onAnswered} />
      </div>
      <AskedWhy question={question} />
    </div>
  )
}
