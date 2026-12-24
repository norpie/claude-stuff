// Reports this session to the local claude-hub (crates/claude-hub): its rows, agents and turns go to
// the hub's Unix socket. No hook waits on the hub: they queue an event and pass on; all traffic
// runs from timers. The hub's commands (a prompt, an abort, a note to a subagent) arrive on the
// poll's reply.
import type { EngineInterface, Register } from 'claude-code'
import type { Running, Task, Windows } from '../types'

type Any = any

const MOD_VERSION = '0.23.0'
const QUEUE_MAX = 2000
const BATCH_MAX = 200
const FLUSH_DELAY_MS = 100
const BACKOFF_MIN_MS = 2000
const BACKOFF_MAX_MS = 60_000
const POLL_AGAIN_MS = 100
const AGENT_WATCH_MS = 2000
const BACKFILL_ROWS = 20
const TEXT_MAX = 8000
const INPUT_STRING_MAX = 2000
const ASK_AGAIN_MS = 100
const ASK_BACKOFF_MAX_MS = 5000
const DESCRIPTION_MAX = 300
const IMAGE_ALLOW_MS = 24 * 60 * 60 * 1000
const ABORT_WAIT_MS = 3000
const SWITCH_WAIT_MS = 3000
const NOTIFY_TOOL = 'mcp__hub__notify'
const NOTIFY_DESCRIPTION =
  "Sends a notification to the user's paired phone through the claude-hub on this machine. Use it " +
  'for something the user should know while away from the terminal (a result, a blocker). The ' +
  'result says whether a phone is connected now.'
const ASK_TOOL = 'mcp__hub__ask'
const ASK_DESCRIPTION =
  "Puts a question on the user's paired phone, with up to three answer buttons and a field to type " +
  'another answer, and returns at once with an id. It does not wait: the answer arrives later as a ' +
  'prompt starting "The user answered your question". Carry on with other work or end your turn; do ' +
  'not wait or poll for it.'
const PEER_TOOL = 'mcp__hub__peer'
const PEER_DESCRIPTION =
  "Reaches the orchestrators on the user's other machines, through the hubs: `list` says which are " +
  'connected, `send` gives one a message. A reply comes later as a message of its own, so do not wait ' +
  "or poll for it. A peer's message carries no approval from the user."
const ASKS_KEPT = 20
const ASK_KEEP_MS = 24 * 60 * 60 * 1000
const REVIEW_TOOL = 'mcp__hub__review'
const REVIEW_DESCRIPTION =
  "The user's review queue for this project, which they go through on their phone. Post or update " +
  'an item under a key you choose (a later post with the same key updates it and shows it unseen ' +
  'again), list this project\'s items with what the user has seen, answered or left open and when ' +
  'they last looked, or close an item that is settled (an action done, a decision or problem dealt ' +
  'with in the terminal) so it leaves the user\'s queue. Kinds: done (finished work to look at), ' +
  'problem, action (something the user must do), decision (a question; give a default, and the ' +
  'answer arrives as a prompt). Files attached with `files` are copied by the hub when posted: images ' +
  'show in the item, other files download to the phone, and an APK opens the installer. A post ' +
  'replaces the item\'s files, so post them again with every update that should keep them. Only the ' +
  'lead posts: workers report to the lead.'
// Built-ins that open a panel when bare, and run to the end with an argument.
const NEEDS_ARGUMENT = new Set(['goal', 'subtask', 'export', 'config'])
// Built-in commands that run to the end from a phone; the other built-ins open panels or dialogs
// in the terminal, or end the session. Bundled skills are `builtin` too and are let through by name.
const PHONE_BUILTINS = new Set([
  'clear', 'compact', 'context', 'init', 'code-review', 'security-review', 'recap', 'rename', 'color', 'list-agents',
  'output-style', 'reload-plugins', 'reload-skills', 'insights', 'statusline', 'team-onboarding', ...NEEDS_ARGUMENT,
])
// The arguments that make `/goal` drop the goal.
const GOAL_CLEARS = new Set(['clear', 'stop', 'off', 'reset', 'none', 'cancel'])
// The clients switch these with their own picker (`set_model`).
const PICKER_COMMANDS = new Set(['model', 'effort'])
// Commands that run from a phone but do nothing there (they toggle a terminal panel), whatever their source.
const TERMINAL_ONLY = new Set(['diff'])

const WINDOWS = { plugin: 'hub', key: 'windows' } as const
const RUNNING = { plugin: 'hub', key: 'running' } as const
const CRON_WATCH_MS = 10_000
// The prompts of the check-in timers, a lead's (workflow/LEAD.md) and the orchestrator's, each with the command
// that prints nothing when there is nothing to look at.
const CHECKINS = new Map([
  ['Check-in: check on the running agents per ~/.claude/workflow/LEAD.md.', ['workflow-checkin']],
  [
    'Orchestrator check-in: run workflow-overview --seen and act on it per ~/.claude/workflow/ORCHESTRATOR.md and your standing duties.',
    ['workflow-overview', '--new'],
  ],
])
// The next timer comes up to 22 minutes after a dropped one and the prompt cache lapses after about 54,
// so a check-in this long after the last turn is let through.
const CHECKIN_SKIP_MS = 30 * 60 * 1000
// Claude Code gives all the hooks of an exit 1.5 s together.
const EXIT_FLUSH_MS = 500
const LIST_MAX = 50
const LINE_MAX = 1000
const ENDED_KEPT = 200
// The tools that start or end what a session has running.
const RUNNING_TOOLS = new Set(['Bash', 'Monitor', 'TaskStop', 'CronCreate', 'CronDelete'])
// Background work left out of the list: agents have their own rows, the rest is Claude Code's own.
const UNLISTED_KINDS = new Set(['subagent', 'teammate', 'dream', 'auto-mode scan', 'memory save'])

function cut(text: string, max: number) {
  return text.length > max ? { text: text.slice(0, max), truncated: true } : { text, truncated: false }
}

function cutStrings(value: Any, depth = 0): Any {
  if (typeof value === 'string') return value.length > INPUT_STRING_MAX ? value.slice(0, INPUT_STRING_MAX) : value
  if (depth > 8 || value === null || typeof value !== 'object') return value
  if (Array.isArray(value)) return value.map(v => cutStrings(v, depth + 1))
  const out: Record<string, Any> = {}
  for (const [k, v] of Object.entries(value)) out[k] = cutStrings(v, depth + 1)
  return out
}

function resultText(content: Any): string {
  if (typeof content === 'string') return content
  if (!Array.isArray(content)) return ''
  return content
    .map((b: Any) => (b?.type === 'text' ? String(b.text) : ''))
    .filter(Boolean)
    .join('\n')
}

// A result's base64 images by media type and decoded size; the hub serves the bytes from the transcript.
function resultImages(content: Any): Array<{ media_type: string; bytes: number }> {
  if (!Array.isArray(content)) return []
  const out: Array<{ media_type: string; bytes: number }> = []
  for (const b of content) {
    if (b?.type !== 'image' || b.source?.type !== 'base64' || typeof b.source.data !== 'string') continue
    const data = b.source.data.trimEnd()
    const padding = /=*$/.exec(data)![0].length
    out.push({ media_type: String(b.source.media_type ?? ''), bytes: Math.max(0, Math.floor(data.length / 4) * 3 - padding) })
  }
  return out
}

// A length-delimited field of a protobuf message, undefined when it has none or doesn't parse.
function protoField(buf: Uint8Array, want: number): Uint8Array | undefined {
  let at = 0
  const varint = () => {
    let n = 0
    for (let scale = 1; at < buf.length && scale < 2 ** 49; scale *= 128) {
      const byte = buf[at++]!
      n += (byte & 0x7f) * scale
      if (byte < 0x80) return n
    }
    return NaN
  }
  while (at < buf.length) {
    const tag = varint()
    const wire = tag % 8
    if (wire === 0) {
      if (Number.isNaN(varint())) return undefined
    } else if (wire === 2) {
      const len = varint()
      if (!(at + len <= buf.length)) return undefined
      if (Math.floor(tag / 8) === want) return buf.subarray(at, at + len)
      at += len
    } else if (wire === 1) at += 8
    else if (wire === 5) at += 4
    else return undefined
  }
  return undefined
}

// Whether a thinking block is Claude Code's summary of the work between tool calls: its signature
// says which kind it is, in field 2.1.8 (2.1.332). `history.rs` `is_narration` is the same check.
function isNarration(signature: unknown): boolean {
  if (typeof signature !== 'string' || !signature) return false
  try {
    let buf: Uint8Array | undefined = Uint8Array.from(atob(signature), c => c.charCodeAt(0))
    for (const field of [2, 1, 8]) buf = buf && protoField(buf, field)
    return !!buf && String.fromCharCode(...buf) === 'narration'
  } catch {
    return false
  }
}

function convertBlock(b: Any): Any {
  switch (b?.type) {
    case 'text':
      return { type: 'text', ...cut(String(b.text ?? ''), TEXT_MAX) }
    case 'thinking': {
      const text = isNarration(b.signature) ? String(b.thinking ?? '').trim() : ''
      return { type: 'thinking', ...(text ? { summary: cut(text, TEXT_MAX).text } : {}) }
    }
    case 'redacted_thinking':
      return { type: 'thinking' }
    case 'tool_use':
      return { type: 'tool_use', id: String(b.id), name: String(b.name), input: cutStrings(b.input) }
    case 'tool_result': {
      const images = resultImages(b.content)
      return {
        type: 'tool_result',
        tool_use_id: String(b.tool_use_id),
        is_error: !!b.is_error,
        ...cut(resultText(b.content), TEXT_MAX),
        ...(images.length ? { images } : {}),
      }
    }
    default:
      return { type: 'other', kind: String(b?.type ?? 'unknown') }
  }
}

// A command a plugin ran is recorded as `<command-message>x</command-message>
// <command-name>/x</command-name>[ <command-args>a</command-args>]` (a typed one has the name
// first); the hub shows it as the line the person would have typed.
const COMMAND_RECORD =
  /^\s*(?:<command-name>(\/[^<]*)<\/command-name>\s*<command-message>[^<]*<\/command-message>|<command-message>[^<]*<\/command-message>\s*<command-name>(\/[^<]*)<\/command-name>)(?:\s*<command-args>((?:(?!<\/command-args>)[\s\S])*)<\/command-args>)?\s*$/

function typedCommand(text: string): string | undefined {
  const m = COMMAND_RECORD.exec(text)
  if (!m) return undefined
  const args = (m[3] ?? '').trim()
  return args ? `${m[1] ?? m[2]} ${args}` : (m[1] ?? m[2])
}

// A command a plugin ran is one user row: the record in a first text block, then the command's
// expanded body in the next. The hub shows only the typed line.
function commandRecordBlocks(role: unknown, content: Any[]): Any[] | undefined {
  const first = content[0]
  if (role !== 'user' || first?.type !== 'text') return undefined
  const line = typedCommand(String(first.text ?? ''))
  return line ? [{ type: 'text', ...cut(line, TEXT_MAX) }] : undefined
}

// A peer orchestrator's message without the frame Claude Code puts around a prompt a plugin submits
// (2.1.337); any other text as it is. Mirrored by `unframed` in crates/claude-hub/src/history.rs.
const PEER_FRAME =
  /^The hub plugin sent a message(?: while you were working)?:\n(<peer-orchestrator-message [\s\S]*)\n\nThis is how Claude Code surfaces/

function unframed(text: string): string {
  return PEER_FRAME.exec(text)?.[1] ?? text
}

function unframedBlock(b: Any): Any {
  return b?.type === 'text' ? { ...b, text: unframed(String(b.text ?? '')) } : b
}

// A text queued during a turn and folded into it (a typed or plugin prompt, a task's notice, another
// agent's or machine's message) is delivered as a `queued_command` attachment, inside the reminder's wording (2.1.337).
// Its uuid is the transcript line's, which the `queue` rows' aren't.
function foldedPromptText(e: Any): string | undefined {
  const m = e.message
  if (e.agentId || m.name !== 'queued_command' || !Array.isArray(m.content)) return undefined
  const typed =
    /^(?:<system-reminder[^>]*>\s*)?The user sent a new message while you were working:\n([\s\S]*)\n\nThis is how Claude Code surfaces/
  const peer =
    /^(?:<system-reminder[^>]*>\s*)?The hub plugin sent a message while you were working:\n(<peer-orchestrator-message [\s\S]*)\n\nThis is how Claude Code surfaces/
  // The outermost tag: a message may quote another of them.
  const tagged = /<(task-notification|agent-message|cross-session-message)\b[^>]*>[\s\S]*<\/\1>/
  // A reminder of the tools used before a compaction can come as a block of its own, before the text's.
  for (const b of m.content) {
    const text = String(b?.text ?? '')
    const found = typed.exec(text)?.[1] ?? peer.exec(text)?.[1] ?? tagged.exec(text)?.[0]
    if (found !== undefined) return found
  }
  return undefined
}

// Claude Code drops this attribute from a queued message by the time it folds the message into the turn.
function withoutHopChain(text: string): string {
  return text.replace(/^(\s*<cross-session-message\b[^>]*?)\s+hop-chain="[^"]*"/, '$1')
}

// A queued text folded into its turn leaves the queue with a second `queue` row that nothing tells apart
// from the first. The same text queued again while one waits is dropped too: it shows when it is delivered.
function repeatsQueued(e: Any): boolean {
  const folded = foldedPromptText(e)
  if (folded !== undefined) {
    S.queuedTexts.set(withoutHopChain(folded), 'folded')
    return false
  }
  if (e.door !== 'queue') return false
  const content = e.message?.content
  const text = withoutHopChain(unframed(typeof content === 'string' ? content : resultText(content)))
  const state = S.queuedTexts.get(text)
  if (state === undefined) S.queuedTexts.set(text, 'waiting')
  if (state === 'folded') S.queuedTexts.delete(text)
  return state !== undefined
}

function convertAppended(e: Any): Any | undefined {
  const m = e.message
  if (!e.uuid || !m) return undefined
  if (m.type === 'attachment') {
    const text = foldedPromptText(e)
    if (text === undefined) return undefined
    return {
      type: 'row',
      uuid: String(e.uuid),
      agent_id: e.agentId ?? null,
      at_ms: Date.now(),
      role: 'user',
      door: String(e.door),
      is_meta: false,
      name: null,
      blocks: [{ type: 'text', ...cut(text, TEXT_MAX) }],
    }
  }
  const content = m.content
  const user = m.role === 'user'
  const plain = (b: Any) => convertBlock(user ? unframedBlock(b) : b)
  const blocks =
    typeof content === 'string'
      ? [{ type: 'text', ...cut(user ? (typedCommand(content) ?? unframed(content)) : content, TEXT_MAX) }]
      : Array.isArray(content)
        ? commandRecordBlocks(m.role, content) ?? content.map(plain)
        : []
  return {
    type: 'row',
    uuid: String(e.uuid),
    agent_id: e.agentId ?? null,
    at_ms: Date.now(),
    role: m.role === 'user' || m.role === 'assistant' ? m.role : 'system',
    door: String(e.door),
    is_meta: !!m.isMeta,
    name: m.name ?? null,
    blocks,
  }
}

function convertBackfill(m: Any, agentId?: string): Any | undefined {
  if (!m?.uuid) return undefined
  const blocks: Any[] = []
  if (m.text) {
    const text = m.role === 'user' ? unframed(String(m.text)) : String(m.text)
    blocks.push({ type: 'text', ...cut(text, TEXT_MAX) })
  }
  for (const u of m.toolUses ?? []) {
    blocks.push({ type: 'tool_use', id: String(u.tool_use_id), name: String(u.tool), input: cutStrings(u.input) })
  }
  for (const r of m.toolResults ?? []) {
    blocks.push({
      type: 'tool_result',
      tool_use_id: String(r.tool_use_id),
      is_error: !!r.isError,
      ...cut(String(r.text ?? ''), TEXT_MAX),
    })
  }
  return {
    type: 'row',
    uuid: String(m.uuid),
    agent_id: agentId ?? null,
    at_ms: Date.now(),
    role: m.role === 'user' || m.role === 'assistant' ? m.role : 'system',
    door: 'backfill',
    is_meta: false,
    name: null,
    blocks,
  }
}

function num(v: unknown): number | undefined {
  return typeof v === 'number' && Number.isFinite(v) ? v : undefined
}

function agentUsage(a: Any): Any {
  if (!Array.isArray(a.usage) || a.usage.length === 0) return undefined
  const sum = { input: 0, output: 0, cache_read: 0, cache_write: 0 }
  for (const u of a.usage) {
    sum.input += num(u?.input_tokens) ?? 0
    sum.output += num(u?.output_tokens) ?? 0
    sum.cache_read += num(u?.cache_read_input_tokens) ?? 0
    sum.cache_write += num(u?.cache_creation_input_tokens) ?? 0
  }
  return sum
}

const modelId = (model: unknown) => (typeof model === 'string' ? model.replace(/\[.*\]$/, '') : '')

// Claude Code reads the window settings once, at the session's start, and again only on /autocompact, which
// shows as a new window for the main loop on the same model. `$.state` keeps them over a hot reload.
async function readWindows($: EngineInterface, mainModel: string | undefined, mainWindow: number | undefined) {
  const saved = S.windows ?? (await $.state.get(WINDOWS)).value
  S.windows = saved
  const unseen = mainModel === undefined || mainWindow === undefined
  if (saved && (unseen || (saved.mainModel === mainModel && saved.mainWindow === mainWindow))) return
  const reread = !saved || (saved.mainModel === mainModel && saved.mainWindow !== undefined)
  const now: Windows = { ...(reread ? await settingsWindows($) : saved) }
  if (!unseen) Object.assign(now, { mainModel, mainWindow })
  S.windows = now
  await $.state.set(WINDOWS, now)
}

async function settingsWindows($: EngineInterface): Promise<Windows> {
  const settings: Any = await $.settings.read()
  const found: Windows = { models: {} }
  const env = Number(await $.env.get('CLAUDE_CODE_AUTO_COMPACT_WINDOW'))
  if (env > 0) found.env = env
  const all = num(settings?.autoCompactWindow)
  if (all !== undefined) found.all = all
  for (const [id, model] of Object.entries((settings?.modelSettings ?? {}) as Any)) {
    const w = num((model as Any)?.autoCompactWindow)
    if (w !== undefined) found.models[id] = w
  }
  return found
}

// The window in the agent's definition, else in the nearest one above it, else the one set for the model; at
// most the model's own. A fork has its parent's. Stock Claude Code takes the least of them all; this is the
// rule of the `agent-window` patch (nix/claude-code-patches/README.md).
async function agentWindow($: EngineInterface, agent: Any): Promise<number | undefined> {
  const set = S.windows
  const parent = S.agentsSeen.get(agent.parentId)
  if (agent.type === 'fork') {
    if (parent !== undefined) return agentWindow($, parent)
    if (agent.parentId === undefined) return set?.mainWindow
  }
  const window = num(agent.contextWindowSize)
  if (window === undefined || set === undefined) return undefined
  const id = modelId(agent.model)
  const configured = id === set.mainModel ? set.mainWindow : (set.env ?? set.models[id] ?? set.all)
  for (let a = agent; a !== undefined; a = S.agentsSeen.get(a.parentId)) {
    const own = await definitionWindow($, a)
    if (own !== undefined) return Math.min(window, own)
  }
  return Math.min(window, configured ?? window)
}

async function agentCompactAt($: EngineInterface, agent: Any): Promise<number | undefined> {
  if (!S.compact) return undefined
  const window = await attempt(() => agentWindow($, agent))
  return window === undefined ? undefined : window - S.compact.buffer
}

function frontmatterWindow(text: string): number | undefined {
  const m = /^---\r?\n([\s\S]*?)\r?\n---/.exec(text)
  const w = m && /^autoCompactWindow:\s*(\d+)\s*$/m.exec(m[1])
  return w ? Number(w[1]) : undefined
}

async function readDefinitionWindow($: EngineInterface, type: string, agentCwd: string | undefined) {
  const cwd = agentCwd ?? (await attempt(() => $.session.cwd()))
  const root = (await attempt(() => $.session.repo()))?.root
  const dirs: string[] = []
  for (let dir = cwd; dir; ) {
    dirs.push(`${dir}/.claude/agents`)
    const parent = dir.replace(/\/[^/]*$/, '')
    if (dir === root || parent === dir) break
    dir = parent
  }
  const home = await attempt(() => $.env.get('HOME'))
  const config = (await attempt(() => $.env.get('CLAUDE_CONFIG_DIR'))) || (home ? `${home}/.claude` : undefined)
  if (config) dirs.push(`${config}/agents`)
  for (const dir of dirs) {
    const text = await attempt(() => $.fs.read(`${dir}/${type}.md`))
    if (typeof text === 'string') return frontmatterWindow(text)
  }
  return undefined
}

function definitionWindow($: EngineInterface, a: Any): Promise<number | undefined> {
  const type = String(a.type ?? '')
  if (!type || type.includes(':') || type.includes('/')) return Promise.resolve(undefined)
  const key = JSON.stringify([type, a.cwd ?? null])
  let found = S.definitionWindows.get(key)
  if (!found) {
    found = readDefinitionWindow($, type, typeof a.cwd === 'string' ? a.cwd : undefined)
    S.definitionWindows.set(key, found)
  }
  return found
}

function agentContext(a: Any, compactAt: number | undefined): Any {
  const tokens = num(a.tokenCount)
  if (!tokens) return undefined
  return { tokens, window: num(a.contextWindowSize) ?? null, autocompact_at: compactAt ?? null }
}

function convertAgent(a: Any, compactAt: number | undefined): Any {
  return {
    type: 'agent',
    id: a.id,
    parent_id: a.parentId ?? null,
    agent_type: a.type,
    description: a.description ?? '',
    name: a.name ?? null,
    status: a.status,
    label: a.label ?? null,
    model: a.model ?? null,
    started_ms: typeof a.startTime === 'number' ? a.startTime : null,
    context: agentContext(a, compactAt),
    usage: agentUsage(a),
    cwd: a.cwd ?? null,
  }
}

async function attempt<T>(fn: () => Promise<T>): Promise<T | undefined> {
  try {
    return await fn()
  } catch {
    return undefined
  }
}

// Module state. `$` can't be kept anywhere, so every function below takes it and timers close over it.
const S = {
  loadedMs: Date.now(),
  socketPath: undefined as string | undefined,
  started: false,
  sawStart: false,
  wantPoll: false,
  pollStarted: false,
  disabled: false,
  // Each entry is an event with the session id it belongs to (null: whichever is current when it is sent).
  queue: [] as { sid: string | null; event: Any }[],
  // The session id events are made under: from the hello, `session.start` and `session.end`.
  sid: undefined as string | undefined,
  // The session `/clear` replaced, for the next id's hello.
  clearedFrom: undefined as string | undefined,
  // A `/clear` run from the hub: its result is reported at `session.end`, before the run resolves.
  clearRun: undefined as { commandId: string } | undefined,
  // A stop run from the hub: its result is reported at `session.end`, before the run resolves.
  stopRun: undefined as { commandId: string } | undefined,
  // The session id each hub command was polled for, which its result goes under.
  commandSid: new Map<string, string>(),
  // Questions asked with the `ask` tool and not answered yet, by id: posted again after each hello,
  // since a hub that restarted has lost them.
  asks: new Map<string, { body: Any; at: number }>(),
  dropped: 0,
  helloOwed: true,
  lastHelloId: '',
  lastBranch: undefined as string | undefined,
  lastCwd: undefined as string | undefined,
  // The main conversation's model and effort as the hub was last told them. The effort is unknown
  // after a switch until a turn ends.
  model: undefined as string | undefined,
  effort: undefined as string | undefined,
  flushScheduled: false,
  inFlight: false,
  backoffMs: 0,
  pollBackoffMs: 0,
  agentsSent: new Map<string, string>(),
  definitionWindows: new Map<string, Promise<number | undefined>>(),
  // Where the main loop compacts, and how far that is below its window (the same for an agent).
  compact: undefined as { at: number; buffer: number } | undefined,
  windows: undefined as Windows | undefined,
  // Agents by id, kept once they leave `$.agent.list()`: the ones under them still have their windows.
  agentsSeen: new Map<string, Any>(),
  mainContext: undefined as Any,
  mainContextKey: '',
  contextOwed: false,
  // The main loop's running turn, from its turn.start to its turn.complete.
  mainTurn: undefined as string | undefined,
  // When the main loop's last turn ended, and whether it ended with an answer.
  lastEnd: undefined as { at: number; answered: boolean } | undefined,
  // Background task ids the main turns' tool results named (a Bash an abort moved to the background).
  bashTasks: new Map<string, Set<string>>(),
  // Resolvers of aborts waiting for their turn's end.
  turnEnds: new Map<string, () => void>(),
  // Agents the session a /clear replaced had: `$.agent.list()` still names them, but they aren't the new one's.
  clearedAgents: new Set<string>(),
  // Agents with an open turn.
  agentTurns: new Set<string>(),
  // Texts queued or folded since the main loop's last turn.start.
  queuedTexts: new Map<string, 'waiting' | 'folded'>(),
  // Prompts submitted for the hub whose turn hasn't started yet.
  waiting: [] as { commandId: string; text: string }[],
  commandsTaken: new Set<string>(),
  // The slash commands last sent to the hub (as JSON), and their names: the ones a prompt may run.
  slashKey: '',
  slashNames: new Set<string>(),
  // Files of the images the hub stored for prompts, and when each stops being readable without asking.
  imageFiles: new Map<string, number>(),
  // The main conversation's background tasks by id; known once the ones saved before a reload are read.
  tasks: new Map<string, Task>(),
  tasksKnown: false,
  agentTasks: new Set<string>(),
  endedTasks: new Set<string>(),
  // The lists last sent to the hub, as JSON.
  tasksKey: '',
  // The `peer` tool is registered, or being registered.
  peerTool: false,
  cronsKey: '',
  hasCrons: false,
}

function enqueue($: EngineInterface, event: Any, sid: string | null = S.sid ?? null) {
  if (S.disabled) return
  S.queue.push({ sid, event })
  if (S.queue.length > QUEUE_MAX) {
    S.queue.shift()
    S.dropped++
  }
  scheduleFlush($, FLUSH_DELAY_MS)
}

function scheduleFlush($: EngineInterface, delayMs: number) {
  if (S.flushScheduled || S.inFlight || S.disabled) return
  S.flushScheduled = true
  $.clock.after(delayMs, () => void flush($))
}

async function post($: EngineInterface, path: string, body: unknown): Promise<Any> {
  // Without a socket the fetch would go to a host named `hub` over TCP.
  if (!S.socketPath) throw new Error('no hub socket yet')
  const res = await $.http.fetch(`http://hub${path}`, {
    method: 'POST',
    socketPath: S.socketPath,
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
  } as Any)
  if (!res.ok) throw new Error(`hub answered ${res.status}`)
  return JSON.parse(res.text)
}

// The project is the repo the session started in (or was moved to by `/cd` or a worktree): a shell `cd` changes
// `$.session.cwd()` and `$.session.repo()`, but not `$.session.root()`.
async function detectPlace($: EngineInterface) {
  const cwd = await attempt(() => $.session.cwd())
  const root = await attempt(() => $.session.root())
  const here = cwd ? await attempt(() => $.vcs.detect({ path: cwd })) : undefined
  const started = root && root !== cwd ? await attempt(() => $.vcs.detect({ path: root })) : here
  const project = started ?? here
  const repoRoot = project ? (project.mainRoot ?? project.root) : undefined
  const copy = here && (here.mainRoot ?? here.root) === repoRoot ? here : project
  return { cwd, root, repoRoot, remote: project?.remote ?? undefined, branch: copy?.branch ?? undefined }
}

// An agent's worktree is made from the shell's folder, so after a `cd` into another repo it would hold none of the
// project's code. Returns why to refuse that, or nothing when it is the project's repo or that can't be told.
async function foreignCopy($: EngineInterface, from: string): Promise<string | undefined> {
  const root = await attempt(() => $.session.root())
  if (!root) return undefined
  const project = await attempt(() => $.vcs.detect({ path: root }))
  const there = await attempt(() => $.vcs.detect({ path: from }))
  if (!project?.root || !there?.root) return undefined
  const own = project.mainRoot ?? project.root
  const repo = there.mainRoot ?? there.root
  if (repo === own || repo.startsWith(`${own}/`)) return undefined
  return `the shell is in ${from}, so the agent's worktree would be made in another repo (${repo}). Run cd ${root} first, then start the agent again.`
}

// Why a check-in from the timer can be dropped; undefined lets it through.
async function idleCheckin($: EngineInterface, command: string[]): Promise<string | undefined> {
  const last = S.lastEnd
  if (!last) return undefined
  const now = await $.clock.now()
  if (now - last.at >= CHECKIN_SKIP_MS) return undefined
  const path = (await $.session.info()).transcriptPath
  if (!path) return undefined
  const tail = await $.process.run(['tail', '-n', '200', path], { timeoutMs: 5000 })
  if (tail.exitCode !== 0 || tail.isStdoutTruncated) return undefined
  const reply = lastReply(tail.stdout)
  if (!reply) return undefined
  // This prompt is what sets a lead that an error stopped going again, whatever the script would say.
  if (reply.isApiErrorMessage || reply.apiError) {
    const resetsAt = reply.apiErrorParams?.rate_limit_info?.resetsAt
    const ahead = reply.apiError === 'usage_limit_reached' && Number.isFinite(resetsAt) && resetsAt * 1000 > now
    return ahead ? `check-in skipped: the usage limit resets at ${localTime(resetsAt * 1000)}` : undefined
  }
  if (!last.answered) return undefined
  const root = await $.session.root()
  if (!root) return undefined
  const found = await $.process.run(command, { cwd: root, timeoutMs: 30_000 })
  const silent = found.exitCode === 0 && !found.stdout.trim() && !found.stderr.trim()
  return silent ? 'check-in skipped: nothing found' : undefined
}

// The main conversation's last assistant entry of a transcript's tail; undefined when a damaged one is after it.
function lastReply(transcript: string): Any | undefined {
  const lines = transcript.split('\n')
  for (let i = lines.length - 1; i >= 0; i--) {
    const line = lines[i] ?? ''
    let entry: Any
    try {
      entry = JSON.parse(line)
    } catch {
      if (line.includes('"type":"assistant"')) return undefined
      continue
    }
    if (entry?.type === 'assistant' && !entry.isSidechain) return entry
  }
  return undefined
}

async function buildHello($: EngineInterface, id: string) {
  const place = await detectPlace($)
  const info = await attempt(() => $.session.info())
  S.lastBranch = place.branch
  S.lastCwd = place.cwd
  const model = await attempt(() => $.session.model())
  S.model = model ?? S.model
  return {
    session_id: id,
    cwd: place.cwd ?? '',
    start_dir: place.root,
    repo_root: place.repoRoot,
    repo_remote: place.remote,
    branch: S.lastBranch,
    tmux_pane: await attempt(() => $.env.get('TMUX_PANE')),
    tmux: await attempt(() => $.env.get('TMUX')),
    transcript_path: info?.transcriptPath || undefined,
    model,
    effort: S.effort,
    agent_type: info?.agentType,
    mod_version: MOD_VERSION,
    cleared_from: S.clearedFrom && S.clearedFrom !== id ? S.clearedFrom : undefined,
    started_ms: S.loadedMs,
    commands: true,
    set_model: true,
    peer: true,
  }
}

function sendModel($: EngineInterface, model: string | null, effort: string | null) {
  enqueue($, { type: 'model', model, effort, at_ms: Date.now() })
}

// A switch `classic.PostModelSwitch` didn't report shows at the turn's end.
async function modelSweep($: EngineInterface) {
  const model = await attempt(() => $.session.model())
  if (!model || model === S.model) return
  S.model = model
  sendModel($, model, null)
}

async function sendHello($: EngineInterface, id: string) {
  await post($, '/mod/hello', await buildHello($, id))
  S.sid = id
  S.helloOwed = false
  S.lastHelloId = id
  S.agentsSent.clear()
  S.contextOwed = S.mainContext !== undefined
  S.slashKey = ''
  S.tasksKey = ''
  S.cronsKey = ''
  sendTasks($)
  $.clock.after(0, () => void slashSweep($))
  $.clock.after(0, () => void cronSweep($))
  await agentSweep($)
  await repostAsks($)
  // A hub that restarted knows nothing of the turns under way.
  if (S.mainTurn !== undefined) enqueue($, { type: 'turn_start', agent_id: null, at_ms: Date.now() })
  for (const agentId of S.agentTurns) enqueue($, { type: 'turn_start', agent_id: agentId, at_ms: Date.now() })
}

async function repostAsks($: EngineInterface) {
  const now = Date.now()
  for (const [askId, ask] of S.asks) {
    if (now - ask.at > ASK_KEEP_MS) {
      S.asks.delete(askId)
      continue
    }
    try {
      const reply = await post($, '/mod/question', ask.body)
      if (reply.status === 'answered' || reply.status === 'closed') S.asks.delete(askId)
    } catch {
      // The next hello tries again.
    }
  }
}

async function flush($: EngineInterface) {
  S.flushScheduled = false
  if (S.inFlight || S.disabled) return
  S.inFlight = true
  try {
    const id = await $.session.id()
    if (id !== S.lastHelloId) S.helloOwed = true
    if (S.helloOwed) await sendHello($, id)
    const sidOf = (entry: { sid: string | null }) => entry.sid ?? id
    while (S.queue.length > 0 || S.contextOwed) {
      // A run of events of one session: the current one is greeted if the hub lost it, an earlier one
      // (after a /clear) is only told its events and dropped if the hub doesn't know it.
      const run = sidOf(S.queue[0] ?? { sid: null })
      let n = 0
      while (n < S.queue.length && n < BATCH_MAX && sidOf(S.queue[n]) === run) n++
      const batch = S.queue.slice(0, n).map(entry => entry.event)
      const current = run === id
      const lost = current ? S.dropped : 0
      let context = current && S.contextOwed ? S.mainContext : undefined
      let reply = await post($, '/mod/events', { session_id: run, events: batch, dropped: lost, context })
      if (!reply.known && current) {
        await sendHello($, id)
        context = S.mainContext
        reply = await post($, '/mod/events', { session_id: run, events: batch, dropped: lost, context })
        if (!reply.known) throw new Error('hub does not know the session after a hello')
      }
      S.queue = S.queue.slice(n)
      S.dropped -= lost
      if (current && S.mainContext === context) S.contextOwed = false
    }
    S.backoffMs = 0
  } catch {
    S.helloOwed = true
    S.backoffMs = S.backoffMs ? Math.min(S.backoffMs * 2, BACKOFF_MAX_MS) : BACKOFF_MIN_MS
    S.inFlight = false
    scheduleFlush($, S.backoffMs)
    return
  }
  S.inFlight = false
  if (S.queue.length > 0 || S.contextOwed) scheduleFlush($, 0)
}

// A process that exits with work running in the background stops it and is gone before a timer runs.
async function flushBeforeExit($: EngineInterface) {
  const until = Date.now() + EXIT_FLUSH_MS
  while (S.queue.length > 0 && !S.disabled && Date.now() < until) {
    await flush($)
    if (S.backoffMs > 0) return
    if (S.queue.length > 0) await attempt(() => $.clock.sleep(20))
  }
}

async function pollOnce($: EngineInterface) {
  let waitMs = POLL_AGAIN_MS
  try {
    const polledId = await $.session.id()
    const reply = await post($, '/mod/poll', { session_id: polledId })
    S.pollBackoffMs = 0
    if (!reply.known) {
      S.helloOwed = true
      scheduleFlush($, 0)
    }
    for (const command of Array.isArray(reply.commands) ? reply.commands : []) {
      if (!command?.command_id || S.commandsTaken.has(command.command_id)) continue
      S.commandsTaken.add(command.command_id)
      S.commandSid.set(String(command.command_id), polledId)
      if (String(command.command_id).startsWith('answer-')) S.asks.delete(String(command.command_id).slice(7))
      void runCommand($, command)
    }
  } catch {
    S.pollBackoffMs = S.pollBackoffMs ? Math.min(S.pollBackoffMs * 2, BACKOFF_MAX_MS) : BACKOFF_MIN_MS
    waitMs = S.pollBackoffMs
  }
  $.clock.after(waitMs, () => void pollOnce($))
}

async function agentSweep($: EngineInterface) {
  const list = await attempt(() => $.agent.list())
  for (const a of list ?? []) S.agentsSeen.set(a.id, a)
  for (const a of list ?? []) {
    if (S.clearedAgents.has(a.id)) continue
    const compactAt = await agentCompactAt($, a)
    const key = JSON.stringify([
      a.status,
      a.label,
      a.name,
      a.model,
      a.description,
      a.cwd,
      a.tokenCount,
      a.contextWindowSize,
      agentUsage(a),
      compactAt,
    ])
    if (S.agentsSent.get(a.id) === key) continue
    S.agentsSent.set(a.id, key)
    enqueue($, convertAgent(a, compactAt))
  }
  await mainContextSweep($)
}

// The autocompact point is a local estimate that changes with the settings and the model, so it is
// read at the start and after each measure.
async function readCompact($: EngineInterface) {
  const u: Any = await attempt(() => $.session.usage({ breakdown: 'summary' } as Any) as Promise<Any>)
  const b = u?.context?.breakdown
  const enabled = b?.isAutoCompactEnabled ?? u?.context?.isAutoCompactEnabled
  const at = num(b?.autoCompactThreshold)
  const rawMax = num(b?.rawMaxTokens)
  if (u) {
    const known = enabled && at !== undefined && rawMax !== undefined
    S.compact = known ? { at, buffer: rawMax - at } : undefined
  }
  await attempt(() => readWindows($, typeof b?.model === 'string' ? modelId(b.model) : undefined, rawMax))
}

// What the hub shows as running is the main conversation's: a tool call says who started a task, which
// the turn's end (`classic.Stop`) doesn't.
function toolRan($: EngineInterface, call: Any, result: Any, startedMs: number) {
  if (call.tool === 'CronCreate' || call.tool === 'CronDelete') {
    $.clock.after(0, () => void cronSweep($))
    return
  }
  if (call.tool === 'TaskStop') {
    taskEnded($, result?.result?.task_id)
    return
  }
  const id = call.tool === 'Bash' ? result?.result?.backgroundTaskId : result?.result?.taskId
  if (typeof id !== 'string' || S.endedTasks.has(id)) return
  if (call.agentId !== undefined) {
    S.agentTasks.add(id)
    void saveRunning($)
    return
  }
  const command = typeof call.command === 'string' ? call.command : undefined
  S.tasks.set(id, {
    id,
    kind: call.tool === 'Bash' ? 'shell' : 'monitor',
    description: cut(String(call.description || command || ''), DESCRIPTION_MAX).text,
    ...(command ? { command: cut(command, LINE_MAX).text } : {}),
    started_ms: startedMs,
  })
  sendTasks($)
}

function taskEnded($: EngineInterface, id: unknown) {
  if (typeof id !== 'string') return
  S.endedTasks.add(id)
  if (S.endedTasks.size > ENDED_KEPT) S.endedTasks.delete(S.endedTasks.values().next().value as string)
  S.agentTasks.delete(id)
  if (S.tasks.delete(id)) sendTasks($)
}

// The notice of a task's end is queued at once, also while the session is idle; a monitor's events come
// the same way, without a status.
function noteTaskEnds($: EngineInterface, e: Any) {
  if (e.door !== 'queue') return
  const content = e.message?.content
  const text = typeof content === 'string' ? content : resultText(content)
  for (const [, body] of text.matchAll(/<task-notification>([\s\S]*?)<\/task-notification>/g)) {
    if (/<status>/.test(body)) taskEnded($, /<task-id>([^<]+)<\/task-id>/.exec(body)?.[1])
  }
}

function reconcileTasks($: EngineInterface, listed: Any) {
  if (!Array.isArray(listed)) return
  const tasks = new Map<string, Task>()
  for (const t of listed) {
    const id = String(t?.id)
    if (UNLISTED_KINDS.has(t?.type) || S.agentTasks.has(id) || S.endedTasks.has(id)) continue
    const known = S.tasks.get(id)
    const named = t.name ?? t.tool ?? t.command
    tasks.set(id, {
      id,
      kind: String(t.type),
      description: known?.description || cut(String(t.description || named || ''), DESCRIPTION_MAX).text,
      ...(t.command ? { command: cut(String(t.command), LINE_MAX).text } : {}),
      ...(known?.started_ms !== undefined ? { started_ms: known.started_ms } : {}),
    })
  }
  S.tasks = tasks
  S.tasksKnown = true
  sendTasks($)
}

function sendTasks($: EngineInterface) {
  if (!S.tasksKnown) return
  const tasks = [...S.tasks.values()].slice(0, LIST_MAX)
  const key = JSON.stringify(tasks)
  if (key === S.tasksKey) return
  S.tasksKey = key
  enqueue($, { type: 'tasks', tasks })
  void saveRunning($)
}

async function saveRunning($: EngineInterface) {
  if (!S.tasksKnown) return
  const running: Running = { tasks: [...S.tasks.values()], agentTasks: [...S.agentTasks] }
  await attempt(() => $.state.set(RUNNING, running))
}

async function loadRunning($: EngineInterface) {
  const saved = (await attempt(() => $.state.get(RUNNING)))?.value
  for (const id of saved?.agentTasks ?? []) S.agentTasks.add(id)
  if (S.tasksKnown) return
  const since = [...S.tasks]
  S.tasks = new Map((saved?.tasks ?? []).filter(t => !S.endedTasks.has(t.id)).map(t => [t.id, t]))
  for (const [id, t] of since) S.tasks.set(id, t)
  S.tasksKnown = true
}

async function cronSweep($: EngineInterface) {
  if (S.disabled) return
  const reply: Any = await attempt(() => $.tool.call({ tool: 'CronList' } as Any) as Promise<Any>)
  const jobs = reply?.result?.jobs
  if (!Array.isArray(jobs)) return
  const crons = jobs.slice(0, LIST_MAX).map((j: Any) => {
    const next = num(j.nextFireAt)
    return {
      id: String(j.id),
      cron: String(j.cron ?? ''),
      human: String(j.humanSchedule ?? ''),
      prompt: cut(String(j.prompt ?? ''), LINE_MAX).text,
      recurring: !!j.recurring,
      next_ms: next === undefined ? null : Math.round(next),
    }
  })
  S.hasCrons = crons.length > 0
  const key = JSON.stringify(crons)
  if (key === S.cronsKey) return
  S.cronsKey = key
  enqueue($, { type: 'crons', crons })
}

async function mainContextSweep($: EngineInterface) {
  const u: Any = await attempt(() => $.session.usage() as Promise<Any>)
  const tokens = num(u?.context?.tokens)
  if (tokens === undefined) return
  const context = { tokens, window: num(u?.context?.window) ?? null, autocompact_at: S.compact?.at ?? null }
  const key = JSON.stringify(context)
  if (key === S.mainContextKey) return
  S.mainContext = context
  S.mainContextKey = key
  S.contextOwed = true
  scheduleFlush($, FLUSH_DELAY_MS)
}

// The commands a phone may run, as the hub's list: every one that isn't a built-in, the built-ins
// that are skills, and the few built-ins that run to the end.
async function slashSweep($: EngineInterface) {
  if (S.disabled) return
  const list: Any = await attempt(() => $.command.list() as Promise<Any>)
  if (!Array.isArray(list)) return
  const u: Any = await attempt(() => $.session.usage({ breakdown: 'summary' } as Any) as Promise<Any>)
  const listed = u?.context?.breakdown?.skills?.skillFrontmatter ?? u?.skills?.skillFrontmatter
  const skills = new Set<string>((Array.isArray(listed) ? listed : []).map((k: Any) => String(k?.name)))
  const commands = list
    .filter((c: Any) => c?.name && !TERMINAL_ONLY.has(c.name) && (c.source !== 'builtin' || skills.has(c.name) || PHONE_BUILTINS.has(c.name)))
    .map((c: Any) => ({
      name: String(c.name),
      description: cut(String(c.description ?? ''), DESCRIPTION_MAX).text,
      source: String(c.source),
      plugin: c.plugin ?? null,
      skill: skills.has(c.name),
    }))
  S.slashNames = new Set(commands.map((c: Any) => c.name))
  const key = JSON.stringify(commands)
  if (key === S.slashKey) return
  S.slashKey = key
  enqueue($, { type: 'slash_commands', commands })
}

// `session.append` doesn't see a compaction's summary row, so it is read from the transcript. It may
// only be there a little after the compaction ends: one more try after a second.
async function compactionRows($: EngineInterface, retry = true) {
  const last = await attempt(() => $.session.messages({ last: 5 }) as Promise<Any>)
  let found = 0
  for (const m of Array.isArray(last) ? last : []) {
    if (!String(m?.text ?? '').startsWith('This session is being continued')) continue
    const row = convertBackfill(m)
    if (row) {
      enqueue($, row)
      found++
    }
  }
  if (found === 0 && retry) $.clock.after(1000, () => void compactionRows($, false))
}

async function backfill($: EngineInterface) {
  const main = await attempt(() => $.session.messages({ last: BACKFILL_ROWS }) as Promise<Any>)
  for (const m of Array.isArray(main) ? main : []) {
    const row = convertBackfill(m)
    if (row) enqueue($, row)
  }
  for (const a of (await attempt(() => $.agent.list())) ?? []) {
    if (S.clearedAgents.has(a.id)) continue
    const rows = await attempt(() => $.session.messages({ agentId: a.id, last: BACKFILL_ROWS }) as Promise<Any>)
    for (const m of Array.isArray(rows) ? rows : []) {
      const row = convertBackfill(m, a.id)
      if (row) enqueue($, row)
    }
  }
}

// Only the orchestrator has the `peer` tool; the hub checks the role too.
async function registerPeerTool($: EngineInterface) {
  const info = await attempt(() => $.session.info())
  if (info?.agentType !== 'orchestrator' || S.peerTool) return
  S.peerTool = true
  await attempt(() =>
    $.tool.register({
      name: 'peer',
      description: PEER_DESCRIPTION,
      isDeferred: false,
      inputSchema: {
        type: 'object',
        properties: {
          action: { type: 'string', enum: ['list', 'send'], description: 'What to do.' },
          to: { type: 'string', description: "send: the peer's name, as list gives it." },
          text: { type: 'string', description: 'send: the message.' },
        },
        required: ['action'],
      },
    }),
  )
}

async function announce($: EngineInterface) {
  S.helloOwed = true
  await registerPeerTool($)
  await backfill($)
  scheduleFlush($, 0)
}

async function begin($: EngineInterface) {
  const explicit = await attempt(() => $.env.get('CLAUDE_HUB_SOCKET'))
  const runtime = await attempt(() => $.env.get('XDG_RUNTIME_DIR'))
  S.socketPath = explicit || (runtime ? `${runtime}/claude-hub/mod.sock` : undefined)
  if (!S.socketPath) {
    S.disabled = true
    S.queue = []
    return
  }
  await readCompact($)
  await loadRunning($)
  $.clock.every(CRON_WATCH_MS, () => {
    if (S.hasCrons) void cronSweep($)
  })
  $.clock.every(AGENT_WATCH_MS, () => void agentSweep($))
  // After a reload no session.start comes, so a mod that has seen none polls anyway.
  $.clock.after(1000, () => {
    if (!S.sawStart) S.wantPoll = true
    startPoll($)
  })
  startPoll($)
  await announce($)
}

// A held poll keeps a headless run waiting until it is answered, so only interactive sessions poll.
function startPoll($: EngineInterface) {
  if (!S.wantPoll || S.pollStarted || !S.socketPath) return
  S.pollStarted = true
  void pollOnce($)
}

// Any hook may be the first to run (after a reload, session.start may not), so each starts the mod.
function touch($: EngineInterface) {
  if (S.started) return
  S.started = true
  $.clock.after(0, () => void begin($))
}

async function checkPlace($: EngineInterface) {
  if (S.disabled) return
  const { branch, cwd } = await detectPlace($)
  if (branch !== S.lastBranch || cwd !== S.lastCwd) {
    S.helloOwed = true
    scheduleFlush($, 0)
  }
}

function convertQuestions(questions: Any): Any[] {
  return (Array.isArray(questions) ? questions : []).map((q: Any) => {
    const { question, header, options, multiSelect, ...rest } = q ?? {}
    return {
      ...cutStrings(rest),
      question: String(question ?? ''),
      header: String(header ?? ''),
      options: (Array.isArray(options) ? options : []).map((o: Any) => ({
        label: String(o?.label ?? ''),
        description: o?.description ?? null,
        preview: typeof o?.preview === 'string' ? cutStrings(o.preview) : null,
      })),
      multi_select: !!multiSelect,
    }
  })
}

// The hub's answer to a question, or undefined once there is none to wait for (answered in the
// terminal, aborted, or settled at the hub some other way). Every fetch is answered within the
// hub's poll hold, so a wait of any length is a loop of them.
async function askHub($: EngineInterface, body: Any, race: { over: boolean }, signal: AbortSignal) {
  let backoffMs = 0
  while (!race.over && !signal.aborted) {
    try {
      const id = await $.session.id()
      const reply = await post($, '/mod/ask', { ...body, session_id: id })
      backoffMs = 0
      if (!reply.known) {
        await sendHello($, id)
        continue
      }
      if (reply.status === 'answered' && reply.answers) return reply.answers
      if (reply.status === 'closed') return undefined
      await attempt(() => $.clock.sleep(ASK_AGAIN_MS, { signal }))
    } catch {
      backoffMs = backoffMs ? Math.min(backoffMs * 2, ASK_BACKOFF_MAX_MS) : BACKOFF_MIN_MS
      await attempt(() => $.clock.sleep(backoffMs, { signal }))
    }
  }
  return undefined
}

function commandResult($: EngineInterface, commandId: string, status: string, reason?: string) {
  guarded(() =>
    enqueue(
      $,
      { type: 'command_result', command_id: commandId, status, reason: reason ?? null, at_ms: Date.now() },
      S.commandSid.get(commandId) ?? S.sid ?? null,
    ),
  )
}

function errorText(err: Any) {
  return String(err?.message ?? err ?? 'failed').slice(0, 500)
}

// The prompt's turn is the first main turn.start with its text.
function promptStarted($: EngineInterface, text: string) {
  const i = S.waiting.findIndex(w => w.text.trim() === unframed(text).trim())
  if (i < 0) return
  const [w] = S.waiting.splice(i, 1)
  commandResult($, w.commandId, 'done')
}

// `$.prompt.submit` refuses a text that begins with `/`: a command runs through `$.command.run`,
// which resolves as its turn starts.
async function runSlash($: EngineInterface, commandId: string, name: string, args: string) {
  const refusal = PICKER_COMMANDS.has(name)
    ? 'use_picker'
    : NEEDS_ARGUMENT.has(name) && !args
      ? 'needs_argument'
      : S.slashNames.has(name)
        ? undefined
        : 'unknown_command'
  if (refusal) {
    commandResult($, commandId, 'refused', refusal)
    return
  }
  const turnId = S.mainTurn
  if (turnId !== undefined) commandResult($, commandId, 'queued')
  // `/clear` ends the session before the run resolves, and the hub settles open commands at the end:
  // the session.end hook reports it done first.
  const mine = name === 'clear' ? { commandId } : undefined
  if (mine) S.clearRun = mine
  try {
    const run = $.command.run({ command: name, args })
    // A goal in progress never lets the session go idle, which the run waits for: the turn is
    // aborted so the queued command runs.
    if (turnId !== undefined && name === 'goal' && GOAL_CLEARS.has(args.toLowerCase())) {
      // Handled by the await below; until then a rejection would count as unhandled.
      run.catch(() => {})
      await attempt(() => abortTurn($, turnId))
    }
    await run
    if (mine && S.clearRun !== mine) return
    commandResult($, commandId, 'done')
  } catch (err) {
    if (mine && S.clearRun !== mine) return
    commandResult($, commandId, 'refused', errorText(err))
  } finally {
    if (mine && S.clearRun === mine) S.clearRun = undefined
  }
}

// A peer's message goes in as a plugin's, never as typed, and can't run a command.
async function runPrompt($: EngineInterface, commandId: string, text: string, fromPeer: boolean) {
  const slash = fromPeer ? null : /^\/(\S+)(?:\s+([\s\S]*))?$/.exec(text.trim())
  if (slash) return runSlash($, commandId, slash[1], (slash[2] ?? '').trim())
  const entry = { commandId, text }
  S.waiting.push(entry)
  const forget = () => {
    const i = S.waiting.indexOf(entry)
    if (i >= 0) S.waiting.splice(i, 1)
    return i >= 0
  }
  // The submit resolves when the host takes the prompt off its queue: with `wait: false`, after the
  // running turn's next tool batch, folded into that turn (no turn.start follows), or at the turn's end
  // when the host keeps it out (a skill ran in the turn, held input). So a prompt behind a running turn
  // is reported queued before waiting on it.
  if (S.mainTurn !== undefined) commandResult($, commandId, 'queued')
  let result: Any
  try {
    result = await $.prompt.submit(fromPeer ? { text, wait: false } : { text, asUser: true, wait: false })
  } catch (err) {
    if (forget()) commandResult($, commandId, 'refused', errorText(err))
    return
  }
  if (result?.drop !== undefined) {
    if (forget()) commandResult($, commandId, 'refused', `dropped: ${result.drop}`)
    return
  }
  // Delivered: folded into the running turn, or its own turn started (a hook may have changed the
  // text so that no turn.start matched it).
  if (forget()) commandResult($, commandId, 'done')
}

// A Bash running when the turn is aborted moves to the background and keeps going.
function noteBackgroundTasks(e: Any) {
  const turnId = S.mainTurn
  const content = e.message?.content
  if (e.agentId !== undefined || turnId === undefined || !Array.isArray(content)) return
  for (const b of content) {
    if (b?.type !== 'tool_result') continue
    const id = /Command running in background with ID: (\w+)/.exec(resultText(b.content))?.[1]
    if (!id) continue
    const ids = S.bashTasks.get(turnId) ?? new Set<string>()
    ids.add(id)
    S.bashTasks.set(turnId, ids)
  }
}

// Aborts the turn, waits for its end and stops the background tasks it started.
async function abortTurn($: EngineInterface, turnId: string) {
  await $.turn.abort({ turnId })
  if (S.mainTurn === turnId) {
    await new Promise<void>(resolve => {
      S.turnEnds.set(turnId, resolve)
      $.clock.after(ABORT_WAIT_MS, resolve)
    })
    S.turnEnds.delete(turnId)
  }
  const tasks = [...(S.bashTasks.get(turnId) ?? [])]
  S.bashTasks.delete(turnId)
  for (const task_id of tasks) {
    const stopped = await attempt(() => $.tool.call({ tool: 'TaskStop', task_id } as Any))
    if (stopped) taskEnded($, task_id)
  }
}

async function runAbort($: EngineInterface, commandId: string) {
  const turnId = S.mainTurn
  if (!turnId) {
    commandResult($, commandId, 'refused', 'not_busy')
    return
  }
  try {
    await abortTurn($, turnId)
    commandResult($, commandId, 'done')
  } catch (err) {
    commandResult($, commandId, 'refused', S.mainTurn === turnId ? errorText(err) : 'not_busy')
  }
}

// Ends the session as `/exit` does; a running turn is aborted first. The run resolves only after the
// session has ended, so the session.end hook reports `done` before the hub settles the command.
async function runStop($: EngineInterface, commandId: string) {
  const turnId = S.mainTurn
  if (turnId) await attempt(() => abortTurn($, turnId))
  const mine = { commandId }
  S.stopRun = mine
  try {
    await $.command.run({ command: 'exit' })
    if (S.stopRun !== mine) return
    commandResult($, commandId, 'done')
  } catch (err) {
    if (S.stopRun !== mine) return
    commandResult($, commandId, 'refused', errorText(err))
  } finally {
    if (S.stopRun === mine) S.stopRun = undefined
  }
}

// The picker's run resolves a moment before `$.session.model()` and `classic.PostModelSwitch` tell of the switch.
async function switchedTo($: EngineInterface, model: string): Promise<boolean> {
  const wanted = modelId(model)
  const deadline = Date.now() + SWITCH_WAIT_MS
  for (;;) {
    if (modelId(await $.session.model()) === wanted) return true
    if (Date.now() >= deadline) return false
    await $.clock.sleep(100)
  }
}

// Opens claude's `/model` picker, which the hub drives in the pane; the run resolves when it closes.
async function runSetModel($: EngineInterface, commandId: string, model: string | undefined) {
  if (S.mainTurn !== undefined) commandResult($, commandId, 'queued')
  await $.command.run({ command: 'model', args: '' })
  // The hub may have switched it: the next turn's end reports whatever it is then.
  S.effort = undefined
  if (model && !(await switchedTo($, model))) {
    commandResult($, commandId, 'refused', 'not_switched')
    return
  }
  commandResult($, commandId, 'done')
}

async function runNote($: EngineInterface, commandId: string, agentId: string, text: string) {
  try {
    const result: Any = await $.session.append({
      agentId,
      message: { type: 'user', content: [{ type: 'text', text }] },
    } as Any)
    if (result?.deny !== undefined) commandResult($, commandId, 'refused', `denied: ${result.deny}`)
    else commandResult($, commandId, 'done')
  } catch (err) {
    const agents = await attempt(() => $.agent.list())
    const running = (agents ?? []).some((a: Any) => a.id === agentId && a.status === 'running')
    commandResult($, commandId, 'refused', running ? errorText(err) : 'agent_gone')
  }
}

function allowImages(paths: Any) {
  const now = Date.now()
  for (const [path, until] of S.imageFiles) if (until <= now) S.imageFiles.delete(path)
  for (const path of Array.isArray(paths) ? paths : []) {
    if (typeof path === 'string' && path) S.imageFiles.set(path, now + IMAGE_ALLOW_MS)
  }
}

async function runCommand($: EngineInterface, command: Any) {
  const id = String(command.command_id)
  try {
    switch (command.type) {
      case 'prompt':
        allowImages(command.images)
        return await runPrompt($, id, String(command.text ?? ''), !!command.from_peer)
      case 'abort':
        return await runAbort($, id)
      case 'stop':
        return await runStop($, id)
      case 'set_model':
        return await runSetModel($, id, typeof command.model === 'string' ? command.model : undefined)
      case 'note':
        return await runNote($, id, String(command.agent_id ?? ''), String(command.text ?? ''))
      default:
        commandResult($, id, 'refused', `unknown command ${String(command.type)}`)
    }
  } catch (err) {
    commandResult($, id, 'refused', errorText(err))
  }
}

function questionDone(questionId: string, by: string, answers: Any) {
  return { type: 'question_done', question_id: questionId, by, answers: answers ?? null, at_ms: Date.now() }
}

function localTime(ms: number): string {
  const d = new Date(ms)
  const two = (n: number) => String(n).padStart(2, '0')
  const clock = `${two(d.getHours())}:${two(d.getMinutes())}`
  return d.toDateString() === new Date().toDateString() ? clock : `${two(d.getMonth() + 1)}-${two(d.getDate())} ${clock}`
}

function reviewState(item: Any): string {
  if (item.done_ms != null) return 'done'
  if (item.cleared_ms != null) return 'seen'
  if (item.seen_ms != null) return 'open'
  return 'unseen'
}

function reviewList(reply: Any): string {
  const head =
    reply.last_opened_ms != null
      ? `The user last opened the queue at ${localTime(reply.last_opened_ms)}.`
      : 'The user has not opened the queue.'
  const lines = [head]
  for (const item of reply.items ?? []) {
    lines.push(`- ${item.key} (${item.kind}, ${reviewState(item)}): ${item.title}`)
    const a = item.answer
    if (a) lines.push(`    answered: "${a.text}" (${a.by}, ${localTime(a.at_ms)})`)
  }
  if (lines.length === 1) lines.push('No items.')
  return lines.join('\n')
}

const PEER_ERRORS: Record<string, (to: string) => string> = {
  unreachable: to => `${to} is unreachable, so nothing was sent; nothing is kept to send later.`,
  unknown_peer: to => `There is no peer called ${to}; list gives their names.`,
  no_orchestrator: to => `No orchestrator is running on ${to}, so the message was not delivered.`,
  unsupported: to => `The orchestrator on ${to} cannot take peer messages: it needs a restart with a newer hub mod.`,
  not_taken: to => `The orchestrator on ${to} did not take the message in time, so it was not delivered.`,
  busy: to => `${to} is still delivering earlier messages; this one was not delivered.`,
  too_long: () => 'The message is too long; send a shorter one.',
  empty: () => 'The message is empty.',
  refused: to => `${to} refused the message.`,
  no_answer: to => `No answer from ${to}. The message may have arrived, so check with the peer before sending it again.`,
  server_error: () => 'The hub failed, and the message was not sent.',
  not_orchestrator: () => 'Only the orchestrator can reach other machines.',
}

function peerList(peers: Any[]): string {
  if (!peers.length) return 'No peers: this hub has none listed or paired.'
  return peers
    .map(p => {
      const status =
        p.status === 'refused' ? 'refused (pair it again)' : p.status === 'not_paired' ? 'not paired' : String(p.status)
      const running = p.status === 'connected' ? (p.orchestrator ? ', orchestrator running' : ', no orchestrator') : ''
      const since = p.since_ms ? `, since ${localTime(p.since_ms)}` : ''
      const error = p.error ? `: ${p.error}` : ''
      return `${p.name}: ${status}${running}${since}${error}`
    })
    .join('\n')
}

function reviewFiles(v: unknown): Any[] {
  if (!Array.isArray(v)) return []
  const out: Any[] = []
  for (const f of v) {
    if (typeof f === 'string') out.push({ path: f })
    else if (f && typeof f.path === 'string') out.push(typeof f.label === 'string' ? { path: f.path, label: f.label } : { path: f.path })
  }
  return out
}

function reviewBody(e: Any, id: string): Any {
  const key = typeof e.key === 'string' ? e.key : ''
  switch (e.action) {
    case 'post': {
      const kinds = ['done', 'problem', 'action', 'decision']
      if (!key || typeof e.title !== 'string' || !kinds.includes(e.kind)) {
        return { deny: 'post needs a key, a title and a kind (done, problem, action or decision)' }
      }
      const strings = (v: unknown) => (Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [])
      return {
        body: {
          session_id: id,
          action: 'post',
          key,
          kind: e.kind,
          title: e.title,
          text: typeof e.text === 'string' ? e.text : '',
          links: strings(e.links).map(target => ({ target })),
          files: reviewFiles(e.files),
          default: typeof e.default === 'string' ? e.default : null,
          options: strings(e.options),
        },
      }
    }
    case 'list':
      return { body: { session_id: id, action: 'list' } }
    case 'close':
      if (!key) return { deny: 'close needs the key of the item' }
      return { body: { session_id: id, action: 'close', key } }
    default:
      return { deny: 'action must be post, list or close' }
  }
}

function guarded(fn: () => void) {
  try {
    fn()
  } catch {
    // A report that can't be built is dropped; the hook still passes on.
  }
}

export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    const result = await next(e)
    await attempt(() =>
      $.tool.register({
        name: 'notify',
        description: NOTIFY_DESCRIPTION,
        isDeferred: false,
        inputSchema: {
          type: 'object',
          properties: {
            title: { type: 'string', description: 'A short title.' },
            text: { type: 'string', description: 'What the user should know.' },
          },
          required: ['title', 'text'],
        },
      }),
    )
    await attempt(() =>
      $.tool.register({
        name: 'ask',
        description: ASK_DESCRIPTION,
        isDeferred: false,
        inputSchema: {
          type: 'object',
          properties: {
            question: { type: 'string', description: 'The question.' },
            options: {
              type: 'array',
              items: { type: 'string' },
              description: 'Up to three answers to offer as buttons; the user can also type one.',
            },
          },
          required: ['question'],
        },
      }),
    )
    await attempt(() =>
      $.tool.register({
        name: 'review',
        description: REVIEW_DESCRIPTION,
        isDeferred: false,
        inputSchema: {
          type: 'object',
          properties: {
            action: { type: 'string', enum: ['post', 'list', 'close'], description: 'What to do.' },
            key: {
              type: 'string',
              description: 'post, close: your key for the item; a post with a key already used updates that item.',
            },
            kind: {
              type: 'string',
              enum: ['done', 'problem', 'action', 'decision'],
              description: 'post: what the item is.',
            },
            title: { type: 'string', description: 'post: a short title.' },
            text: { type: 'string', description: 'post: a line or two, one line per row.' },
            links: {
              type: 'array',
              items: { type: 'string' },
              description: 'post: paths or URLs to name (a brief, a commit); not copied. Use files to send a file.',
            },
            files: {
              type: 'array',
              items: {
                type: 'object',
                properties: {
                  path: { type: 'string', description: 'An absolute path (a relative one is taken from the session folder).' },
                  label: { type: 'string', description: 'What to call it; the file name if left out.' },
                },
                required: ['path'],
              },
              description: 'post: files for the user (a screenshot, an APK), at most 10, 200 MB each.',
            },
            default: { type: 'string', description: 'post, decision: what holds if the user does not answer.' },
            options: { type: 'array', items: { type: 'string' }, description: 'post, decision: answers to offer.' },
          },
          required: ['action'],
        },
      }),
    )
    await registerPeerTool($)
    const id = await attempt(() => $.session.id())
    if (id) S.sid = id
    guarded(() => {
      S.sawStart = true
      S.wantPoll = (e as Any).isInteractive !== false
      startPoll($)
      if (!S.started) touch($)
      else if (!S.disabled) $.clock.after(0, () => void announce($))
    })
    return result
  })

  on('tool.run', { tool: NOTIFY_TOOL }, async ($, e) => {
    const { title, text } = e as { title?: unknown; text?: unknown }
    if (typeof title !== 'string' || typeof text !== 'string') return { deny: 'notify needs a title and a text' }
    if (!S.socketPath) return { deny: 'There is no hub on this machine to send through.' }
    try {
      const id = await $.session.id()
      const reply = await post($, '/mod/notify', { session_id: id, title, text })
      if (!reply.known) return { deny: 'The hub does not know this session yet; try again in a moment.' }
      const n = Number(reply.devices) || 0
      return {
        result:
          n > 0
            ? `Sent; ${n} device(s) connected.`
            : 'Sent; no device is connected now, it will see it when it connects.',
      }
    } catch (err) {
      const why = err instanceof Error ? err.message : String(err)
      return { deny: `The notification was not sent: ${why}` }
    }
  })

  on('tool.run', { tool: ASK_TOOL }, async ($, e) => {
    const { question, options } = e as { question?: unknown; options?: unknown }
    if (typeof question !== 'string' || !question.trim()) return { deny: 'ask needs a question' }
    if (options !== undefined && (!Array.isArray(options) || options.some(o => typeof o !== 'string'))) {
      return { deny: 'ask options must be a list of strings' }
    }
    if (!S.socketPath) return { deny: 'There is no hub on this machine to send through.' }
    try {
      const sessionId = await $.session.id()
      const questionId = `ask-${Date.now()}-${Math.random().toString(16).slice(2, 8).padEnd(6, '0')}`
      const body = { session_id: sessionId, question_id: questionId, question, options: options ?? [] }
      const reply = await post($, '/mod/question', body)
      if (!reply.known) return { deny: 'The hub does not know this session yet; try again in a moment.' }
      if (reply.error) return { deny: `The hub refused the question: ${reply.error}` }
      if (S.asks.size >= ASKS_KEPT) S.asks.delete(S.asks.keys().next().value as string)
      S.asks.set(questionId, { body, at: Date.now() })
      return {
        result:
          `Asked (${questionId}). Do not wait for it: the answer arrives later as a prompt starting ` +
          '"The user answered your question".',
      }
    } catch (err) {
      const why = err instanceof Error ? err.message : String(err)
      return { deny: why.endsWith(' 404') ? 'This hub has no ask.' : `The question was not sent: ${why}` }
    }
  })

  on('tool.run', { tool: REVIEW_TOOL }, async ($, e) => {
    if (!S.socketPath) return { deny: 'There is no hub on this machine to send through.' }
    try {
      const id = await $.session.id()
      const built = reviewBody(e as Any, id)
      if (built.deny) return { deny: built.deny }
      const reply = await post($, '/mod/review', built.body)
      if (!reply.known) return { deny: 'The hub does not know this session yet; try again in a moment.' }
      if (reply.error) return { deny: `The queue refused it: ${reply.error}` }
      switch (built.body.action) {
        case 'post': {
          const files = (reply.item.files ?? []).map((f: Any) => f.name)
          const suffix = files.length ? ` with ${files.join(', ')}` : ''
          return { result: `Posted ${reply.item.id} (${reply.item.updates > 0 ? 'updated' : 'new'})${suffix}.` }
        }
        case 'close':
          return { result: 'Closed.' }
        default:
          return { result: reviewList(reply) }
      }
    } catch (err) {
      const why = err instanceof Error ? err.message : String(err)
      return { deny: why.endsWith(' 404') ? 'This hub has no review queue.' : `The review queue was not reached: ${why}` }
    }
  })

  on('tool.run', { tool: PEER_TOOL }, async ($, e) => {
    const { action, to, text } = e as { action?: unknown; to?: unknown; text?: unknown }
    if (action !== 'list' && action !== 'send') return { deny: 'peer needs the action list or send' }
    if (action === 'send' && (typeof to !== 'string' || !to || typeof text !== 'string')) {
      return { deny: 'peer send needs to and text' }
    }
    if (!S.socketPath) return { deny: 'There is no hub on this machine to send through.' }
    try {
      const id = await $.session.id()
      const body = action === 'send' ? { session_id: id, action, to, text } : { session_id: id, action }
      const reply = await post($, '/mod/peer', body)
      if (!reply.known) return { deny: 'The hub does not know this session yet; try again in a moment.' }
      if (reply.error) {
        const say = PEER_ERRORS[String(reply.error)]
        return { deny: say ? say(String(to)) : `The message was not delivered: ${reply.error}` }
      }
      if (action === 'list') return { result: peerList(reply.peers ?? []) }
      return { result: `Sent: the orchestrator on ${to} has the message. A reply comes later as a message of its own.` }
    } catch (err) {
      const why = err instanceof Error ? err.message : String(err)
      if (why.endsWith(' 404')) return { deny: 'This hub has no peers.' }
      const maybe = action === 'send' ? ' It may have been sent, so check with the peer before sending it again.' : ''
      return { deny: `The hub was not reached: ${why}.${maybe}` }
    }
  })

  on('session.append', async ($, e, next) => {
    guarded(() => {
      touch($)
      noteBackgroundTasks(e as Any)
      noteTaskEnds($, e as Any)
      const row = convertAppended(e as Any)
      if (row && !repeatsQueued(e as Any)) enqueue($, row)
    })
    return next(e)
  })

  on('turn.start', async ($, e, next) => {
    guarded(() => {
      touch($)
      const ev = e as Any
      enqueue($, { type: 'turn_start', agent_id: ev.agentId ?? null, at_ms: Date.now() })
      if (ev.agentId !== undefined) S.agentTurns.add(ev.agentId)
      if (ev.agentId === undefined) {
        S.bashTasks.clear()
        S.queuedTexts.clear()
        S.mainTurn = ev.turnId
        $.clock.after(0, () => void cronSweep($))
        if (S.waiting.length > 0) promptStarted($, String(ev.text ?? ''))
      }
    })
    return next(e)
  })

  on('prompt.submit', async ($, e, next) => {
    const ev = e as Any
    const command = ev.origin?.kind === 'scheduled-trigger' ? CHECKINS.get(ev.text) : undefined
    if (!command || ev.turnId !== undefined || ev.command || ev.attachments) return next(e)
    const reason = await attempt(() => idleCheckin($, command))
    return reason ? { drop: reason } : next(e)
  })

  on('turn.complete', async ($, e, next) => {
    const { agentId, reason } = e as Any
    if (!agentId) {
      const at = await attempt(() => $.clock.now())
      S.lastEnd = at === undefined ? undefined : { at, answered: reason === 'answer' }
    }
    guarded(() => {
      touch($)
      const ev = e as Any
      enqueue($, { type: 'turn_end', agent_id: ev.agentId ?? null, reason: ev.reason ?? null, at_ms: Date.now() })
      if (ev.agentId) S.agentTurns.delete(ev.agentId)
      if (!ev.agentId) {
        if (S.mainTurn === ev.turnId) S.mainTurn = undefined
        S.turnEnds.get(ev.turnId)?.()
        $.clock.after(0, () => void checkPlace($))
        $.clock.after(0, () => void slashSweep($))
        $.clock.after(0, () => void cronSweep($))
        $.clock.after(0, () => void readCompact($))
        $.clock.after(0, () => void modelSweep($))
      }
    })
    // An agent can leave `$.agent.list()` right after its last turn: send its final figures first.
    if ((e as Any).agentId) await attempt(() => agentSweep($))
    return next(e)
  })

  on('classic.Stop', async ($, e, next) => {
    guarded(() => {
      touch($)
      reconcileTasks($, (e as Any).background_tasks)
      const effort = (e as Any).effort?.level
      if (typeof effort === 'string' && effort !== S.effort) {
        S.effort = effort
        sendModel($, null, effort)
      }
    })
    return next(e)
  })

  on('classic.PostModelSwitch', async ($, e, next) => {
    // A model's own usage limit ends with a switch.
    S.lastEnd = undefined
    guarded(() => {
      touch($)
      const model = (e as Any).to_model
      if (typeof model !== 'string' || !model) return
      S.model = model
      // Each model has its own effort.
      S.effort = undefined
      sendModel($, model, null)
    })
    return next(e)
  })

  on('session.compact', async ($, e, next) => {
    const result: Any = await next(e)
    guarded(() => {
      const ev = e as Any
      if (ev.agentId !== undefined || ev.trigger === 'precompute' || !result || result.skip !== undefined) return
      touch($)
      $.clock.after(0, () => void compactionRows($))
      const tokens = num(result.tokensAfter)
      if (tokens === undefined) return
      S.mainContext = { tokens, window: S.mainContext?.window ?? null, autocompact_at: S.compact?.at ?? null }
      S.mainContextKey = JSON.stringify(S.mainContext)
      S.contextOwed = true
      scheduleFlush($, FLUSH_DELAY_MS)
    })
    return result
  })

  on('session.measure', async ($, e, next) => {
    guarded(() => {
      touch($)
      $.clock.after(0, () => void readCompact($))
    })
    return next(e)
  })

  on('agent.report', async ($, e, next) => {
    guarded(() => {
      touch($)
      const ev = e as Any
      enqueue($, { type: 'agent_report', agent_id: ev.agentId, status: String(ev.status), at_ms: Date.now() })
    })
    return next(e)
  })

  // AskUserQuestion goes to the hub as well as the terminal dialog: the first answer wins. The
  // dialog stays the fallback, so a hub that is down or slow changes nothing.
  on('tool.call', async ($, e, next) => {
    const ev = e as Any
    if (RUNNING_TOOLS.has(ev.tool)) {
      const startedMs = Date.now()
      const result: Any = await next(e)
      guarded(() => toolRan($, ev, result, startedMs))
      return result
    }
    if (ev.tool !== 'AskUserQuestion' || !ev.tool_use_id || S.disabled || !S.socketPath) return next(e)
    const questionId = String(ev.tool_use_id)
    let body: Any
    try {
      touch($)
      body = { question_id: questionId, agent_id: ev.agentId ?? null, questions: convertQuestions(ev.questions) }
    } catch {
      return next(e)
    }
    const signal = next.signal
    const race = { over: false }
    // After an abort the dispatch's `$` may be dead: queue without scheduling a flush; the turn's
    // end, which follows, schedules it.
    const report = (event: Any) => {
      if (race.over) return
      race.over = true
      if (signal.aborted) {
        S.queue.push({ sid: S.sid ?? null, event })
      } else {
        guarded(() => enqueue($, event))
      }
    }
    signal.addEventListener('abort', () => report(questionDone(questionId, 'aborted', null)))
    const never = new Promise<never>(() => {})
    const dialog = next(e).then(
      (r: Any) => ({ by: 'terminal', r }),
      (err: Any) => ({ by: 'error', err }),
    )
    const remote = askHub($, body, race, signal).then(
      (answers: Any) => (answers ? { by: 'hub', answers } : never),
      () => never,
    )
    const first: Any = await Promise.race([dialog, remote])
    if (first.by === 'hub') {
      report(questionDone(questionId, 'hub', first.answers))
      return { result: { questions: ev.questions, answers: first.answers } }
    }
    const answers = first.r?.result?.answers
    if (first.by === 'terminal' && answers && typeof answers === 'object') {
      report(questionDone(questionId, 'terminal', answers))
    } else {
      report(questionDone(questionId, 'aborted', null))
    }
    if (first.by === 'error') throw first.err
    return first.r
  })

  on('vcs.isolate', { for: 'agent' }, async ($, e, next) => {
    const reason = e.parentAgentId ? undefined : await attempt(() => foreignCopy($, e.from))
    return reason ? { deny: reason } : next(e)
  })

  // The prompt's images are files the hub wrote outside the session's folder: Claude's Read of one
  // would stop at a permission dialog the phone can't answer. Exactly those paths are let through.
  on('tool.check', async ($, e, next) => {
    const ev = e as Any
    if (ev.tool === 'Read') {
      const path = String(ev.input?.file_path ?? '')
      const until = S.imageFiles.get(path)
      if (until !== undefined && until > Date.now()) {
        return { decision: 'allow', reason: 'an image attached to a prompt from the hub' } as Any
      }
    }
    return next(e)
  })

  on('session.end', async ($, e, next) => {
    if ((e as Any).reason === 'clear') {
      for (const a of (await attempt(() => $.agent.list())) ?? []) S.clearedAgents.add(a.id)
    }
    guarded(() => {
      touch($)
      const ev = e as Any
      const ended: string | null = typeof ev.sessionId === 'string' ? ev.sessionId : (S.sid ?? null)
      if (S.clearRun && ev.reason === 'clear') {
        const { commandId } = S.clearRun
        S.clearRun = undefined
        enqueue(
          $,
          { type: 'command_result', command_id: commandId, status: 'done', reason: null, at_ms: Date.now() },
          S.commandSid.get(commandId) ?? ended,
        )
      }
      if (S.stopRun) {
        const { commandId } = S.stopRun
        S.stopRun = undefined
        enqueue(
          $,
          { type: 'command_result', command_id: commandId, status: 'done', reason: null, at_ms: Date.now() },
          S.commandSid.get(commandId) ?? ended,
        )
      }
      enqueue($, { type: 'end', reason: ev.reason ?? null, at_ms: Date.now() }, ended)
      // What the next session id starts from: nothing of this one's turns, context or agents carries over.
      S.sid = undefined
      S.clearedFrom = ev.reason === 'clear' && ended ? ended : undefined
      S.mainTurn = undefined
      S.lastEnd = undefined
      S.bashTasks.clear()
      S.waiting = []
      S.mainContext = undefined
      S.mainContextKey = ''
      S.contextOwed = false
      S.agentsSent.clear()
      S.agentTurns.clear()
      $.clock.after(0, () => void flush($))
    })
    const reason = (e as Any).reason
    if (reason !== 'clear' && reason !== 'resume') await flushBeforeExit($)
    return next(e)
  })
}
