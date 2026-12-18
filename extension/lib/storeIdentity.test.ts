import { createHash } from 'node:crypto'
import { describe, expect, it } from 'vitest'
import { CHROMIUM_PUBLIC_KEY, FIREFOX_EXTENSION_ID } from './storeIdentity'

describe('Wanguan Downloader extension registration', () => {
  it('derives the Chromium origin registered by the native host', () => {
    const hex = createHash('sha256').update(CHROMIUM_PUBLIC_KEY, 'base64').digest('hex').slice(0, 32)
    const id = Array.from(hex, digit => String.fromCharCode(97 + parseInt(digit, 16))).join('')
    expect(id).toBe('jpdockcjeepfcnjpjgmkpbhohbgkillb')
  })

  it('uses the Firefox ID registered by the native host', () => {
    expect(FIREFOX_EXTENSION_ID).toBe('wanguan@ciaooo55.com')
  })
})
