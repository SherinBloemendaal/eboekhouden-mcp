import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { test } from 'node:test'
import { appcast, MINIMUM_MACOS, parseSparkleSignature, versionOf } from './update-feed.mjs'

test('reads a tag', () => {
  assert.equal(versionOf('v0.2.0'), '0.2.0')
  assert.throws(() => versionOf('0.2.0'))
})

test('writes one appcast item with the build number and the EdDSA signature', () => {
  const { signature, length } = parseSparkleSignature('sparkle:edSignature="AbC+/=" length="1234"')
  const xml = appcast({ tag: 'v0.2.0', build: '17', file: 'eb-mcp-macos-universal.app.tar.gz', notesHtml: '<p>a]]>b</p>', pubDate: '2026-11-03T12:00:00Z', signature, length })
  for (const part of [
    '<sparkle:version>17</sparkle:version>',
    '<sparkle:shortVersionString>0.2.0</sparkle:shortVersionString>',
    'sparkle:edSignature="AbC+/="',
    ']]]]><![CDATA[>',
    '<sparkle:minimumSystemVersion>26.0</sparkle:minimumSystemVersion>',
  ]) {
    assert.ok(xml.includes(part), part)
  }
})

test('offers the update only to the macOS the app runs on', () => {
  const plist = readFileSync(join(import.meta.dirname, '../macos/Resources/Info.plist'), 'utf8')
  const minimum = /<key>LSMinimumSystemVersion<\/key>\s*<string>([^<]+)<\/string>/.exec(plist)?.[1]
  assert.equal(minimum, MINIMUM_MACOS)
})
