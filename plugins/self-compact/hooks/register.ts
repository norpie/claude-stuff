import type { EngineInterface, Register } from 'claude-code'

type Any = any

const TOOL = 'mcp__self-compact__compact'
const CONTEXT_TOOL = 'mcp__self-compact__context'
const RENAME_TOOL = 'mcp__self-compact__rename'

const CONTEXT_DESCRIPTION =
  "Report your own context: the tokens it holds now, the model's context window, and the " +
  'point where auto-compaction fires.'

const RENAME_DESCRIPTION =
  'Name this session, as the user sees it in their session lists: call it when you start a piece ' +
  'of work the current name does not fit, with a few words such as the milestone or plan.'

const NAME_MAX = 60

const DESCRIPTION =
  'Compact your own conversation context. Call this at a natural break, such as after ' +
  'finishing a phase or before starting a large new subtask, when the context is full of ' +
  'material you no longer need. After calling it, end your turn immediately: the compaction ' +
  "runs once your turn ends, and you then receive a 'Continue where you left off.' message. " +
  "Don't call it mid-step or while waiting on the user."

// $.session.compact rejects while a turn runs, and turn.complete fires before the
// engine counts the turn as over, so the compaction is retried for a short while.
const ATTEMPTS = 10
const RETRY_MS = 500

// The main session gets a note to compact once its context passes NUDGE_AT, then again after each
// further NUDGE_STEP. SELF_COMPACT_NUDGE_AT and SELF_COMPACT_NUDGE_STEP lower them for tests.
const NUDGE_AT = 150_000
const NUDGE_STEP = 50_000

const nudges = { at: NUDGE_AT, step: NUDGE_STEP, next: NUDGE_AT }

export const register: Register = on => {
  // Set by the tool, taken by the main loop's next turn.complete.
  let requested: string | undefined
  let newName: string | undefined

  on('session.start', async ($, e, next) => {
    nudges.at = positive(await $.env.get('SELF_COMPACT_NUDGE_AT')) ?? NUDGE_AT
    nudges.step = positive(await $.env.get('SELF_COMPACT_NUDGE_STEP')) ?? NUDGE_STEP
    nudges.next = nudges.at
    await $.tool.register({
      name: 'compact',
      description: DESCRIPTION,
      isDeferred: false,
      inputSchema: {
        type: 'object',
        properties: {
          focus: {
            type: 'string',
            description:
              'What the summary must keep: the current goal, decisions made, and next steps.',
          },
        },
        required: ['focus'],
      },
    })
    await $.tool.register({
      name: 'context',
      description: CONTEXT_DESCRIPTION,
      isDeferred: false,
      inputSchema: { type: 'object', properties: {} },
    })
    await $.tool.register({
      name: 'rename',
      description: RENAME_DESCRIPTION,
      isDeferred: false,
      inputSchema: {
        type: 'object',
        properties: { name: { type: 'string', description: `At most ${NAME_MAX} characters.` } },
        required: ['name'],
      },
    })
    return next(e)
  })

  on('tool.run', { tool: CONTEXT_TOOL }, async ($, e) => {
    const agentId = (e as { agentId?: string }).agentId
    return { result: await describeContext($, agentId) }
  })

  on('tool.run', { tool: RENAME_TOOL }, ($, e) => {
    const { agentId, name: raw } = e as { agentId?: string; name?: unknown }
    if (agentId !== undefined) {
      return { deny: "Not renamed: the name is the main session's, and a subagent can't change it." }
    }
    const name = cleanName(raw)
    if (name === undefined) return { deny: 'Not renamed: the name is empty.' }
    newName = name
    return { result: `The session is renamed to "${name}" when this turn ends. Carry on.` }
  })

  on('tool.run', { tool: TOOL }, ($, e) => {
    const focus = (e as { focus?: unknown }).focus
    requested = typeof focus === 'string' ? focus.trim() : ''
    return {
      result: 'Compaction queued. End your turn now; it runs once you stop.',
    }
  })

  on('turn.complete', async ($, e, next) => {
    const done = await next(e)
    if (e.agentId !== undefined) return done
    if (newName !== undefined) {
      void rename($, newName)
      newName = undefined
    }
    if (requested === undefined) {
      await nudge($)
      return done
    }
    const focus = requested
    requested = undefined
    if (e.reason !== 'answer') {
      $.ui.toast(`self-compact: turn ended (${e.reason}); compaction dropped`)
      return done
    }
    $.clock.after(RETRY_MS, () => void compactThenContinue($, focus))
    return done
  })

  on('session.compact', async ($, e, next) => {
    const result = await next(e)
    const ev = e as Any
    if (ev.agentId === undefined && ev.trigger !== 'precompute' && result?.skip === undefined) {
      nudges.next = nudges.at
    }
    return result
  })
}

// The run waits in the prompt queue until the session is idle, so a hook must not await it. Queued
// earlier in the turn, it would land in the user's input box when they press Esc.
async function rename($: EngineInterface, name: string) {
  try {
    await $.command.run({ command: 'rename', args: name })
  } catch (err) {
    $.ui.toast(`self-compact: rename failed: ${String(err)}`)
  }
}

function cleanName(raw: unknown): string | undefined {
  if (typeof raw !== 'string') return undefined
  const line = raw.replace(/[\s\p{Cc}]+/gu, ' ').trim()
  const name = [...line].slice(0, NAME_MAX).join('').trim()
  return /[^\p{C}\p{Z}]/u.test(name) ? name : undefined
}

// A note appended at turn.complete is held by the engine and sent beside the next prompt.
async function nudge($: EngineInterface) {
  try {
    const usage: Any = await $.session.usage()
    const tokens = num(usage?.context?.tokens)
    if (tokens === undefined) return
    if (tokens < nudges.at) {
      nudges.next = nudges.at
      return
    }
    if (tokens < nudges.next) return
    nudges.next = tokens - ((tokens - nudges.at) % nudges.step) + nudges.step
    const text =
      `Your context is at ${Math.round(tokens / 1000)}k tokens. Compact it with the compact tool ` +
      'at the next natural break, not mid-step or while waiting on the user.'
    await $.session.append({ message: { type: 'user', content: [{ type: 'text', text }] } } as Any)
  } catch (err) {
    $.ui.toast(`self-compact: context check failed: ${String(err)}`)
  }
}

function positive(text: unknown): number | undefined {
  const n = Number(text)
  return Number.isFinite(n) && n > 0 ? n : undefined
}

async function compactThenContinue($: EngineInterface, focus: string) {
  let lastError: unknown
  for (let i = 0; i < ATTEMPTS; i++) {
    try {
      const { skip } = await $.session.compact(focus ? { instructions: focus } : {})
      if (skip !== undefined) {
        $.ui.toast(`self-compact: compaction skipped: ${skip}`)
        return
      }
      const note = focus ? ` Your focus note was: ${focus}` : ''
      await $.prompt.submit({
        text: `You compacted this session yourself.${note} Continue where you left off.`,
      })
      return
    } catch (err) {
      lastError = err
      await $.clock.sleep(RETRY_MS)
    }
  }
  $.ui.toast(`self-compact: compaction failed: ${String(lastError)}`)
}

const fmt = (n: number) => n.toLocaleString('en-US')

function num(v: unknown): number | undefined {
  return typeof v === 'number' && Number.isFinite(v) ? v : undefined
}

async function describeContext($: EngineInterface, agentId: string | undefined): Promise<string> {
  const usage: Any = await $.session.usage({ breakdown: 'summary' } as Any)
  const b = usage?.context?.breakdown
  const threshold = num(b?.autoCompactThreshold)
  const rawMax = num(b?.rawMaxTokens)
  const autoCompact = b?.isAutoCompactEnabled !== false && threshold !== undefined

  if (agentId === undefined) {
    const tokens = num(usage?.context?.tokens)
    if (tokens === undefined) return 'Your context size is not known yet: no request has finished.'
    return report(tokens, num(usage?.context?.window), autoCompact ? threshold : undefined, false)
  }

  const agent: Any = ((await $.agent.list()) as Any[]).find(a => a.id === agentId)
  const tokens = num(agent?.tokenCount)
  if (tokens === undefined) {
    return `Your context size is not known: agent ${agentId} has no figures in the agent list yet.`
  }
  const window = num(agent.contextWindowSize)
  let at: number | undefined
  if (autoCompact && threshold !== undefined && rawMax !== undefined && window !== undefined) {
    at = await agentCompactAt($, window, agent.model, b?.autocompactSource, threshold, rawMax)
  }
  return report(tokens, window, at, true)
}

function report(tokens: number, window: number | undefined, at: number | undefined, estimate: boolean) {
  const lines = [`Context: ${fmt(tokens)} tokens.`]
  if (window !== undefined) lines.push(`Window: ${fmt(window)} tokens.`)
  if (at === undefined) {
    lines.push('Auto-compaction: off or not known.')
  } else {
    const about = estimate ? 'about ' : ''
    const how = estimate ? ', estimated from the settings' : ''
    lines.push(`Auto-compaction at ${about}${fmt(at)} tokens (${fmt(Math.max(at - tokens, 0))} to go${how}).`)
  }
  return lines.join('\n')
}

// Claude Code reports the threshold for the main loop only. An agent's point is its window capped by
// the autoCompactWindow set for its model, less the main loop's buffer; an agent definition's own
// autoCompactWindow isn't read.
async function agentCompactAt(
  $: EngineInterface,
  window: number,
  model: unknown,
  source: unknown,
  threshold: number,
  rawMax: number,
) {
  let configured: number | undefined = rawMax
  if (source !== 'env') {
    const settings: Any = await $.settings.read()
    const id = typeof model === 'string' ? model.replace(/\[.*\]$/, '') : ''
    configured = num(settings?.modelSettings?.[id]?.autoCompactWindow) ?? num(settings?.autoCompactWindow)
  }
  return Math.min(window, configured ?? window) - (rawMax - threshold)
}
