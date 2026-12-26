// Invented sample data for the demo entry (demo.html). Nothing here comes from a real administration: the
// companies, usernames, numbers and addresses are made up. Typed with the app's own interfaces so vue-tsc
// tells when a screen's data changes shape.
import type { AccountView, Rights, Settings } from '../lib/accounts'
import type { ApprovalDecision, ApprovalDetail, ApprovalRecord, ApprovalStatus, Proposal } from '../lib/approvals'
import type { ClientStatus } from '../lib/connect'
import type { EbEntry, Entry, McpEntry, Outcome, StatsView } from '../lib/log'
import type { ServerInfo } from '../lib/server'

/** Every time is counted back from the moment the page loads, so "12 min geleden" always reads right. */
const NOW = Date.now()
const MINUTE = 60_000
const minutesAgo = (n: number) => NOW - n * MINUTE

/** A day as the app's tools write it: "14-12-2026". */
function dutchDay(daysAgo = 0): string {
  const d = new Date(NOW - daysAgo * 24 * 60 * MINUTE)
  return `${String(d.getDate()).padStart(2, '0')}-${String(d.getMonth() + 1).padStart(2, '0')}-${d.getFullYear()}`
}
/** The same day as an AI client sends it: "2026-12-14". */
function isoDay(daysAgo = 0): string {
  const [d, m, y] = dutchDay(daysAgo).split('-')
  return `${y}-${m}-${d}`
}

const VERSION = '0.7.7'
const CLIENT = 'Claude'

// ---------------------------------------------------------------- accounts

const KORENBLOEM = 'De Korenbloem'
const NOORDLICHT = 'Studio Noordlicht'
const VAN_DIJK = 'Fietsenmaker Van Dijk'
const GROENRIJK = 'Groenrijk'

/** The administration's name at e-Boekhouden; the label above is what the user called the account. */
const ADMINISTRATION: Record<string, string> = {
  [KORENBLOEM]: 'Bakkerij De Korenbloem B.V.',
  [NOORDLICHT]: NOORDLICHT,
  [VAN_DIJK]: VAN_DIJK,
  [GROENRIJK]: 'Hoveniersbedrijf Groenrijk V.O.F.',
}

const ID: Record<string, string> = {
  [KORENBLOEM]: 'demo-korenbloem',
  [NOORDLICHT]: 'demo-noordlicht',
  [VAN_DIJK]: 'demo-van-dijk',
  [GROENRIJK]: 'demo-groenrijk',
}

const allAsk: Rights = { change: 'ask', delete: 'ask', send: 'ask', heavy: 'ask' }
const readOnly: Rights = { change: 'off', delete: 'off', send: 'off', heavy: 'off' }

function session(label: string, startedMin: number, usedMin: number): AccountView['session'] {
  return { accountId: ID[label]!, label, administration: ADMINISTRATION[label]!, startedAt: minutesAgo(startedMin), lastUsedAt: minutesAgo(usedMin), expired: false }
}

export const accounts: AccountView[] = [
  {
    id: ID[KORENBLOEM]!, label: KORENBLOEM, username: 'korenbloem', store: 'onePassword',
    opRef: 'op://demo/korenbloem', opTitle: 'e-Boekhouden Korenbloem', opVault: 'Administratie',
    administration: ADMINISTRATION[KORENBLOEM]!, rights: allAsk, session: session(KORENBLOEM, 62, 14), signingIn: false, signin: null,
  },
  {
    id: ID[NOORDLICHT]!, label: NOORDLICHT, username: 'studio.noordlicht', store: 'system',
    opRef: null, opTitle: null, opVault: null,
    // Vrij boeken: bookings go at once, the rest still asks.
    administration: NOORDLICHT, rights: { ...allAsk, change: 'auto' }, session: session(NOORDLICHT, 47, 3), signingIn: false, signin: null,
  },
  {
    id: ID[VAN_DIJK]!, label: VAN_DIJK, username: 'vandijk.fietsen', store: 'onePassword',
    opRef: 'op://demo/vandijk', opTitle: 'e-Boekhouden Van Dijk', opVault: 'Klanten',
    administration: VAN_DIJK, rights: readOnly, session: session(VAN_DIJK, 41, 37), signingIn: false, signin: null,
  },
  {
    id: ID[GROENRIJK]!, label: GROENRIJK, username: 'groenrijk', store: 'system',
    opRef: null, opTitle: null, opVault: null,
    administration: ADMINISTRATION[GROENRIJK]!, rights: { ...allAsk, change: 'off' }, session: null, signingIn: false, signin: null,
  },
]

export const settings: Settings = {
  idleMinutes: 60, keepSignedIn: false, appearance: 'system', showInDock: true, notifyApprovals: true, waitForApproval: false, waitMinutes: 5, historyDays: 90, requestDays: 14,
}

/** 187: the number of tools the README gives for the real server. */
export const serverInfo: ServerInfo = { url: 'http://127.0.0.1:47821/mcp', tokenTail: 'd3m0', running: true, error: null, sessions: 1, toolCount: 187 }

export const clients: ClientStatus[] = [
  { client: 'claude', path: '~/Library/Application Support/Claude/claude_desktop_config.json', state: 'linked', error: null },
  { client: 'claudeCode', path: '~/.claude.json', state: 'none', error: null },
  { client: 'cursor', path: '~/.cursor/mcp.json', state: 'none', error: null },
  { client: 'codex', path: '~/.codex/config.toml', state: 'none', error: null },
]

// ---------------------------------------------------------------- the request log

interface EbSpec {
  method?: string
  path: string
  query?: [string, string][]
  status?: number
  ms: number
  bytes: number
  rows?: number
  response?: unknown
  /** Made after the approval, not while preparing the proposal. */
  exec?: boolean
}

interface CallSpec {
  agoMin: number
  tool: string
  args: unknown
  account: string | null
  bytes: number
  outcome?: Outcome
  error?: string
  result?: unknown
  eb?: EbSpec[]
  proposal?: number
  /** The change went up for approval: how long the user took, or null while it still waits. */
  waitMs?: number | null
}

/** EB MCP's own time around its e-Boekhouden calls. */
const OVERHEAD_MS = 14

const entries: Entry[] = []
let nextId = 2301

/** One MCP call with the e-Boekhouden calls it made, numbered and timed the way the app's log does it. */
function call(spec: CallSpec): McpEntry {
  const id = nextId++
  // Off the whole minute by a fixed amount per call, so the times do not all end on the same second.
  const at = minutesAgo(spec.agoMin) - ((id * 7919) % 53_000)
  const prep = (spec.eb ?? []).filter((c) => !c.exec)
  const exec = (spec.eb ?? []).filter((c) => c.exec)
  const sum = (list: EbSpec[]) => list.reduce((n, c) => n + c.ms, 0)
  const prepMs = sum(prep) + OVERHEAD_MS
  const waits = spec.waitMs !== undefined
  const waitStartedAt = waits ? at + prepMs : null
  const waitEndedAt = waitStartedAt !== null && spec.waitMs != null ? waitStartedAt + spec.waitMs : null
  const execMs = exec.length ? sum(exec) + OVERHEAD_MS : 0
  const children: EbEntry[] = []
  const add = (list: EbSpec[], from: number) => {
    let start = from
    for (const c of list) {
      children.push({
        kind: 'eb', id: nextId++, at: start, parent: id, client: CLIENT, account: spec.account,
        method: c.method ?? 'GET', path: c.path, query: c.query ?? [], status: c.status ?? 200, durationMs: c.ms, bytes: c.bytes,
        rows: c.rows ?? null, error: null,
        headers: [['Host', 'secure20.e-boekhouden.nl'], ['Accept', 'application/json'], ['Cookie', '••••••••'], ['Authorization', '••••••••'], ['User-Agent', `EB MCP/${VERSION}`]],
        response: c.response, truncated: false, version: VERSION,
      })
      start += c.ms
    }
  }
  add(prep, at + 6)
  if (waitEndedAt !== null) add(exec, waitEndedAt + 6)
  const waitedMs = waitEndedAt !== null && waitStartedAt !== null ? waitEndedAt - waitStartedAt : 0
  const entry: McpEntry = {
    kind: 'mcp', id, at, client: CLIENT, tool: spec.tool, args: spec.args, account: spec.account,
    outcome: spec.outcome ?? 'ok', durationMs: prepMs + waitedMs + execMs, bytes: spec.bytes, error: spec.error ?? null,
    calls: children.map((c) => c.id), result: spec.result, proposal: spec.proposal, version: VERSION,
    waitStartedAt, waitEndedAt, waitedMs,
  }
  entries.push(entry, ...children)
  return entry
}

const ledgers: EbSpec = { path: 'grootboekrekening/gridtable', ms: 212, bytes: 18_412, rows: 86 }
const vatCodes: EbSpec = { path: 'btwcode/selectlist', ms: 96, bytes: 2_180, rows: 14 }

call({ agoMin: 58, tool: 'status', args: {}, account: null, bytes: 1_240, result: { accounts: 4, ingelogd: 3 } })
call({ agoMin: 57, tool: 'grootboek', args: { account: KORENBLOEM }, account: KORENBLOEM, bytes: 9_860, eb: [ledgers] })
call({
  agoMin: 55, tool: 'bankregels', args: { account: KORENBLOEM }, account: KORENBLOEM, bytes: 4_310,
  eb: [{ path: 'bankregel/gridtable', query: [['verwerkt', 'false']], ms: 348, bytes: 6_920, rows: 12 }],
})
const paid = call({
  agoMin: 52, tool: 'mutatie_toevoegen', account: KORENBLOEM, bytes: 612, proposal: 38, waitMs: 47_300,
  args: {
    account: KORENBLOEM, soort: 'factuurbetaling_ontvangen', datum: isoDay(1), rekening: '1010', bankregel_id: 90_412,
    betalingen: [{ relatie_id: 204, factuur: '2026-0311', bedrag: 367.5 }],
  },
  result: { status: 'uitgevoerd', voorstel_id: 38, data: { mutNr: 2318 } },
  eb: [
    ledgers,
    { path: 'bankregel/90412', ms: 121, bytes: 742 },
    { path: 'openpost/gridtable/openpost', query: [['relatieId', '204']], ms: 264, bytes: 3_104, rows: 3 },
    { method: 'POST', path: 'mutatie', ms: 388, bytes: 214, response: { mutNr: 2318 }, exec: true },
    { path: 'mutatie/nr/2318/model', ms: 142, bytes: 1_876, exec: true },
  ],
})
const customer = call({
  agoMin: 49, tool: 'relatie_toevoegen', account: KORENBLOEM, bytes: 498, proposal: 39, waitMs: 12_400,
  args: { account: KORENBLOEM, naam: 'Café Het Stadsplein', code: 'STAD01', plaats: 'Amersfoort', email: 'inkoop@example.nl' },
  result: { status: 'uitgevoerd', voorstel_id: 39, data: { id: 211 } },
  eb: [
    { path: 'relatie/search', query: [['q', 'Stadsplein']], ms: 174, bytes: 96, rows: 0 },
    { method: 'POST', path: 'relatie/model', ms: 301, bytes: 188, response: { id: 211 }, exec: true },
  ],
})
call({
  agoMin: 44, tool: 'facturen', args: { account: NOORDLICHT, van: isoDay(30), tot: isoDay() }, account: NOORDLICHT, bytes: 11_904,
  eb: [{ path: 'factuur/normaal/gridtable', query: [['offset', '0'], ['limit', '50']], ms: 412, bytes: 21_660, rows: 25 }],
})
const expense = call({
  agoMin: 43, tool: 'mutatie_toevoegen', account: NOORDLICHT, bytes: 540, proposal: 40,
  args: {
    account: NOORDLICHT, soort: 'geld_uitgegeven', datum: isoDay(), rekening: '1010', omschrijving: 'Lettertypelicentie, jaarabonnement',
    regels: [{ tegenrekening: '4810', bedrag: 228, btw_code: 'HOOG_INK_21' }],
  },
  result: { status: 'uitgevoerd', data: { mutNr: 874 } },
  eb: [ledgers, vatCodes, { method: 'POST', path: 'mutatie', ms: 356, bytes: 208, response: { mutNr: 874 } }],
})
call({
  agoMin: 38, tool: 'mutaties', args: { account: VAN_DIJK, van: isoDay(90), tot: isoDay() }, account: VAN_DIJK, bytes: 48_230,
  eb: [{ path: 'mutatie/gridtable', query: [['offset', '0'], ['limit', '100']], ms: 1_420, bytes: 96_480, rows: 100 }],
})
call({
  agoMin: 37, tool: 'winst_en_verlies', args: { account: VAN_DIJK, jaar: new Date(NOW).getFullYear() }, account: VAN_DIJK, bytes: 6_112,
  eb: [{ path: 'rapportage/winstverlies', query: [['jaar', String(new Date(NOW).getFullYear())]], ms: 684, bytes: 12_940, rows: 31 }],
})
call({
  agoMin: 31, tool: 'btw', args: { account: GROENRIJK }, account: GROENRIJK, bytes: 164, outcome: 'error',
  error: `${GROENRIJK} is niet ingelogd in EB MCP. Log het account in met inloggen, of in de app bij Accounts.`,
})
const purchase = call({
  agoMin: 26, tool: 'mutatie_toevoegen', account: KORENBLOEM, bytes: 418, proposal: 41, waitMs: null, outcome: 'waiting',
  args: {
    account: KORENBLOEM, soort: 'factuur_ontvangen', datum: isoDay(3), rekening: '1600', relatie_id: 187, factuur: 'ZH-2026-1187', termijn: 30,
    omschrijving: 'Meel en gist, levering week 50', bedragen: 'excl',
    regels: [
      { tegenrekening: '7000', bedrag: 1840, btw_code: 'LAAG_INK_9' },
      { tegenrekening: '4610', bedrag: 65, btw_code: 'HOOG_INK_21' },
    ],
  },
  result: { status: 'wacht', voorstel_id: 41 },
  eb: [ledgers, vatCodes, { path: 'relatie/187', ms: 133, bytes: 1_284 }],
})
call({
  agoMin: 21, tool: 'open_posten', args: { account: NOORDLICHT, soort: 'debiteuren' }, account: NOORDLICHT, bytes: 3_480,
  eb: [{ path: 'openpost/gridtable/openpost', query: [['soort', 'debiteuren']], ms: 296, bytes: 5_870, rows: 7 }],
})
const invoice = call({
  agoMin: 14, tool: 'factuur_toevoegen', account: KORENBLOEM, bytes: 436, proposal: 42, waitMs: null, outcome: 'waiting',
  args: {
    account: KORENBLOEM, relatie_id: 211, datum: isoDay(), termijn: 14, boeken: true,
    regels: [
      { aantal: 120, omschrijving: 'Desembrood wit', prijs: 2.35, btw_code: 'LAAG_VERK_9' },
      { aantal: 80, omschrijving: 'Krentenbol', prijs: 0.85, btw_code: 'LAAG_VERK_9' },
      { aantal: 1, omschrijving: 'Bezorging week 50', prijs: 17.5, btw_code: 'HOOG_VERK_21' },
    ],
  },
  result: { status: 'wacht', voorstel_id: 42 },
  eb: [
    { path: 'factuur/nextfactuurnummer', ms: 88, bytes: 42 },
    { path: 'factuursjabloon/active', ms: 104, bytes: 1_920, rows: 2 },
    { path: 'relatie/211', ms: 127, bytes: 1_310 },
  ],
})
call({
  agoMin: 9, tool: 'relaties', args: { account: NOORDLICHT, zoek: 'papierwerk' }, account: NOORDLICHT, bytes: 1_062,
  eb: [{ path: 'relatie/gridtable', query: [['q', 'papierwerk']], ms: 238, bytes: 1_844, rows: 2 }],
})
const mail = call({
  agoMin: 6, tool: 'factuur_mailen', account: NOORDLICHT, bytes: 402, proposal: 43, waitMs: null, outcome: 'waiting',
  args: { account: NOORDLICHT, id: 5141, aan: 'administratie@example.nl' },
  result: { status: 'wacht', voorstel_id: 43 },
  eb: [{ path: 'factuur/5141', ms: 156, bytes: 3_420 }, { path: 'emailsjabloon/gridtable', ms: 118, bytes: 2_260, rows: 3 }],
})
const removal = call({
  agoMin: 3, tool: 'relatie_verwijderen', account: NOORDLICHT, bytes: 388, proposal: 44, waitMs: null, outcome: 'waiting',
  args: { account: NOORDLICHT, id: 96 },
  result: { status: 'wacht', voorstel_id: 44 },
  eb: [{ path: 'relatie/96', ms: 141, bytes: 1_198 }],
})

/** Newest first, as the app lists them. */
export const logEntries: Entry[] = [...entries].reverse()

/** The call the Verzoeken screenshot opens: an approved booking, so its detail shows the wait and both phases. */
export const SHOWCASE_ENTRY = paid.id

// ---------------------------------------------------------------- Akkoord

interface RecordSpec {
  id: number
  account: string
  tool: string
  title: string
  lines: [string, string][]
  danger?: boolean
  /** The log entry of the call that asked for it, when the log still holds it. */
  entry?: McpEntry
  askedAt?: number
  /** Null: still waits. */
  decision: ApprovalDecision | null
  status: ApprovalStatus
  decidedAfterMs?: number
  error?: string
  remark?: string
  bulk?: boolean
  body?: unknown
  result?: unknown
  note?: string
  revision?: number
  /** Its contents were cleaned up. */
  forgotten?: boolean
}

function record(spec: RecordSpec): ApprovalDetail {
  const askedAt = spec.entry?.waitStartedAt ?? spec.entry?.at ?? spec.askedAt ?? NOW
  return {
    id: spec.id, accountId: ID[spec.account]!, account: spec.account, client: CLIENT, tool: spec.tool, title: spec.title,
    ...(spec.forgotten ? { forgotten: true, client: '' } : {}),
    lines: spec.lines.map(([label, value]) => ({ label, value })), danger: spec.danger ?? false, askedAt,
    decidedAt: spec.decision === null ? null : askedAt + (spec.decidedAfterMs ?? spec.entry?.waitedMs ?? 0),
    decision: spec.decision, status: spec.status, error: spec.error ?? null, note: spec.note ?? null, remark: spec.remark ?? null,
    version: VERSION, bulk: spec.bulk ?? false, revision: spec.revision ?? 1,
    args: spec.entry?.args ?? {}, body: spec.body ?? null, result: spec.result ?? spec.entry?.result ?? null,
  }
}

const HOUR = 60

/** Every proposal, oldest first. */
const records: ApprovalDetail[] = [
  // Longer ago than the history keeps contents.
  record({
    id: 12, account: NOORDLICHT, tool: 'factuur_mailen', title: 'Factuur mailen', danger: true, askedAt: minutesAgo(120 * 24 * HOUR), lines: [],
    decision: 'approved', status: 'done', decidedAfterMs: 60_000, forgotten: true,
  }),
  // Nobody knows what came of it, and nobody looked yet.
  record({
    id: 32, account: NOORDLICHT, tool: 'factuur_mailen', title: 'Factuur «2026-0139» mailen naar «inkoop@example.nl»', danger: true, askedAt: minutesAgo(49 * HOUR),
    lines: [['Aan', '«inkoop@example.nl»'], ['Onderwerp', '«Factuur 2026-0139 van Studio Noordlicht»'], ['Bijlage', 'factuur «2026-0139» als pdf']],
    decision: 'approved', status: 'unknown', decidedAfterMs: 42_000,
    note: 'Er kwam geen duidelijk antwoord van e-Boekhouden. De mail kan dus al verstuurd zijn. Kijk eerst in e-Boekhouden bij wat er is verstuurd.',
  }),
  record({
    id: 33, account: KORENBLOEM, tool: 'relatie_wijzigen', title: 'Relatie wijzigen: «Zorgcentrum De Linde»', askedAt: minutesAgo(27 * HOUR),
    lines: [['Relatie', '«Zorgcentrum De Linde»'], ['Betalingstermijn', '14 dagen wordt 30 dagen'], ['E-mail', '«crediteuren@example.nl»']],
    decision: 'approved', status: 'done', decidedAfterMs: 95_000, bulk: true,
  }),
  record({
    id: 34, account: NOORDLICHT, tool: 'mutatie_toevoegen', title: 'Mutatie toevoegen: Memoriaal', askedAt: minutesAgo(26 * HOUR),
    lines: [['Soort', 'Memoriaal'], ['Datum', dutchDay(1)], ['Omschrijving', '«Afschrijving camera-uitrusting, december»'], ['Regel 1', '185,00 op «4300 Afschrijvingen», btw «Geen btw»'], ['Totaal', '185,00']],
    decision: 'auto', status: 'done',
  }),
  record({
    id: 35, account: KORENBLOEM, tool: 'factuur_toevoegen', title: 'Factuur «2026-0316» toevoegen', askedAt: minutesAgo(25 * HOUR),
    lines: [['Relatie', '198 «Hotel De Eik»'], ['Factuurnummer', '«2026-0316»'], ['Datum', dutchDay(1)], ['Betalingstermijn', '14 dagen'], ['Boeken', 'meteen als mutatie Factuur verstuurd']],
    decision: 'approved', status: 'failed', decidedAfterMs: 38_000, error: 'e-Boekhouden weigerde de factuur: «factuurnummer 2026-0316 bestaat al.»',
  }),
  record({
    id: 36, account: KORENBLOEM, tool: 'mutatie_toevoegen', title: 'Mutatie toevoegen: Factuur ontvangen', askedAt: minutesAgo(24 * HOUR),
    lines: [['Soort', 'Factuur ontvangen'], ['Datum', dutchDay(1)], ['Rekening', '«1600 Crediteuren»'], ['Factuur', '«KV-88214»'], ['Bedragen', 'excl. btw'], ['Regel 1', '412,00 op «4610 Vrachtkosten», btw «BTW hoog 21% inkopen»'], ['Totaal', '498,52']],
    decision: 'returned', status: 'returned', decidedAfterMs: 140_000, remark: 'Dit is onderhoud aan de oven, geen vracht. Boek het op 4500 Onderhoud inventaris.',
  }),
  record({
    id: 37, account: NOORDLICHT, tool: 'mutatie_verwijderen', title: 'Mutatie 861 verwijderen', danger: true, askedAt: minutesAgo(22 * HOUR),
    lines: [['Mutatie', 'nr 861'], ['Soort', 'Geld uitgegeven'], ['Datum', dutchDay(6)], ['Bedrag', '49,00'], ['Rekening', '«1010 Bank» tegen «4810 Software en licenties»'], ['Omschrijving', '«Stockfoto-abonnement»']],
    decision: 'refused', status: 'refused', decidedAfterMs: 21_000,
  }),
  record({
    id: 38, account: KORENBLOEM, tool: 'mutatie_toevoegen', title: 'Mutatie toevoegen: Factuurbetaling ontvangen', entry: paid,
    lines: [['Soort', 'Factuurbetaling ontvangen'], ['Datum', dutchDay(1)], ['Rekening', '«1010 Bank»'], ['Betaling 1', '367,50 van relatie 204 «Zorgcentrum De Linde», factuur «2026-0311»'], ['Totaal', '367,50'], ['Bankregel', `deze boeking verwerkt hem: 367,50 van ${dutchDay(1)} (id 90412): «Zorgcentrum De Linde, factuur 2026-0311»`]],
    decision: 'approved', status: 'done', body: { soort: 'FactuurbetalingOntvangen', rekening: '1010', bankregelId: 90_412 },
  }),
  record({
    id: 39, account: KORENBLOEM, tool: 'relatie_toevoegen', title: 'Relatie toevoegen: «Café Het Stadsplein»', entry: customer,
    lines: [['Naam', '«Café Het Stadsplein»'], ['Code', '«STAD01»'], ['Plaats', '«Amersfoort»'], ['E-mail', '«inkoop@example.nl»']],
    decision: 'approved', status: 'done',
  }),
  record({
    id: 40, account: NOORDLICHT, tool: 'mutatie_toevoegen', title: 'Mutatie toevoegen: Geld uitgegeven', entry: expense,
    lines: [['Soort', 'Geld uitgegeven'], ['Datum', dutchDay()], ['Rekening', '«1010 Bank»'], ['Omschrijving', '«Lettertypelicentie, jaarabonnement»'], ['Bedragen', 'incl. btw'], ['Regel 1', '228,00 op «4810 Software en licenties», btw «BTW hoog 21% inkopen»'], ['Totaal', '228,00']],
    decision: 'auto', status: 'done',
  }),
  record({
    id: 41, account: KORENBLOEM, tool: 'mutatie_toevoegen', title: 'Mutatie toevoegen: Factuur ontvangen', entry: purchase,
    lines: [
      ['Soort', 'Factuur ontvangen'], ['Datum', dutchDay(3)], ['Rekening', '«1600 Crediteuren»'], ['Relatie', '187 «Molen De Hoop»'], ['Factuur', '«ZH-2026-1187»'],
      ['Betalingstermijn', '30 dagen'], ['Omschrijving', '«Meel en gist, levering week 50»'], ['Bedragen', 'excl. btw'],
      ['Regel 1', '1.840,00 op «7000 Inkopen grondstoffen», btw «BTW laag 9% inkopen»'], ['Regel 2', '65,00 op «4610 Vrachtkosten», btw «BTW hoog 21% inkopen»'], ['Totaal', '2.084,25'],
    ],
    decision: null, status: 'waiting',
  }),
  record({
    id: 42, account: KORENBLOEM, tool: 'factuur_toevoegen', title: 'Factuur «2026-0318» toevoegen', entry: invoice,
    lines: [
      ['Relatie', '211 «Café Het Stadsplein»'], ['Factuurnummer', '«2026-0318»'], ['Datum', dutchDay()], ['Betalingstermijn', '14 dagen'], ['Factuursjabloon', '«Standaard»'],
      ['Regel 1', '120 x voor 2,35 per stuk excl. btw (btw «BTW laag 9% verkopen»), op «8000 Omzet»: «Desembrood wit»'], ['Regel 2', '80 x voor 0,85 per stuk excl. btw (btw «BTW laag 9% verkopen»), op «8000 Omzet»: «Krentenbol»'],
      ['Regel 3', '1 x voor 17,50 per stuk excl. btw (btw «BTW hoog 21% verkopen»), op «8000 Omzet»: «Bezorging week 50»'], ['Totaal incl. btw', '402,68'], ['Totaal excl. btw', '367,50'], ['Boeken', 'meteen als mutatie Factuur verstuurd'],
    ],
    decision: null, status: 'waiting',
  }),
  record({
    id: 43, account: NOORDLICHT, tool: 'factuur_mailen', title: 'Factuur «2026-0141» mailen naar «administratie@example.nl»', danger: true, entry: mail, revision: 2,
    lines: [
      // A look after the first yes found something else: it waits again, as another version.
      ['Let op, veranderd', 'in e-Boekhouden is dit nu anders dan wat je eerder zag. Er is niets verstuurd.\ntotaal van de factuur: was 1.210,00, is nu 1.089,00'],
      ['Aan', '«administratie@example.nl»'], ['Van', '«Studio Noordlicht» <«facturen@example.nl»>'], ['Onderwerp', '«Factuur 2026-0141 van Studio Noordlicht»'],
      ['Bericht', '«Beste administratie, in de bijlage vind je factuur 2026-0141 voor het ontwerp van de jaarkalender. Met vriendelijke groet, Studio Noordlicht»'],
      ['Bijlage', 'factuur «2026-0141» als pdf'], ['Gevolg', 'dit verstuurt echte e-mail en is niet terug te draaien'],
    ],
    decision: null, status: 'waiting',
  }),
  record({
    id: 44, account: NOORDLICHT, tool: 'relatie_verwijderen', title: 'Relatie verwijderen: «Drukkerij Papierwerk (dubbel)»', danger: true, entry: removal,
    lines: [
      ['Relatie', '«Drukkerij Papierwerk (dubbel)»'], ['Code', '«DRUK02»'], ['Plaats', '«Zwolle»'],
      ['Gevolg', 'de relatie verdwijnt uit de administratie; dit is niet terug te draaien. e-Boekhouden kan weigeren als er nog boekingen aan hangen.'],
    ],
    decision: null, status: 'waiting',
  }),
]

/** One proposal with its technical data, as `approval_get` gives it. */
export function approvalRecord(id: number): ApprovalDetail | undefined {
  return records.find((r) => r.id === id)
}

function withoutTech(detail: ApprovalDetail): ApprovalRecord {
  const { args: _args, body: _body, result: _result, ...rest } = detail
  return rest
}

/** Newest first. */
export const history: ApprovalRecord[] = [...records].reverse().map(withoutTech)

/** The waiting ones, oldest first. */
export const queue: Proposal[] = records.filter((r) => r.status === 'waiting').map((r) => ({
  id: r.id, accountId: r.accountId, account: r.account, client: r.client, tool: r.tool, title: r.title, lines: r.lines, danger: r.danger, askedAt: r.askedAt, revision: r.revision, expiresAt: r.askedAt + 7 * 24 * 60 * MINUTE,
}))

// ---------------------------------------------------------------- the dashboard's counts, from the same log

const mcpCalls = logEntries.filter((e): e is McpEntry => e.kind === 'mcp')
const ebCalls = logEntries.filter((e): e is EbEntry => e.kind === 'eb')

function tally(names: (string | null)[]): Map<string, number> {
  const map = new Map<string, number>()
  for (const name of names) if (name) map.set(name, (map.get(name) ?? 0) + 1)
  return map
}

function named(of: (entry: McpEntry) => string | null): StatsView['tools'] {
  return [...tally(mcpCalls.map(of))].map(([name, count]) => ({
    name, count, eb: mcpCalls.filter((e) => of(e) === name).reduce((n, e) => n + e.calls.length, 0),
  })).sort((a, b) => b.count - a.count)
}

const ebDurations = ebCalls.map((e) => e.durationMs).sort((a, b) => a - b)
const errors = mcpCalls.filter((e) => e.outcome === 'error').length
const thisHour = Math.floor(NOW / 3_600_000)

export const stats: StatsView = {
  startedAt: minutesAgo(63), mcp: mcpCalls.length, eb: ebCalls.length, errors,
  bytesIn: ebCalls.reduce((n, e) => n + e.bytes, 0), bytesOut: mcpCalls.reduce((n, e) => n + e.bytes, 0),
  avgMs: Math.round(ebDurations.reduce((n, ms) => n + ms, 0) / ebDurations.length), p95Ms: ebDurations[Math.floor(ebDurations.length * 0.95)] ?? 0,
  minutes: [], hours: [[thisHour, { eb: ebCalls.length, mcp: mcpCalls.length, errors }]], hoursFrom: thisHour,
  endpoints: [...tally(ebCalls.map((e) => e.path))].map(([path, count]) => {
    const own = ebCalls.filter((e) => e.path === path)
    return {
      path, count, avgMs: Math.round(own.reduce((n, e) => n + e.durationMs, 0) / count), p95Ms: Math.max(...own.map((e) => e.durationMs)),
      errors: 0, bytes: own.reduce((n, e) => n + e.bytes, 0),
    }
  }).sort((a, b) => b.count - a.count),
  tools: named((e) => e.tool), clients: named((e) => e.client), accounts: named((e) => e.account),
  statuses: [{ name: '200', count: ebCalls.length, eb: ebCalls.length }],
}

/** What the app says in the first week, before old contents go for the first time (service.rs, `forgetting_words`). */
export const forgettingNotice = 'Vanaf 31 december ruimt EB MCP op. Van wijzigingen ouder dan 90 dagen gaan de namen, bedragen en teksten weg. Verzoeken ouder dan 14 dagen gaan helemaal weg. Dit komt niet terug. Wil je iets houden? Maak dan eerst een export, of kies bij Instellingen een langere tijd.'
