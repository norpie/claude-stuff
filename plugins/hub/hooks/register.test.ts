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
