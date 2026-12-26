import { createContext, type SyntheticEvent } from 'react'

/*
 * A dialog stays in the DOM while its closing animation runs. Until then it shows what it showed
 * when it closed (`HeldContent`), and nothing in it can be pressed a second time.
 */

/** Whether the dialog or sheet around is open; true for one that keeps its own state. */
export const LayerOpenContext = createContext(true)

function swallow(event: SyntheticEvent<HTMLElement>) {
  if (event.currentTarget.getAttribute('data-state') !== 'closed') return
  event.preventDefault()
  event.stopPropagation()
}

/** For a Radix content element: no click and no submit once it is closing, keyboard included. */
export const NO_ANSWER_WHILE_CLOSING = { onClickCapture: swallow, onSubmitCapture: swallow }
