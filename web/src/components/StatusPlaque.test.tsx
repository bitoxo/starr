import { render } from '@testing-library/react'
import { describe, expect, it } from 'vitest'

import { StatusPlaque } from './StatusPlaque'

describe('StatusPlaque', () => {
  it('shows the word and its detail, never a percentage', () => {
    const { container } = render(
      <StatusPlaque state={{ key: 'coming', percent: 0.6 }} detail="requested Nov 1" />,
    )
    expect(container.textContent).toBe('Comingrequested Nov 1')
  })
})
