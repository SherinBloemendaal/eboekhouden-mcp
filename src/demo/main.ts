// The demo entry (demo.html): the app's real screens on invented data, for screenshots. It puts Tauri's own
// mocks in place of the Rust side before the app loads, so every screen believes it runs inside EB MCP.
// Only demo.html loads this file; `vite build` takes index.html alone, so none of it ships in the app.
import { mockIPC, mockWindows } from '@tauri-apps/api/mocks'
import type { AccountView, Settings } from '../lib/accounts'
import type { ApprovalDetail, ApprovalRecord, DecideAllResult, Proposal } from '../lib/approvals'
import type { ClientStatus } from '../lib/connect'
import type { GlassAnswer } from '../lib/glass'
import { timeline, type Entry, type StatsView } from '../lib/log'
import type { ServerInfo } from '../lib/server'
import type { Channel } from '../lib/updates'
import { accounts, approvalRecord, clients, forgettingNotice, history, logEntries, queue, serverInfo, settings, SHOWCASE_ENTRY, stats } from './fixtures'

type Args = Record<string, unknown>

/** The commands that read something, each with the answer the app's own type asks for. */
const reads: Record<string, (args: Args) => unknown> = {
  accounts_list: (): AccountView[] => accounts,
  settings_get: (): Settings => settings,
  server_info: (): ServerInfo => serverInfo,
  startup_notice: (): string | null => (new URLSearchParams(location.search).has('first-week') ? forgettingNotice : null),
  forgetting_notice: (): string | null => forgettingNotice,
  approvals_clear: (): number => 0,
  running_calls: (): number => 0,
  autostart_get: (): boolean => true,
  signin_traces: (): [] => [],
  signin_all: (): string[] => [],
  clients_status: (): ClientStatus[] => clients,
  approvals_list: (): Proposal[] => queue,
  approvals_history: (): ApprovalRecord[] => history,
  approval_get: ({ id }): ApprovalDetail => {
    const found = approvalRecord(Number(id))
    if (!found) throw new Error(`Voorstel ${String(id)} staat niet in de demo.`)
    return found
  },
  approvals_decide_all: ({ ids }): DecideAllResult => ({ decided: Array.isArray(ids) ? (ids as number[]) : [], gone: [] }),
  log_list: (): Entry[] => logEntries,
  log_get: ({ id }): Entry | null => logEntries.find((e) => e.id === Number(id)) ?? null,
  stats: (): StatsView => stats,
  // No update feed and no native glass in a browser: the sidebar keeps its CSS glass.
  update_channel: (): Channel => 'none',
  update_listening: (): boolean => false,
  set_glass: (): GlassAnswer => ({ supported: false, shapes: 0 }),
  // Saving an account answers with the account; the demo keeps what it had.
  account_add: (): AccountView => accounts[0]!,
  account_update: ({ id }): AccountView => accounts.find((a) => a.id === id) ?? accounts[0]!,
}

/** Commands that would change something or leave the page: they resolve and do nothing. */
const quiet = new Set([
  'account_remove', 'approval_decide', 'approval_return', 'approval_settle', 'autostart_set', 'check_for_updates_natively', 'connect_link', 'connect_unlink',
  'log_clear', 'log_export_reveal', 'open_eboekhouden', 'open_log_dir', 'open_main', 'open_op_install', 'prepare_update_restart', 'quit',
  'settings_set', 'sign_out', 'sign_out_all', 'signin_cancel', 'signin_code', 'signin_start', 'tray_update_waiting', 'update_relaunch',
])

/** Commands that need something the demo has not got (1Password, a file on disk, a token): refused in words. */
const refused = new Set([
  'approval_file', 'approval_file_open', 'approval_statement', 'approval_statement_edit', 'approvals_export', 'connect_preview', 'log_export',
  'op_items', 'other_client_settings', 'token_renew', 'token_reveal',
])

/** The panel fits its window to its content; the demo keeps that height where a screenshot script can read it. */
function panelFit(args: Args): null {
  document.documentElement.dataset.panelHeight = String(args.height)
  return null
}

function answer(cmd: string, args: Args): unknown {
  if (cmd === 'panel_fit') return panelFit(args)
  const read = reads[cmd]
  if (read) return read(args)
  if (quiet.has(cmd)) return null
  if (refused.has(cmd)) throw new Error('Dit werkt niet in de demo.')
  // A gap: a command the app added since, or one of a screen the demo never covered.
  console.warn(`[demo] unanswered command: ${cmd}`, args)
  return null
}

const windowLabel = location.hash.startsWith('#/panel') ? 'panel' : 'main'
// demo.html dresses the page per window: a backdrop for the panel, the three window buttons for the main window.
document.documentElement.dataset.demoWindow = windowLabel
if (new URLSearchParams(location.search).get('lights') === '0') document.documentElement.dataset.demoLights = '0'

mockWindows(windowLabel)
mockIPC((cmd, payload) => answer(cmd, (payload ?? {}) as Args), { shouldMockEvents: true })

/**
 * Demo-only parameters, in the address before the hash (demo.html?open=2304#/verzoeken), for what the app shows
 * only after a click. `open`: the MCP call Verzoeken opens, by its id, or "showcase" for the one picked in the
 * fixtures. `expand`: also unfold its e-Boekhouden calls in the list. Akkoord needs none: the app's own
 * `#/akkoord?open=<id>` opens a proposal. `lights=0` (above) leaves out the window buttons. `first-week`: with the
 * banner of the first week, before EB MCP cleans up for the first time.
 */
async function openRequest(): Promise<void> {
  const params = new URLSearchParams(location.search)
  const open = params.get('open')
  if (!open || !location.hash.startsWith('#/verzoeken')) return
  const id = open === 'showcase' ? SHOWCASE_ENTRY : Number(open)
  const index = timeline(logEntries).findIndex((row) => row.entry.id === id)
  if (index < 0) {
    console.warn(`[demo] no MCP call ${open} in the log`)
    return
  }
  // The rows of the MCP calls are the list's own children; their e-Boekhouden calls sit one level deeper.
  const row = await waitFor(() => document.querySelectorAll<HTMLElement>('.list .body > .row.item')[index])
  if (!row) return
  if (params.has('expand')) row.querySelector<HTMLElement>('.chev')?.click()
  row.click()
}

/** Waits for something the app still has to draw, at most three seconds. */
async function waitFor<T>(find: () => T | undefined): Promise<T | undefined> {
  for (let i = 0; i < 60; i++) {
    const found = find()
    if (found) return found
    await new Promise((resolve) => setTimeout(resolve, 50))
  }
  return undefined
}

void import('../main').then(openRequest)
