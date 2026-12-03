// Reports this session to the local claude-hub (crates/claude-hub): its rows, agents and turns go to
// the hub's Unix socket. No hook waits on the hub: they queue an event and pass on; all traffic
// runs from timers.
import type { EngineInterface, Register } from 'claude-code'

type Any = any

const MOD_VERSION = '0.1.0'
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

function convertBlock(b: Any): Any {
  switch (b?.type) {
    case 'text':
      return { type: 'text', ...cut(String(b.text ?? ''), TEXT_MAX) }
    case 'thinking':
    case 'redacted_thinking':
      return { type: 'thinking' }
    case 'tool_use':
      return { type: 'tool_use', id: String(b.id), name: String(b.name), input: cutStrings(b.input) }
    case 'tool_result':
      return {
        type: 'tool_result',
        tool_use_id: String(b.tool_use_id),
        is_error: !!b.is_error,
        ...cut(resultText(b.content), TEXT_MAX),
      }
    default:
      return { type: 'other', kind: String(b?.type ?? 'unknown') }
  }
}

function convertAppended(e: Any): Any | undefined {
  const m = e.message
  if (!e.uuid || !m || m.type === 'attachment') return undefined
  const content = m.content
  const blocks =
    typeof content === 'string'
      ? [{ type: 'text', ...cut(content, TEXT_MAX) }]
      : Array.isArray(content)
        ? content.map(convertBlock)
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
  if (m.text) blocks.push({ type: 'text', ...cut(String(m.text), TEXT_MAX) })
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

function convertAgent(a: Any): Any {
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
  queue: [] as Any[],
  dropped: 0,
  helloOwed: true,
  lastHelloId: '',
  lastBranch: undefined as string | undefined,
  flushScheduled: false,
  inFlight: false,
  backoffMs: 0,
  pollBackoffMs: 0,
  agentsSent: new Map<string, string>(),
}

function enqueue($: EngineInterface, event: Any) {
  if (S.disabled) return
  S.queue.push(event)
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

async function detectBranch($: EngineInterface): Promise<string | undefined> {
  const cwd = await attempt(() => $.session.cwd())
  if (!cwd) return undefined
  const copy = await attempt(() => $.vcs.detect({ path: cwd }))
  return copy?.branch ?? undefined
}

async function buildHello($: EngineInterface, id: string) {
  const cwd = await attempt(() => $.session.cwd())
  const repo = await attempt(() => $.session.repo())
  const info = await attempt(() => $.session.info())
  S.lastBranch = await detectBranch($)
  return {
    session_id: id,
    cwd: cwd ?? '',
    repo_root: repo?.root,
    repo_remote: repo?.remote ?? undefined,
    branch: S.lastBranch,
    tmux_pane: await attempt(() => $.env.get('TMUX_PANE')),
    tmux: await attempt(() => $.env.get('TMUX')),
    transcript_path: info?.transcriptPath || undefined,
    model: await attempt(() => $.session.model()),
    agent_type: info?.agentType,
    mod_version: MOD_VERSION,
    started_ms: S.loadedMs,
  }
}

async function sendHello($: EngineInterface, id: string) {
  await post($, '/mod/hello', await buildHello($, id))
  S.helloOwed = false
  S.lastHelloId = id
  S.agentsSent.clear()
  await agentSweep($)
}

async function flush($: EngineInterface) {
  S.flushScheduled = false
  if (S.inFlight || S.disabled) return
  S.inFlight = true
  try {
    const id = await $.session.id()
    if (id !== S.lastHelloId) S.helloOwed = true
    if (S.helloOwed) await sendHello($, id)
    while (S.queue.length > 0) {
      const batch = S.queue.slice(0, BATCH_MAX)
      const lost = S.dropped
      const reply = await post($, '/mod/events', { session_id: id, events: batch, dropped: lost })
      if (!reply.known) {
        await sendHello($, id)
        const again = await post($, '/mod/events', { session_id: id, events: batch, dropped: lost })
        if (!again.known) throw new Error('hub does not know the session after a hello')
      }
      S.queue = S.queue.slice(batch.length)
      S.dropped -= lost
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
  if (S.queue.length > 0) scheduleFlush($, 0)
}

async function pollOnce($: EngineInterface) {
  let waitMs = POLL_AGAIN_MS
  try {
    const reply = await post($, '/mod/poll', { session_id: await $.session.id() })
    S.pollBackoffMs = 0
    if (!reply.known) {
      S.helloOwed = true
      scheduleFlush($, 0)
    }
  } catch {
    S.pollBackoffMs = S.pollBackoffMs ? Math.min(S.pollBackoffMs * 2, BACKOFF_MAX_MS) : BACKOFF_MIN_MS
    waitMs = S.pollBackoffMs
  }
  $.clock.after(waitMs, () => void pollOnce($))
}

async function agentSweep($: EngineInterface) {
  const list = await attempt(() => $.agent.list())
  for (const a of list ?? []) {
    const key = JSON.stringify([a.status, a.label, a.name, a.model, a.description])
    if (S.agentsSent.get(a.id) === key) continue
    S.agentsSent.set(a.id, key)
    enqueue($, convertAgent(a))
  }
}

async function backfill($: EngineInterface) {
  const main = await attempt(() => $.session.messages({ last: BACKFILL_ROWS }) as Promise<Any>)
  for (const m of Array.isArray(main) ? main : []) {
    const row = convertBackfill(m)
    if (row) enqueue($, row)
  }
  for (const a of (await attempt(() => $.agent.list())) ?? []) {
    const rows = await attempt(() => $.session.messages({ agentId: a.id, last: BACKFILL_ROWS }) as Promise<Any>)
    for (const m of Array.isArray(rows) ? rows : []) {
      const row = convertBackfill(m, a.id)
      if (row) enqueue($, row)
    }
  }
}

async function announce($: EngineInterface) {
  S.helloOwed = true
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

async function checkBranch($: EngineInterface) {
  if (S.disabled) return
  const branch = await detectBranch($)
  if (branch !== S.lastBranch) {
    S.helloOwed = true
    scheduleFlush($, 0)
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
    guarded(() => {
      S.sawStart = true
      S.wantPoll = (e as Any).isInteractive !== false
      startPoll($)
      if (!S.started) touch($)
      else if (!S.disabled) $.clock.after(0, () => void announce($))
    })
    return result
  })

  on('session.append', async ($, e, next) => {
    guarded(() => {
      touch($)
      const row = convertAppended(e as Any)
      if (row) enqueue($, row)
    })
    return next(e)
  })

  on('turn.start', async ($, e, next) => {
    guarded(() => {
      touch($)
      enqueue($, { type: 'turn_start', agent_id: (e as Any).agentId ?? null, at_ms: Date.now() })
    })
    return next(e)
  })

  on('turn.complete', async ($, e, next) => {
    guarded(() => {
      touch($)
      const ev = e as Any
      enqueue($, { type: 'turn_end', agent_id: ev.agentId ?? null, reason: ev.reason ?? null, at_ms: Date.now() })
      if (!ev.agentId) $.clock.after(0, () => void checkBranch($))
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

  on('session.end', async ($, e, next) => {
    guarded(() => {
      touch($)
      enqueue($, { type: 'end', reason: (e as Any).reason ?? null, at_ms: Date.now() })
      $.clock.after(0, () => void flush($))
    })
    return next(e)
  })
}
