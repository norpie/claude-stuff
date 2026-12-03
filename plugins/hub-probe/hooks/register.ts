// Probe for the session hub (briefs/hub-probe.md): reports this session's events
// to the stub hub in probes/hub/, holds tool calls on it, and runs long-polls.
// Load it only into test sessions, with `claude --plugin-dir plugins/hub-probe`.
import type { EngineInterface, Register } from 'claude-code'

const HUB = 'http://127.0.0.1:47800'

type Any = any

let session = ''
let lastAgents = ''

function since(t0: number) {
  return Date.now() - t0
}

async function post($: EngineInterface, path: string, body: unknown, init: Any = {}) {
  const res = await $.http.fetch(`${HUB}${path}`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
    ...init,
  } as Any)
  return res.text ? JSON.parse(res.text) : undefined
}

function report($: EngineInterface, kind: string, data: Record<string, unknown>) {
  post($, '/event', { kind, session, mt: Date.now(), ...data }).catch(() => {})
}

function summarise(message: Any) {
  const blocks = Array.isArray(message?.content) ? message.content : []
  return {
    type: message?.type,
    name: message?.name,
    role: message?.role,
    isMeta: message?.isMeta,
    blocks: blocks.map((b: Any) => {
      if (b.type === 'text') return { text: String(b.text).slice(0, 100) }
      if (b.type === 'tool_use') return { tool_use: b.name, id: b.id }
      if (b.type === 'tool_result') return { tool_result: b.tool_use_id, is_error: b.is_error }
      return { kind: b.type }
    }),
  }
}

async function pollLoop($: EngineInterface, variant: string, socket: string, n: number) {
  const init: Any = {}
  let query = `variant=${variant}&n=${n}`
  if (variant === 'unix') init.socketPath = socket
  if (variant === 'tcp-abort10') {
    // AbortSignal.timeout is declared but missing in the hooks environment.
    const stop = new AbortController()
    $.clock.after(10_000, () => stop.abort('probe abort at 10 s'))
    init.signal = stop.signal
  }
  if (variant === 'tcp-timeout120') init.timeoutMs = 120_000
  if (variant === 'tcp-trickle') query += '&trickle=1'
  const t0 = Date.now()
  report($, 'poll-start', { variant, n })
  try {
    const res = await $.http.fetch(`${HUB}/poll?${query}`, { method: 'POST', body: JSON.stringify({ variant, n }), ...init })
    const answer = { status: res.status, text: res.text.slice(0, 200) }
    report($, 'poll-end', { variant, n, ms: since(t0), answer })
  } catch (err) {
    report($, 'poll-error', { variant, n, ms: since(t0), error: String(err) })
  }
  $.clock.after(1000, () => void pollLoop($, variant, socket, n + 1))
}

export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    const started = await next(e)
    session = await $.session.id()
    const env = {
      tmux: await $.env.get('TMUX_PANE'),
      pid: await $.env.get('HUB_PROBE_TAG'),
    }
    report($, 'session.start', { cwd: (e as Any).cwd, isInteractive: (e as Any).isInteractive, env })
    try {
      const res = await $.http.fetch(`${HUB}/config`)
      const config = JSON.parse(res.text)
      for (const variant of config.probes ?? []) {
        $.clock.after(0, () => void pollLoop($, variant, config.socket, 1))
      }
    } catch (err) {
      report($, 'config-error', { error: String(err) })
    }
    $.clock.every(1000, async () => {
      const agents = await $.agent.list()
      const text = JSON.stringify(agents)
      if (text !== lastAgents) {
        lastAgents = text
        report($, 'agent.list', { agents })
      }
    })
    return started
  })

  on('session.end', async ($, e, next) => {
    report($, 'session.end', { reason: (e as Any).reason })
    return next(e)
  })

  on('session.append', async ($, e, next) => {
    const ev = e as Any
    report($, 'session.append', {
      uuid: ev.uuid,
      agentId: ev.agentId,
      door: ev.door,
      origin: ev.origin,
      message: summarise(ev.message),
    })
    return next(e)
  })

  on('turn.start', async ($, e, next) => {
    const ev = e as Any
    report($, 'turn.start', { agentId: ev.agentId, turnId: ev.turnId, text: String(ev.text ?? '').slice(0, 80) })
    return next(e)
  })

  on('turn.complete', async ($, e, next) => {
    const ev = e as Any
    report($, 'turn.complete', { agentId: ev.agentId, turnId: ev.turnId, reason: ev.reason, usage: ev.usage })
    return next(e)
  })

  on('agent.report', async ($, e, next) => {
    const ev = e as Any
    report($, 'agent.report', { agentId: ev.agentId, text: String(ev.text ?? '').slice(0, 100) })
    return next(e)
  })

  on('tool.call', async ($, e, next) => {
    const ev = e as Any
    report($, 'tool.call', { tool: ev.tool, tool_use_id: ev.tool_use_id, agentId: ev.agentId })
    if (ev.tool !== 'AskUserQuestion') return next(e)
    const t0 = Date.now()
    let hub: Any
    try {
      hub = await post($, '/ask-question', { questions: ev.questions, agentId: ev.agentId })
    } catch (err) {
      report($, 'ask-question-error', { error: String(err) })
      return next(e)
    }
    let out: Any
    if (hub.mode === 'result') {
      out = { result: { questions: ev.questions, answers: hub.answers } }
    } else if (hub.mode === 'race') {
      // The dialog runs beneath while the hub is asked; whichever answers first wins.
      const dialog = next(e).then((r: Any) => ({ by: 'dialog', r }))
      const remote = post($, '/ask-wait', { questions: ev.questions }).then((r: Any) => ({
        by: 'hub',
        r: { result: { questions: ev.questions, answers: r.answers } },
      }))
      const first: Any = await Promise.race([dialog, remote])
      report($, 'ask-race', { by: first.by, ms: since(t0) })
      out = first.r
    } else if (hub.mode === 'prefill') {
      out = await next({ ...ev, answers: hub.answers })
    } else {
      out = await next(e)
    }
    report($, 'ask-question-done', { mode: hub.mode, ms: since(t0), out })
    return out
  })

  on('tool.check', async ($, e, next) => {
    const ev = e as Any
    const t0 = Date.now()
    const tag = { tool: ev.tool, tool_use_id: ev.tool_use_id, agentId: ev.agentId, approver: ev.approver }
    next.signal.addEventListener('abort', () =>
      report($, 'check-aborted', { ...tag, ms: since(t0), reason: String(next.signal.reason) }),
    )
    report($, 'check-start', { ...tag, input: ev.input })
    let answer: Any = { decision: 'wait' }
    let rounds = 0
    while (answer.decision === 'wait' && since(t0) < 15 * 60_000) {
      rounds++
      try {
        answer = await post($, '/check', tag)
      } catch (err) {
        report($, 'check-hub-down', { ...tag, ms: since(t0), rounds, error: String(err) })
        return { decision: 'ask', reason: 'hub-probe: the hub could not be reached' }
      }
    }
    if (answer.decision === 'wait') return { decision: 'ask', reason: 'hub-probe: no answer in 15 minutes' }
    const verdict = answer.decision === 'pass' ? await next(e) : { decision: answer.decision, reason: 'hub-probe: the hub answered' }
    report($, 'check-end', { ...tag, ms: since(t0), rounds, hub: answer.decision, verdict })
    return verdict
  }).catch(($, e, next) => {
    report($, 'check-failed', { tool: (e as Any).tool, error: next.error, budget: next.budget })
    return { decision: 'ask', reason: 'hub-probe: the check hook failed' }
  })
}
