import type { EngineInterface, Register } from 'claude-code'

const TOOL = 'mcp__self-compact__compact'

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

export const register: Register = on => {
  // Set by the tool, taken by the main loop's next turn.complete.
  let requested: string | undefined

  on('session.start', async ($, e, next) => {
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
    return next(e)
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
    if (e.agentId !== undefined || requested === undefined) return done
    const focus = requested
    requested = undefined
    if (e.reason !== 'answer') {
      $.ui.toast(`self-compact: turn ended (${e.reason}); compaction dropped`)
      return done
    }
    $.clock.after(RETRY_MS, () => void compactThenContinue($, focus))
    return done
  })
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
