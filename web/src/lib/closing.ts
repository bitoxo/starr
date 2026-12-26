import { createContext, type SyntheticEvent, useState } from 'react'

/*
 * A dialog stays in the DOM while its closing animation runs. Until then it shows what it showed
 * when it closed (`HeldContent`), and nothing in it can be pressed a second time.
 */

/**
 * Counts how often a layer was opened. As the `key` of its portal (veil and
 * content together, or the new content lands under the old veil) it makes every opening a new
 * one: the page can be used while a dialog closes, so the next row's button may open it again
 * before the last row's is gone, and then focus has to move in and typed input has to be empty.
 */
export function useOpening(open: boolean): number {
  const [state, setState] = useState({ open, opening: 0 })
  if (open === state.open) return state.opening
  const opening = open ? state.opening + 1 : state.opening
  setState({ open, opening })
  return opening
}

/** The dialog or sheet around; one that keeps its own state counts as open. */
export const LayerContext = createContext({ open: true, opening: 0 })

function swallow(event: SyntheticEvent<HTMLElement>) {
  if (event.currentTarget.getAttribute('data-state') !== 'closed') return
  event.preventDefault()
  event.stopPropagation()
}

/** For a Radix content element: no click and no submit once it is closing, keyboard included. */
export const NO_ANSWER_WHILE_CLOSING = { onClickCapture: swallow, onSubmitCapture: swallow }
