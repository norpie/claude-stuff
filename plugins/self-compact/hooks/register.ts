import type { EngineInterface, Register } from 'claude-code'
import type { Windows } from '../types'

type Any = any

const WINDOWS = { plugin: 'self-compact', key: 'windows' } as const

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
  "Compact the main session's conversation context; a subagent can't use it. Call this at a " +
  'natural break, such as after finishing a phase or before starting a large new subtask, when ' +
  'the context is full of material you no longer need. After calling it, end your turn ' +
  "immediately: the compaction runs once your turn ends, and you then receive a 'Continue where " +
  "you left off.' message. Don't call it mid-step or while waiting on the user."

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
    await attempt(() => currentWindows($))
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
    const { agentId, focus } = e as { agentId?: string; focus?: unknown }
    if (agentId !== undefined) {
      return {
        deny:
          'Not compacted: this tool compacts the main session, not a subagent. Carry on; your own ' +
          'context is compacted automatically when it fills up.',
      }
    }
    requested = typeof focus === 'string' ? focus.trim() : ''
    return {
      result: 'Compaction queued. End your turn now; it runs once you stop.',
    }
  })

  on('turn.complete', async ($, e, next) => {
    const done = await next(e)
    if (e.agentId !== undefined) return done
    await attempt(() => currentWindows($))
    // After an interruption commands are refused until the user sends something, so the name is kept for
    // the next turn's end.
    if (newName !== undefined && e.reason !== 'aborted') {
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

  const agents = (await $.agent.list()) as Any[]
  const agent = agents.find(a => a.id === agentId)
  const tokens = num(agent?.tokenCount)
  if (tokens === undefined) {
    return `Your context size is not known: agent ${agentId} has no figures in the agent list yet.`
  }
  const window = num(agent.contextWindowSize)
  let at: number | undefined
  if (autoCompact && threshold !== undefined && rawMax !== undefined) {
    const own = await agentWindow($, agents, agent, await currentWindows($))
    if (own !== undefined) at = own - (rawMax - threshold)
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

// Claude Code reads the window settings once, at the session's start, and again only on /autocompact, which
// shows as a new window for the main loop on the same model. `$.state` keeps them over a hot reload.
async function currentWindows($: EngineInterface): Promise<Windows> {
  const usage: Any = await attempt(() => $.session.usage({ breakdown: 'summary' } as Any))
  const b = usage?.context?.breakdown
  const mainModel = typeof b?.model === 'string' ? modelId(b.model) : undefined
  const mainWindow = num(b?.rawMaxTokens)
  const { value: saved } = await $.state.get(WINDOWS)
  if (saved !== undefined && (mainModel === undefined || mainWindow === undefined)) return saved
  if (saved !== undefined && saved.mainModel === mainModel && saved.mainWindow === mainWindow) return saved
  const reread = saved === undefined || (saved.mainModel === mainModel && saved.mainWindow !== undefined)
  const now: Windows = { ...(reread ? await readWindows($) : saved) }
  if (mainModel !== undefined && mainWindow !== undefined) Object.assign(now, { mainModel, mainWindow })
  await $.state.set(WINDOWS, now)
  return now
}

async function readWindows($: EngineInterface): Promise<Windows> {
  const settings: Any = await $.settings.read()
  const found: Windows = { models: {} }
  const env = positive(await $.env.get('CLAUDE_CODE_AUTO_COMPACT_WINDOW'))
  if (env !== undefined) found.env = env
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
async function agentWindow(
  $: EngineInterface,
  agents: Any[],
  agent: Any,
  set: Windows,
): Promise<number | undefined> {
  const parent = agents.find(a => a.id === agent.parentId)
  if (agent.type === 'fork') {
    if (parent !== undefined) return agentWindow($, agents, parent, set)
    if (agent.parentId === undefined) return set.mainWindow
  }
  const window = num(agent.contextWindowSize)
  if (window === undefined) return undefined
  const id = typeof agent.model === 'string' ? modelId(agent.model) : ''
  const configured = id === set.mainModel ? set.mainWindow : (set.env ?? set.models[id] ?? set.all)
  for (let a = agent; a !== undefined; a = agents.find(up => up.id === a.parentId)) {
    const own = await definitionWindow($, a)
    if (own !== undefined) return Math.min(window, own)
  }
  return Math.min(window, configured ?? window)
}

// The definition Claude Code would pick: the nearest project folder's, then the user's.
async function definitionWindow($: EngineInterface, agent: Any): Promise<number | undefined> {
  const type = String(agent.type ?? '')
  if (!type || /[:/]/.test(type)) return undefined
  const root = (await attempt(() => $.session.repo()))?.root
  const dirs: string[] = []
  for (let dir: string = agent.cwd ?? (await $.session.cwd()); dir; ) {
    dirs.push(`${dir}/.claude/agents`)
    const parent = dir.replace(/\/[^/]*$/, '')
    if (dir === root || parent === dir) break
    dir = parent
  }
  const home = await $.env.get('HOME')
  const config = (await $.env.get('CLAUDE_CONFIG_DIR')) || (home ? `${home}/.claude` : undefined)
  if (config) dirs.push(`${config}/agents`)
  for (const dir of dirs) {
    const text = await attempt(() => $.fs.read(`${dir}/${type}.md`))
    if (typeof text !== 'string') continue
    const head = /^---\r?\n([\s\S]*?)\r?\n---/.exec(text)
    const found = head && /^autoCompactWindow:\s*(\d+)\s*$/m.exec(head[1] ?? '')
    return found ? Number(found[1]) : undefined
  }
  return undefined
}

const modelId = (model: string) => model.replace(/\[.*\]$/, '')

async function attempt<T>(fn: () => Promise<T>): Promise<T | undefined> {
  try {
    return await fn()
  } catch {
    return undefined
  }
}
