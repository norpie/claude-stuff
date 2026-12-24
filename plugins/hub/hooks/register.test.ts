import { expect, mock, test } from 'claude-code/testing'

type Any = any

const REPOS: Record<string, Any> = {
  '/r/app': { root: '/r/app', mainRoot: '/r/app', remote: 'git@h:u/app.git', branch: 'work' },
  '/r/app/.claude/worktrees/w': {
    root: '/r/app/.claude/worktrees/w',
    mainRoot: '/r/app',
    remote: 'git@h:u/app.git',
    branch: 'side',
  },
  '/r/app/vendor/lib': { root: '/r/app/vendor/lib', mainRoot: null, remote: null, branch: 'main' },
  '/r/notes': { root: '/r/notes', mainRoot: null, remote: null, branch: 'main' },
}

function repoOf(path: string) {
  const root = Object.keys(REPOS)
    .filter((r) => path === r || path.startsWith(`${r}/`))
    .sort((a, b) => b.length - a.length)[0]
  return root ? { vcs: 'git', revision: null, defaultBranch: null, ...REPOS[root] } : null
}

// Runs a session started in `root`, then a turn that leaves its shell in each of `cwds`. Returns the hellos.
async function hellos($: Any, on: Any, root: string, cwds: string[]) {
  const sent: Any[] = []
  const at = { cwd: root }
  const clock = mock.clock(on)
  mock.env(on, { CLAUDE_HUB_SOCKET: '/tmp/none.sock' })
  mock.store(on)
  on('session.cwd', () => ({ value: at.cwd }))
  on('session.root', () => ({ value: root }))
  on('session.id', () => ({ value: 's1' }))
  on('vcs.detect', (_: Any, e: Any) => repoOf(e.path))
  on('http.fetch', (_: Any, e: Any) => {
    if (e.url.endsWith('/mod/hello')) sent.push(JSON.parse(e.init.body))
    return { value: { ok: true, status: 200, headers: {}, text: '{"known":true,"commands":[]}' } }
  })
  on('turn.complete', (_: Any, e: Any) => ({ text: e.answer }))
  for (const cwd of [root, ...cwds]) {
    at.cwd = cwd
    await $.turn.complete({ turnId: 't', reason: 'answer', answer: '', durationMs: 1, isAborted: false })
    await clock.advance(500)
  }
  return sent.map((h) => [h.cwd, h.start_dir, h.repo_root, h.repo_remote, h.branch])
}

const APP = ['/r/app', 'git@h:u/app.git']

test('a cd into another repo keeps the project and its branch', async ($, on) => {
  expect(await hellos($, on, '/r/app', ['/r/notes/app'])).toEqual([
    ['/r/app', '/r/app', ...APP, 'work'],
    ['/r/notes/app', '/r/app', ...APP, 'work'],
  ])
})

test('a cd into a worktree of the project takes its branch', async ($, on) => {
  expect(await hellos($, on, '/r/app', ['/r/app/.claude/worktrees/w'])).toEqual([
    ['/r/app', '/r/app', ...APP, 'work'],
    ['/r/app/.claude/worktrees/w', '/r/app', ...APP, 'side'],
  ])
})

test('a session started in a worktree counts as its repo', async ($, on) => {
  const w = '/r/app/.claude/worktrees/w'
  expect(await hellos($, on, w, ['/r/notes'])).toEqual([
    [w, w, ...APP, 'side'],
    ['/r/notes', w, ...APP, 'side'],
  ])
})

test('a session started in the notes repo is of the notes repo', async ($, on) => {
  expect(await hellos($, on, '/r/notes', [])).toEqual([['/r/notes', '/r/notes', '/r/notes', undefined, 'main']])
})

test('a session started outside any repo is of the one its shell is in', async ($, on) => {
  expect(await hellos($, on, '/data', ['/r/app/src'])).toEqual([
    ['/data', '/data', undefined, undefined, undefined],
    ['/r/app/src', '/data', ...APP, 'work'],
  ])
})

const COPY = { path: '/copy', vcs: 'git' }
const WORKTREE = '/r/app/.claude/worktrees/w'

// Asks for a working copy made from `from` in a session started in `root`.
function isolate($: Any, on: Any, root: string, from: string, more: Any = {}) {
  on('session.root', () => ({ value: root }))
  on('vcs.detect', (_: Any, e: Any) => repoOf(e.path))
  on('vcs.isolate', () => COPY)
  return $.vcs.isolate({ name: 'agent-a', from, for: 'agent', agentId: 'a', base: 'head', ...more })
}

test("an agent's worktree is refused in another repo", async ($, on) => {
  expect(await isolate($, on, '/r/app', '/r/notes/app')).toEqual({
    deny: "the shell is in /r/notes/app, so the agent's worktree would be made in another repo (/r/notes). Run cd /r/app first, then start the agent again.",
  })
})

for (const [name, root, from, more] of [
  ['from the project', '/r/app', '/r/app/src', {}],
  ["from one of the project's worktrees", '/r/app', WORKTREE, {}],
  ['from a repo nested in the project', '/r/app', '/r/app/vendor/lib', {}],
  ['in a session started in the notes repo', '/r/notes', '/r/notes/app', {}],
  ['in a session started in a worktree', WORKTREE, '/r/app', {}],
  ['in a session started outside any repo', '/data', '/r/notes', {}],
  ["for a subagent's own agent", '/r/app', '/r/notes', { parentAgentId: 'p' }],
  ["for a session's own worktree", '/r/app', '/r/notes', { for: 'session', agentId: undefined }],
] as const) {
  test(`a worktree is made ${name}`, async ($, on) => {
    expect(await isolate($, on, root, from, more)).toEqual(COPY)
  })
}

for (const broken of ['session.root', 'vcs.detect'] as const) {
  test(`a worktree is made when ${broken} fails`, async ($, on) => {
    on(broken, () => {
      throw new Error('no')
    })
    on('vcs.isolate', () => COPY)
    if (broken !== 'session.root') on('session.root', () => ({ value: '/r/app' }))
    if (broken !== 'vcs.detect') on('vcs.detect', (_: Any, e: Any) => repoOf(e.path))
    expect(await $.vcs.isolate({ name: 'agent-a', from: '/r/notes', for: 'agent', agentId: 'a', base: 'head' })).toEqual(COPY)
  })
}

const CHECKIN = 'Check-in: check on the running agents per ~/.claude/workflow/LEAD.md.'
const ORCHESTRATOR_CHECKIN =
  'Orchestrator check-in: run workflow-overview --seen and act on it per ~/.claude/workflow/ORCHESTRATOR.md and your standing duties.'
const MIN = 60_000
const NOW = 1_700_000_000_000
const SILENT = { exitCode: 0, stdout: '', stderr: '' }

const assistant = (more: Any = {}) => JSON.stringify({ type: 'assistant', isSidechain: false, ...more })
const apiError = (error: string, resetsAt?: unknown) =>
  assistant({ isApiErrorMessage: true, apiError: error, apiErrorParams: { rate_limit_info: { resetsAt } } })
const limit = (resetsAt?: unknown) => apiError('usage_limit_reached', resetsAt)
const AHEAD = NOW / 1000 + 3600
const tailOf = (...lines: string[]) => ({ exitCode: 0, stdout: `${lines.join('\n')}\n` })

// A lead whose check-in would be dropped, unless a test changes what the script, `tail` or the root answer.
function lead($: Any, on: Any) {
  const at = {
    script: SILENT as Any,
    tail: tailOf(assistant()) as Any,
    root: '/r/app' as string | undefined,
    transcript: '/t/s1.jsonl',
    runs: [] as Any[],
    entered: [] as string[],
    clock: mock.clock(on, { now: NOW }),
    turn: (more: Any = {}) =>
      $.turn.complete({ turnId: 't', reason: 'answer', answer: '', durationMs: 1, isAborted: false, ...more }),
    submit: (more: Any = {}) =>
      $.prompt.submit({ text: CHECKIN, origin: { kind: 'scheduled-trigger' }, wait: false, ...more }),
    scripts: () => at.runs.filter((r) => r.argv[0].startsWith('workflow-')),
  }
  mock.env(on, {})
  mock.store(on)
  on('session.root', () => ({ value: at.root }))
  on('session.info', () => ({ value: { transcriptPath: at.transcript } }))
  on('process.run', (_: Any, e: Any) => {
    at.runs.push(e)
    const answer = e.argv[0] === 'tail' ? at.tail : at.script
    if (answer instanceof Error) throw answer
    return { value: { stderr: '', isStdoutTruncated: false, isStderrTruncated: false, ...answer } }
  })
  on('prompt.submit', (_: Any, e: Any) => {
    at.entered.push(e.text)
    return { text: e.text }
  })
  on('turn.complete', (_: Any, e: Any) => ({ text: e.answer }))
  on('session.end', () => ({ sessionId: 's1' }))
  on('classic.PostModelSwitch', () => ({}))
  return at
}

async function dropped(at: Any, reason: string | RegExp = 'check-in skipped: nothing found', more: Any = {}) {
  const result: Any = await at.submit(more)
  if (typeof reason === 'string') expect(result.drop).toEqual(reason)
  else expect(result.drop).toMatch(reason)
  expect(at.entered).toEqual([])
}

async function through(at: Any, more: Any = {}) {
  const text = more.text ?? CHECKIN
  expect(await at.submit(more)).toEqual({ text })
  expect(at.entered).toEqual([text])
}

test('a check-in that finds nothing is dropped, the script run in the project', async ($, on) => {
  const at = lead($, on)
  await at.turn()
  await dropped(at)
  expect(at.runs.map((r) => r.argv)).toEqual([['tail', '-n', '200', '/t/s1.jsonl'], ['workflow-checkin']])
  expect(at.scripts()[0].init.cwd).toBe('/r/app')
})

for (const [name, change] of [
  ['the script prints', { script: { ...SILENT, stdout: 'housekeeping: x\n' } }],
  ['the script prints on stderr', { script: { ...SILENT, stderr: 'warning\n' } }],
  ['the script fails', { script: { ...SILENT, exitCode: 1 } }],
  ['the script times out', { script: new Error('timed out') }],
  ['the root is unknown', { root: undefined }],
  ['there is no transcript', { transcript: '' }],
  ['tail fails', { tail: { ...tailOf(assistant()), exitCode: 1 } }],
  ["tail's output is cut", { tail: { ...tailOf(assistant()), isStdoutTruncated: true } }],
  ['the transcript holds no reply', { tail: tailOf('{"type":"user"}') }],
  ['the last reply is damaged', { tail: tailOf(assistant(), '{"type":"assistant","mess') }],
  ['the last reply was another API error', { tail: tailOf(apiError('overloaded', AHEAD)) }],
  ["the limit's reset has passed", { tail: tailOf(limit(NOW / 1000 - 1)) }],
  ['the limit names no reset', { tail: tailOf(limit()) }],
  ["the limit's reset isn't a number", { tail: tailOf(limit(String(AHEAD))) }],
] as const) {
  test(`a check-in is let through when ${name}`, async ($, on) => {
    const at = lead($, on)
    Object.assign(at, change)
    await at.turn()
    await through(at)
  })
}

test("the orchestrator's check-in is dropped when nothing is new, asked in its folder", async ($, on) => {
  const at = lead($, on)
  at.root = '/data/orchestrator'
  await at.turn()
  await dropped(at, undefined, { text: ORCHESTRATOR_CHECKIN })
  expect(at.scripts().map((r: Any) => r.argv)).toEqual([['workflow-overview', '--new']])
  expect(at.scripts()[0].init.cwd).toBe('/data/orchestrator')
})

for (const [name, script] of [
  ['something is new', { ...SILENT, stdout: 'disk: 140 GB free\n' }],
  ['the script fails', { ...SILENT, exitCode: 1 }],
  ['the script is missing', new Error('ENOENT')],
] as const) {
  test(`the orchestrator's check-in is let through when ${name}`, async ($, on) => {
    const at = lead($, on)
    at.script = script
    await at.turn()
    await through(at, { text: ORCHESTRATOR_CHECKIN })
  })
}

test("the orchestrator's check-in is let through 30 minutes after its last turn", async ($, on) => {
  const at = lead($, on)
  await at.turn()
  await at.clock.advance(30 * MIN)
  await through(at, { text: ORCHESTRATOR_CHECKIN })
  expect(at.scripts()).toEqual([])
})

for (const [name, more] of [
  ['typed', { origin: { kind: 'composer' } }],
  ['in other words from the timer', { text: `${ORCHESTRATOR_CHECKIN} Now.` }],
] as const) {
  test(`the orchestrator's check-in ${name} is never dropped`, async ($, on) => {
    const at = lead($, on)
    await at.turn()
    await through(at, { text: ORCHESTRATOR_CHECKIN, ...more })
    expect(at.runs).toEqual([])
  })
}

test('a check-in is dropped 29 minutes after the last turn and let through at 30', async ($, on) => {
  const at = lead($, on)
  await at.turn()
  await at.clock.advance(29 * MIN)
  await dropped(at)
  await at.clock.advance(MIN)
  await through(at)
})

test('a check-in is let through before any turn of the main conversation', async ($, on) => {
  const at = lead($, on)
  await at.turn({ agentId: 'a' })
  await through(at)
})

test("an agent's turn doesn't put off the check-in", async ($, on) => {
  const at = lead($, on)
  await at.turn()
  await at.clock.advance(30 * MIN)
  await at.turn({ agentId: 'a' })
  await through(at)
})

test('a check-in is let through after an aborted turn', async ($, on) => {
  const at = lead($, on)
  await at.turn({ reason: 'aborted', isAborted: true })
  await through(at)
})

test('a check-in is let through after the session ended', async ($, on) => {
  const at = lead($, on)
  await at.turn()
  await $.session.end({ reason: 'clear', sessionId: 's1' } as Any)
  await through(at)
})

test('a check-in is dropped while the usage limit holds, without running the script', async ($, on) => {
  const at = lead($, on)
  at.tail = tailOf(assistant(), limit(AHEAD), '{"type":"system"}')
  at.script = { ...SILENT, stdout: 'something\n' }
  await at.turn({ reason: 'error' })
  await dropped(at, /^check-in skipped: the usage limit resets at (\d\d-\d\d )?\d\d:\d\d$/)
  expect(at.scripts()).toEqual([])
})

for (const [name, after] of [
  ['a model switch', (_: Any, $: Any) => $.classic.PostModelSwitch({ to_model: 'claude-other' })],
  ['30 minutes', (at: Any) => at.clock.advance(30 * MIN)],
] as const) {
  test(`a check-in is let through at a limit after ${name}`, async ($, on) => {
    const at = lead($, on)
    at.tail = tailOf(limit(AHEAD))
    await at.turn({ reason: 'error' })
    await after(at, $)
    await through(at)
  })
}

const SIDE_LIMIT = assistant({
  isSidechain: true,
  apiError: 'usage_limit_reached',
  apiErrorParams: { rate_limit_info: { resetsAt: AHEAD } },
})

for (const [name, lines] of [
  ["a subagent's limit", [assistant(), SIDE_LIMIT]],
  ['a limit before a normal reply', [limit(AHEAD), assistant()]],
] as const) {
  test(`${name} doesn't count`, async ($, on) => {
    const at = lead($, on)
    at.tail = tailOf(...lines)
    await at.turn()
    await dropped(at)
  })
}

for (const [name, more] of [
  ['typed', { origin: { kind: 'composer' } }],
  ['from a plugin', { origin: { kind: 'plugin', name: 'x' } }],
  ['of unknown origin', { origin: { kind: 'unclassified' } }],
  ['entering a running turn', { turnId: 't2' }],
  ['with an attachment', { attachments: [{ type: 'image' }] }],
  ['in other words from the timer', { text: `${CHECKIN} ` }],
] as const) {
  test(`a check-in ${name} is never dropped`, async ($, on) => {
    const at = lead($, on)
    await at.turn()
    await through(at, more)
    expect(at.runs).toEqual([])
  })
}
