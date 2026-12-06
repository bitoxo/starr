import { expect } from 'vitest'

/** After any close path focus must land somewhere useful, never on `<body>`. */
export function expectFocusNotOnBody() {
  expect(document.activeElement, 'focus fell to <body>').not.toBe(document.body)
  expect(document.activeElement).not.toBeNull()
}
