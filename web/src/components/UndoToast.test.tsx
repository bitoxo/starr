import { act, fireEvent, render, screen } from '@testing-library/react'
import { toast } from 'sonner'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { UndoToast } from './UndoToast'

describe('UndoToast', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    vi.spyOn(toast, 'dismiss')
  })
  afterEach(() => {
    vi.useRealTimers()
    vi.restoreAllMocks()
  })

  const show = (onUndo = vi.fn()) => {
    render(<UndoToast toastId="t1" message="Unfollowed Dark" onUndo={onUndo} />)
    return onUndo
  }

  it('offers undo for 8 seconds', () => {
    show()
    act(() => vi.advanceTimersByTime(7900))
    expect(toast.dismiss).not.toHaveBeenCalled()
    act(() => vi.advanceTimersByTime(100))
    expect(toast.dismiss).toHaveBeenCalledWith('t1')
  })

  it('undoes and closes', () => {
    const onUndo = show()
    fireEvent.click(screen.getByRole('button', { name: 'Undo' }))
    expect(onUndo).toHaveBeenCalledOnce()
    expect(toast.dismiss).toHaveBeenCalledWith('t1')
  })

  it('pauses while hovered and continues with the time left', () => {
    show()
    act(() => vi.advanceTimersByTime(5000))
    fireEvent.pointerEnter(screen.getByRole('status'))
    act(() => vi.advanceTimersByTime(30_000))
    expect(toast.dismiss).not.toHaveBeenCalled()
    fireEvent.pointerLeave(screen.getByRole('status'))
    act(() => vi.advanceTimersByTime(2900))
    expect(toast.dismiss).not.toHaveBeenCalled()
    act(() => vi.advanceTimersByTime(100))
    expect(toast.dismiss).toHaveBeenCalledWith('t1')
  })

  it('stays while focus is inside', () => {
    show()
    act(() => screen.getByRole('button', { name: 'Undo' }).focus())
    act(() => vi.advanceTimersByTime(60_000))
    expect(toast.dismiss).not.toHaveBeenCalled()
    act(() => screen.getByRole('button', { name: 'Undo' }).blur())
    act(() => vi.advanceTimersByTime(8000))
    expect(toast.dismiss).toHaveBeenCalledWith('t1')
  })

  describe('with an end that does not wait', () => {
    const until = () => Date.now() + 10_000

    it('counts down and goes before the end, whatever the pointer and the focus do', () => {
      render(
        <>
          <button type="button">Before</button>
          <UndoToast toastId="t1" message="3 taken." onUndo={vi.fn()} until={until()} />
        </>,
      )
      const before = screen.getByRole('button', { name: 'Before' })
      const undo = screen.getByRole('button', { name: 'Undo' })
      act(() => before.focus())
      act(() => undo.focus())
      fireEvent.pointerEnter(screen.getByRole('status'))
      act(() => vi.advanceTimersByTime(5000))
      expect(undo.textContent).toBe('Undo5')
      act(() => vi.advanceTimersByTime(4250))
      expect(toast.dismiss).not.toHaveBeenCalled()
      act(() => vi.advanceTimersByTime(250))
      expect(toast.dismiss).toHaveBeenCalledWith('t1')
      // The button goes: the focus is not lost with it.
      expect(document.activeElement).toBe(before)
    })
  })
})
