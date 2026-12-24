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
