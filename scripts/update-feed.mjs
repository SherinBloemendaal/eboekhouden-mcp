// Writes the update feed of a release from the signed files in a folder: appcast.xml, that Sparkle reads (macOS, one universal app).
// The release workflow runs it once the release is a draft with its files; the app reads the feed from
// https://github.com/<repository>/releases/latest/download/appcast.xml, so it sees a release only once both are there. Ported from
// Tresso's scripts/update-feeds.mjs.
//
// Usage: node scripts/update-feed.mjs <dist> <tag> <build> <notes.html>
//   <dist> holds the release files and the Sparkle signature (<file>.sparkle, the attribute line sign_update prints).
//   <build> is the macOS build number (CFBundleVersion), the workflow's run number.

import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import process from 'node:process'
import { pathToFileURL } from 'node:url'

/** The repository whose releases carry the files: the workflow's own. */
const REPO = process.env.UPDATE_REPO ?? process.env.GITHUB_REPOSITORY ?? 'SherinBloemendaal/eboekhouden-mcp'

/** The Sparkle feed (SUFeedURL, release.yml) and the archive it offers. */
export const SPARKLE_FEED = ['appcast.xml', 'eb-mcp-macos-universal.app.tar.gz']

/**
 * The oldest macOS the app runs on: LSMinimumSystemVersion of the app (macos/Resources/Info.plist). Sparkle on
 * an older macOS does not offer the update, so those Macs stay on the last version that runs there.
 */
export const MINIMUM_MACOS = '26.0'

/** `v1.2.3` or `v1.2.3-beta.1` to the version without the v; throws for anything else. */
export function versionOf(tag) {
  const match = /^v(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)$/.exec(tag)
  if (!match) {
    throw new Error(`Tag "${tag}" is not of the form vMAJOR.MINOR.PATCH[-PRE]`)
  }
  return match[1]
}

/** A macOS build number (CFBundleVersion, `sparkle:version`): a positive integer; throws otherwise. */
export function buildOf(build) {
  if (!/^[1-9]\d*$/.test(String(build))) {
    throw new Error(`Build number "${build}" is not a positive integer`)
  }
  return String(build)
}

function fileUrl(tag, file) {
  return `https://github.com/${REPO}/releases/download/${tag}/${file}`
}

/** Escapes text for an XML attribute or element. */
export function xmlEscape(text) {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;')
}

/** Wraps HTML in CDATA; a literal `]]>` inside is split across two sections. */
export function cdata(html) {
  return `<![CDATA[${html.replaceAll(']]>', ']]]]><![CDATA[>')}]]>`
}

/** Reads `sparkle:edSignature="…" length="…"` as printed by sign_update. */
export function parseSparkleSignature(line) {
  const signature = /sparkle:edSignature="([A-Za-z0-9+/=]+)"/.exec(line)?.[1]
  const length = /length="(\d+)"/.exec(line)?.[1]
  if (!signature || !length) {
    throw new Error(`Not a sign_update line: ${line}`)
  }
  return { signature, length }
}

/**
 * A Sparkle appcast with the one release. Sparkle orders releases by `sparkle:version`, the build number
 * (CFBundleVersion), since it cannot order 0.4.0-beta.1 before 0.4.0; `sparkle:shortVersionString` is the version
 * people see.
 */
export function appcast({ tag, build, file, notesHtml, pubDate, signature, length }) {
  const version = versionOf(tag)
  const bundleVersion = buildOf(build)
  return `<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
  <channel>
    <title>EB MCP</title>
    <link>https://github.com/${REPO}</link>
    <item>
      <title>EB MCP ${xmlEscape(version)}</title>
      <pubDate>${xmlEscape(new Date(pubDate).toUTCString())}</pubDate>
      <sparkle:version>${xmlEscape(bundleVersion)}</sparkle:version>
      <sparkle:shortVersionString>${xmlEscape(version)}</sparkle:shortVersionString>
      <sparkle:minimumSystemVersion>${MINIMUM_MACOS}</sparkle:minimumSystemVersion>
      <sparkle:fullReleaseNotesLink>https://github.com/${REPO}/releases/tag/${xmlEscape(tag)}</sparkle:fullReleaseNotesLink>
      <description>${cdata(notesHtml)}</description>
      <enclosure url="${xmlEscape(fileUrl(tag, file))}" sparkle:edSignature="${xmlEscape(signature)}" length="${xmlEscape(length)}" type="application/octet-stream"/>
    </item>
  </channel>
</rss>
`
}

function main([dist, tag, build, notesHtmlFile]) {
  if (!dist || !tag || !build || !notesHtmlFile) {
    throw new Error('Usage: node scripts/update-feed.mjs <dist> <tag> <build> <notes.html>')
  }
  const notesHtml = readFileSync(notesHtmlFile, 'utf8').trim()
  const pubDate = new Date().toISOString().replace(/\.\d{3}Z$/, 'Z')
  const [feed, file] = SPARKLE_FEED
  const sparkle = join(dist, `${file}.sparkle`)
  if (!existsSync(sparkle)) {
    throw new Error(`No Sparkle signature for ${file}`)
  }
  const { signature, length } = parseSparkleSignature(readFileSync(sparkle, 'utf8'))
  writeFileSync(join(dist, feed), appcast({ tag, build, file, notesHtml, pubDate, signature, length }))
  console.log(`Wrote ${feed} for ${tag}`)
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  try {
    main(process.argv.slice(2))
  } catch (error) {
    console.error(error.message)
    process.exit(1)
  }
}
