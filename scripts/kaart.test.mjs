// The page of a card (src-tauri/core/src/kaart/kaart.html), run with a document just large enough for it and
// a stand-in for the app that shows it. How it looks in a real browser is tried by scripts/kaart-foto.py.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { test } from 'node:test'

// Another file can be named, to see that a test fails when a guard is taken out of the page.
const HTML = readFileSync(process.env.KAART ?? join(import.meta.dirname, '../src-tauri/core/src/kaart/kaart.html'), 'utf8')
const SCRIPT = /<script>([\s\S]*?)<\/script>/.exec(HTML)[1]
const BODY = /<body>([\s\S]*?)<script>/.exec(HTML)[1]

// What the page may make. A text of a card never makes an element of its own.
const MAY_BE_MADE = new Set('div section ul li h2 p span s dl dt dd table thead tbody tfoot tr th td button svg path'.split(' '))

class Node {
  constructor(document, name) {
    Object.assign(this, { document, name, children: [], parentNode: null, attributes: {}, listeners: {}, className: '', words: '', off: false, hidden: false })
    this.style = { setProperty: (key, value) => { this.style[key] = value } }
  }
  get firstChild() { return this.children[0] ?? null }
  appendChild(child) {
    child.parentNode?.removeChild(child)
    child.parentNode = this
    this.children.push(child)
    return child
  }
  removeChild(child) {
    this.children = this.children.filter((one) => one !== child)
    child.parentNode = null
    return child
  }
  setAttribute(name, value) {
    assert.ok(!/^on|^href$|^src$|^style$/i.test(name), `the page sets ${name}`)
    this.attributes[name] = String(value)
  }
  addEventListener(type, handler) { (this.listeners[type] ??= []).push(handler) }
  get textContent() { return this.name === '#text' ? this.words : this.children.map((one) => one.textContent).join('') }
  set textContent(value) {
    this.children = []
    if (value !== '') this.appendChild(Object.assign(new Node(this.document, '#text'), { words: String(value) }))
  }
  set innerHTML(_) { throw new Error('the page writes HTML') }
  set outerHTML(_) { throw new Error('the page writes HTML') }
  insertAdjacentHTML() { throw new Error('the page writes HTML') }
  get disabled() { return this.off }
  set disabled(off) {
    this.off = off
    if (off && this.document.activeElement === this) this.document.activeElement = this.document.body
  }
  focus() { if (this.shown && !this.off) this.document.activeElement = this }
  get shown() { return !this.hidden && (this.parentNode ? this.parentNode.shown : this === this.document.body) }
  get usable() { return this.shown && !this.off }
  click(event = {}) { if (this.usable) this.fire(event) }
  // A press past the button: what a press does that comes when it is off already.
  fire(event = {}) { for (const one of this.listeners.click ?? []) one({ target: this, detail: 1, ...event }) }
  all(test) { return [...(test(this) ? [this] : []), ...this.children.flatMap((one) => one.all(test))] }
  look(name) { return this.all((one) => one.className.split(' ').includes(name)) }
  // Everything that can be read, one text on a line.
  get lines() {
    if (this.hidden) return []
    if (this.name === '#text') return [this.words]
    return this.children.flatMap((one) => one.lines)
  }
}

function documentOf(html) {
  const document = { hasFocus: () => document.here, here: true, made: [] }
  document.createElement = (name) => {
    assert.ok(MAY_BE_MADE.has(name), `the page makes a ${name}`)
    document.made.push(name)
    return new Node(document, name)
  }
  document.createElementNS = (_, name) => document.createElement(name)
  document.createTextNode = (words) => Object.assign(new Node(document, '#text'), { words })
  document.body = document.activeElement = new Node(document, 'body')
  document.documentElement = new Node(document, 'html')
  document.documentElement.getBoundingClientRect = () => ({ height: 240 })
  let at = document.body
  for (const [, close, name, attributes, words] of html.matchAll(/<(\/?)([a-z0-9]+)([^>]*)>|([^<]+)/g)) {
    if (words !== undefined) {
      if (words.trim()) at.appendChild(document.createTextNode(words))
    } else if (close) {
      at = at.parentNode
    } else {
      const node = at.appendChild(new Node(document, name))
      for (const [, key, value] of attributes.matchAll(/([a-z-]+)(?:="([^"]*)")?/g)) {
        if (key === 'class') node.className = value
        else if (key === 'hidden') node.hidden = true
        else if (key === 'id') node.id = value
        else node.attributes[key] = value ?? ''
      }
      at = node
    }
  }
  assert.equal(at, document.body)
  document.getElementById = (id) => document.body.all((one) => one.id === id)[0] ?? null
  return document
}

const settle = async () => { for (let i = 0; i < 5; i++) await new Promise((done) => setImmediate(done)) }

const ALL = { serverTools: {}, message: { text: {} } }

// The page in an app that can do what `can` says.
async function open(can = ALL, context = { theme: 'dark' }) {
  const document = documentOf(BODY)
  const sent = []
  let clock = 0
  let later = []
  let deliver
  const parent = { postMessage: (message) => sent.push(message) }
  const window = {
    parent,
    addEventListener: (type, handler) => { if (type === 'message') deliver = handler },
    setTimeout: (work, millis) => { later.push({ work, at: clock + millis }) },
  }
  new Function('window', 'document', SCRIPT)(window, document)
  const page = {
    document,
    sent,
    el: (id) => document.getElementById(id),
    get lines() { return document.body.lines },
    get status() { return page.el('status').textContent },
    get sheet() { return page.el('sheet') },
    receive: async (data, source = parent) => { deliver({ source, data }); await settle() },
    asked: (method) => sent.filter((one) => one.method === method && one.id !== undefined),
    get calls() { return page.asked('tools/call') },
    get messages() { return page.asked('ui/message').map((one) => one.params.content[0].text) },
    answer: (request, result) => page.receive({ jsonrpc: '2.0', id: request.id, result }),
    fail: (request, message) => page.receive({ jsonrpc: '2.0', id: request.id, error: { code: -32000, message } }),
    give: (result) => page.receive({ jsonrpc: '2.0', method: 'ui/notifications/tool-result', params: result }),
    pass: async (millis) => {
      clock += millis
      const now = later.filter((one) => one.at <= clock)
      later = later.filter((one) => one.at > clock)
      for (const one of now) one.work()
      await settle()
    },
  }
  const start = page.asked('ui/initialize')[0]
  assert.equal(sent.length, 1, 'nothing is said before the app answered')
  assert.equal(start.params.protocolVersion, '2026-01-26')
  assert.deepEqual(start.params.appCapabilities, { availableDisplayModes: ['inline'] })
  await page.answer(start, { protocolVersion: '2026-01-26', hostInfo: { name: 'test', version: '1' }, hostCapabilities: can, hostContext: context })
  assert.ok(sent.some((one) => one.method === 'ui/notifications/initialized' && one.id === undefined))
  return page
}

const answerOf = (kaart, more) => ({ content: [{ type: 'text', text: 'Voor het model.' }], _meta: { 'eb-mcp/kaart': kaart }, ...more })

const booking = (more) => ({
  vorm: 1,
  titel: 'Voorstel 4417',
  kop: [{ label: 'Bedrijf', waarde: 'Noordduin Verhuur', vet: false }],
  vel: [{ soort: 'boven', titel: 'Houthandel De Eik', onder: ['Factuur HE-26-4417'], rechts: '€ 1.284,29' }],
  noten: [{ tekst: 'Gewoon.' }, { tekst: 'Lees dit.', lezen: true }],
  knop: { tekst: 'Boeken in de chat', onder: 'Je krijgt één vraag.', zin: 'Boek voorstel 4417.' },
  melding: null,
  kaarten: [],
  opnieuw: { tool: 'eb__voorstel_tonen', argumenten: { voorstel_id: 4417 } },
  gezien: 'a'.repeat(64),
  ...more,
})

const shown = async (kaart = booking(), can = ALL) => {
  const page = await open(can)
  await page.give(answerOf(kaart))
  return page
}

test('holds itself shut, and has no way to write HTML or to make a link', () => {
  const policy = /http-equiv="Content-Security-Policy" content="([^"]*)"/.exec(HTML)[1]
  for (const part of ["default-src 'none'", "script-src 'sha256-__SCRIPT_HASH__'", "style-src 'sha256-__STYLE_HASH__'", "connect-src 'none'", "form-action 'none'", "base-uri 'none'", "frame-src 'none'", 'img-src data:']) assert.ok(policy.includes(part), part)
  assert.ok(!policy.includes('unsafe'))
  assert.ok(HTML.startsWith('<!DOCTYPE html>\n<html lang="nl">'))
  assert.equal(HTML.match(/<script/g).length, 1)
  assert.equal(HTML.match(/<style/g).length, 1)
  assert.doesNotMatch(HTML, /\sstyle="|\son[a-z]+="|<a\s|<img|https?:\/\/(?!www\.w3\.org\/2000\/svg)/)
  assert.doesNotMatch(SCRIPT, /innerHTML|outerHTML|insertAdjacent|document\.write|DOMParser|eval\(|cssText|'href'|'src'/)
  assert.doesNotMatch(HTML, /[\u2013\u2014]/)
})

test('draws the facts, the notes, ignoring legacy actions', async () => {
  const page = await shown()
  assert.deepEqual(page.lines, ['Voorstel 4417', 'Bedrijf', 'Noordduin Verhuur', 'Houthandel De Eik', 'Factuur HE-26-4417', '€ 1.284,29', 'Gewoon.', 'Lees dit.'])
  assert.deepEqual(page.el('notes').look('read').map((one) => one.textContent), ['Lees dit.'])
  assert.equal(page.calls.length, 0, 'showing calls nothing')
  assert.equal(page.messages.length, 0)
})

test('draws every block', async () => {
  const blocks = {
    boven: [{ titel: 'De Eik', onder: ['een', 'twee'], rechts: '€ 1,00' }, ['De Eik', 'een', 'twee', '€ 1,00']],
    tabel: [
      { kolommen: [{ naam: 'Grootboek' }, { naam: 'Bedrag', rechts: true }], rijen: [{ cellen: [{ tekst: '4610 Vracht', klein: 'bezorgen' }, { tekst: '€ 50,00' }] }], voet: [{ cellen: [{ tekst: 'Totaal' }, { tekst: '€ 50,00' }], vet: true }] },
      ['Grootboek', 'Bedrag', '4610 Vracht', 'bezorgen', '€ 50,00', 'Totaal', '€ 50,00'],
    ],
    feiten: [{ titel: 'Wat er verandert', rijen: [{ label: 'E-mail', waarde: 'nieuw@x.example', was: 'oud@x.example' }, { label: 'Fax', waarde: '', was: '020' }, { label: 'Plaats', waarde: 'Oss' }] }, ['Wat er verandert', 'E-mail', 'was ', 'oud@x.example', ', nu ', 'nieuw@x.example', 'Fax', 'was ', '020', ', nu ', 'leeg', 'Plaats', 'Oss']],
    bestand: [{ tekst: 'factuur.pdf, 180 kB' }, ['factuur.pdf, 180 kB']],
    brief: [{ tekst: 'Beste,\n\nEen\nTwee' }, ['Beste,', 'Een\nTwee']],
    papier: [
      { titel: 'Factuur 1', van: 'Bouw', feiten: [{ label: 'Voor', waarde: 'Zorg' }], tabel: { kolommen: [{ naam: 'Wat' }, { naam: 'Bedrag', rechts: true }], rijen: [{ cellen: [{ tekst: 'Uur' }, { tekst: '€ 65,00' }] }] }, som: [{ label: 'Totaal', waarde: '€ 65,00', vet: true }], onder: ['Dank je'] },
      ['Factuur 1', 'Bouw', 'Voor', 'Zorg', 'Wat', 'Bedrag', 'Uur', '€ 65,00', 'Totaal', '€ 65,00', 'Dank je'],
    ],
    let_op: [{ titel: 'Het rekeningnummer verandert', tekst: 'Bel eerst.', rijen: [{ label: 'IBAN', waarde: 'NL02', was: 'NL91' }] }, ['Het rekeningnummer verandert', 'Bel eerst.', 'IBAN', 'was ', 'NL91', ', nu ', 'NL02']],
    dagen: [{ dagen: [{ dag: 'Maandag', regels: [{ naam: 'Camping', onder: 'Factuur 7', bedrag: '€ 2,00', bij: true, stand: 'Nog te verwerken' }, { naam: 'Garage', bedrag: '€ -1,00' }] }] }, ['Maandag', 'Camping', '€ 2,00', 'Factuur 7', 'Nog te verwerken', 'Garage', '€ -1,00']],
    eerder: [{ titel: 'Eerder', rijen: [{ links: 'Banden', onder: '3 november', rechts: '€ 512,00' }] }, ['Eerder', 'Banden', '€ 512,00', '3 november']],
    tekst: [{ tekst: 'Een regel', zacht: true }, ['Een regel']],
  }
  const form = readFileSync(join(import.meta.dirname, '../src-tauri/core/src/kaart/FORM.md'), 'utf8')
  assert.deepEqual([...form.matchAll(/^\| `([a-z_]+)` \|/gm)].map(([, name]) => name).filter((name) => name !== 'soort').sort(), Object.keys(blocks).sort(), 'every block of FORM.md is tried here')
  for (const [soort, [block, lines]] of Object.entries(blocks)) {
    const page = await shown(booking({ vel: [{ soort, ...block }] }))
    assert.deepEqual(page.sheet.lines, lines, soort)
    assert.ok(!page.lines.some((one) => one.includes('kan hier niet worden getoond')), soort)
    // Without any of its fields it stops nothing.
    const bare = await shown(booking({ vel: [{ soort }] }))
    assert.ok(bare.el('whole').shown, soort)
  }
  const page = await shown(booking({ vel: Object.entries(blocks).map(([soort, [block]]) => ({ soort, ...block })) }))
  assert.deepEqual(page.sheet.lines, Object.values(blocks).flatMap(([, lines]) => lines), 'in the order they come')
  assert.deepEqual(page.sheet.look('in').map((one) => one.textContent), ['€ 2,00'], 'only money that came in')
  assert.deepEqual(page.sheet.look('was').map((one) => one.name), ['s', 's', 's'])
})

test('a wide table says its middle columns below the first as well', async () => {
  const names = ['Omschrijving', 'Aantal', 'Prijs', 'Btw', 'Bedrag']
  const page = await shown(booking({ vel: [{ soort: 'tabel', kolommen: names.map((naam) => ({ naam })), rijen: [{ cellen: ['Mortel', '1', '€ 380,00', '', '€ 380,00'].map((tekst) => ({ tekst })) }] }] }))
  assert.equal(page.sheet.look('folded')[0].textContent, 'Aantal 1 Prijs € 380,00 ')
  assert.deepEqual(page.sheet.look('middle').map((one) => one.textContent), ['Aantal', 'Prijs', 'Btw', '1', '€ 380,00', ''])
})

test('texts of others stay text', async () => {
  const nasty = ['<img src=x onerror=alert(1)>', '</script><script>alert(1)</script>', 'Factuur \u202e00,1 \u2067x', 'a'.repeat(5000), '&lt;b&gt; &amp;', 'javascript:alert(1)']
  for (const one of nasty) {
    const vel = [
      { soort: 'boven', titel: one, onder: [one], rechts: one },
      { soort: 'tabel', kolommen: [{ naam: one }, { naam: one }, { naam: one }, { naam: one }], rijen: [{ cellen: [{ tekst: one, klein: one }, { tekst: one, klein: one }, { tekst: one }, { tekst: one }] }], voet: [{ cellen: [{ tekst: one }], vet: one }] },
      { soort: 'feiten', titel: one, rijen: [{ label: one, waarde: one, was: one }] },
      { soort: 'bestand', tekst: one },
      { soort: 'brief', tekst: one },
      { soort: 'papier', titel: one, van: one, feiten: [{ label: one, waarde: one }], tabel: { kolommen: [{ naam: one }], rijen: [{ cellen: [{ tekst: one }] }] }, som: [{ label: one, waarde: one }], onder: [one] },
      { soort: 'let_op', titel: one, tekst: one, rijen: [{ label: one, waarde: one, was: one }] },
      { soort: 'dagen', dagen: [{ dag: one, regels: [{ naam: one, onder: one, bedrag: one, stand: one, bij: one }] }] },
      { soort: 'eerder', titel: one, rijen: [{ links: one, onder: one, rechts: one }] },
      { soort: 'tekst', tekst: one },
    ]
    const page = await shown(booking({ titel: one, kop: [{ label: one, waarde: one }], vel, noten: [{ tekst: one }], knop: { tekst: one, onder: one, zin: 'Boek.' }, melding: { tekst: one }, kaarten: [{ kop: one, onder: one, rechts: one, stand: one, kaart: { vel } }] }))
    page.el('row-0').click()
    const own = new Set(['Opnieuw kijken', 'Sluiten', 'was ', ', nu ', ' '])
    const texts = page.document.body.all((node) => node.name === '#text' && node.shown !== false && !own.has(node.words))
    const theirs = texts.filter((node) => node.words !== 'De kaart wordt gelezen.')
    assert.ok(theirs.length > 100)
    for (const node of theirs) {
      assert.equal(node.words, one)
      // Each stands in a place of its own, that keeps a turning sign inside and breaks a long word.
      assert.ok(node.parentNode.className.split(' ').includes('d'), node.parentNode.className)
      if (one.length > 24) assert.ok(!node.parentNode.className.split(' ').includes('whole'))
    }
    // No text of a card came in a class or an attribute.
    for (const node of page.document.body.all((node) => node.name !== '#text')) {
      assert.ok(![node.className, node.id ?? '', ...Object.values(node.attributes)].some((value) => value.includes(one)))
    }
  }
  assert.match(HTML, /\.d \{ unicode-bidi: isolate; overflow-wrap: anywhere;/)
})

test('fields of another kind draw as empty ones', async () => {
  for (const odd of [null, 7, 'x', {}, [null, 3, 'x', [], {}], true]) {
    const page = await shown({ vorm: 1, titel: odd, kop: odd, vel: odd, noten: odd, knop: odd, melding: odd, kaarten: odd, opnieuw: odd, gezien: odd })
    assert.equal(page.el('whole').hidden, false)
    assert.equal(page.messages.length + page.calls.length, 0)
  }
})

test('says that something could not be shown', async () => {
  const line = 'Een deel van deze kaart kan hier niet worden getoond.'
  for (const more of [{ vel: [{ soort: 'hologram', tekst: 'x' }] }, { vel: [{ soort: 'constructor' }] }, { vel: [{ soort: 'toString' }] }, { vel: [null] }, { vel: ['tekst'] }, { vorm: 2 }]) {
    const page = await shown(booking(more))
    assert.ok(page.el('notes').lines.includes(line), JSON.stringify(more))
  }
  const page = await shown(booking({ vel: [{ soort: 'hologram' }, { soort: 'tekst', tekst: 'Wel.' }] }))
  assert.deepEqual(page.sheet.lines, ['Wel.'])
})

test('even a legacy card can only display data and receive status updates', async () => {
  for (const can of [ALL, {}]) {
    const page = await shown(booking(), can)
    assert.equal(page.document.body.all(node => node.name === 'button').length, 0)
    for (const tekst of ['Wacht op akkoord', 'Geweigerd', 'Intussen veranderd', 'Dit is uitgevoerd.']) {
      await page.give(answerOf(booking({ melding: { tekst } })))
      assert.equal(page.status, tekst)
    }
    await page.pass(300000)
    assert.equal(page.messages.length + page.calls.length, 0)
    assert.doesNotMatch(SCRIPT, /ui\/message|ui\/update-model-context|tools\/call/)
  }
})

const several = (more = {}, second = {}) => booking({
  vel: [], noten: [], knop: null,
  kaarten: [
    { kop: 'De Eik', onder: 'Factuur 1', rechts: '€ 1,00', stand: 'Wacht', kaart: booking({ opnieuw: null, gezien: null, knop: { tekst: 'Boeken in de chat', onder: 'Eén vraag.', zin: 'Boek de eerste.' } }) },
    { kop: 'Van Loon', onder: 'Factuur 2', rechts: '€ 2,00', stand: 'Wacht', kaart: booking({ opnieuw: null, gezien: null, vel: [{ soort: 'tekst', tekst: 'De tweede.' }], knop: { tekst: 'Boeken in de chat', zin: 'Boek de tweede.' }, ...second }) },
  ],
  ...more,
})

test('several cards open one at a time, without any action', async () => {
  const page = await shown(several())
  const rows = [0, 1].map((at) => page.el(`row-${at}`))
  const cards = [0, 1].map((at) => page.el(`card-${at}`))
  const open = () => rows.map((one) => one.attributes['aria-expanded'])
  assert.equal(page.sheet.shown, false)
  assert.deepEqual(rows.map((one) => one.attributes['aria-controls']), cards.map((one) => one.id))
  assert.deepEqual(rows[0].lines, ['De Eik', '€ 1,00', 'Factuur 1', 'Wacht'])
  assert.deepEqual(open(), ['false', 'false'])
  rows[0].click()
  assert.deepEqual(open(), ['true', 'false'])
  assert.ok(cards[0].lines.includes('Houthandel De Eik'))
  rows[1].click()
  assert.deepEqual(open(), ['false', 'true'])
  assert.deepEqual(cards.map((one) => one.shown), [false, true])
  assert.ok(cards[1].lines.includes('De tweede.'))
  assert.deepEqual(page.document.body.all(node => node.name === 'button').map(node => node.id), ['row-0', 'row-1'])
  rows[1].click()
  assert.deepEqual(open(), ['false', 'false'])
  assert.equal(page.messages.length + page.calls.length, 0)
})

test('an answer without a card is said plainly, and one that failed as an error', async () => {
  const page = await open()
  await page.give({ content: [{ type: 'text', text: '<b>Niets</b>' }, { type: 'image' }, { type: 'text', text: 'Twee' }] })
  assert.deepEqual(page.lines, ['<b>Niets</b>\nTwee'])
  assert.ok(!page.el('status').className.includes('bad'))
  await page.give({ isError: true, content: [{ type: 'text', text: 'Voorstel 1 is er niet.' }], _meta: { 'eb-mcp/kaart': booking() } })
  assert.deepEqual(page.lines, ['Voorstel 1 is er niet.'])
  assert.ok(page.el('status').className.includes('bad'))
  assert.equal(page.messages.length + page.calls.length, 0)
  await page.give({ isError: true })
  assert.deepEqual(page.lines, ['Dit is niet gelukt. De reden is niet gegeven.'])
  await page.give({})
  assert.deepEqual(page.lines, ['Er is niets om te laten zien.'])
})

test('talks to the app as it should', async () => {
  const page = await open(ALL, { theme: 'light', styles: { variables: { '--color-text-primary': '#123456', color: 'red' } } })
  const root = page.document.documentElement.style
  assert.equal(root.colorScheme, 'light')
  assert.equal(root['--color-text-primary'], '#123456')
  assert.equal(root.color, undefined)
  await page.receive({ jsonrpc: '2.0', method: 'ui/notifications/host-context-changed', params: { theme: 'dark' } })
  assert.equal(root.colorScheme, 'dark')
  assert.ok(page.sent.some((one) => one.method === 'ui/notifications/size-changed' && one.params.height === 240))
  for (const [id, method] of [[91, 'ping'], [92, 'ui/resource-teardown']]) {
    await page.receive({ jsonrpc: '2.0', id, method })
    assert.deepEqual(page.sent.at(-1), { jsonrpc: '2.0', id, result: {} })
  }
  await page.receive({ jsonrpc: '2.0', id: 93, method: 'other' })
  assert.equal(page.sent.at(-1).error.code, -32601)
  // Only the app itself is heard.
  await page.receive({ jsonrpc: '2.0', method: 'ui/notifications/tool-result', params: answerOf(booking()) }, {})
  assert.deepEqual(page.lines, ['De kaart wordt gelezen.'])
  await page.receive({ jsonrpc: '2.0', method: 'ui/notifications/tool-cancelled' })
  assert.deepEqual(page.lines, ['Het lezen van de kaart is gestopt.'])
})
