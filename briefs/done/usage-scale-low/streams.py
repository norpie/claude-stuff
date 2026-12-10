"""Adds a known outside stream to weekly_all's readings in a copy of usage.db and prints what forecast_db makes of it.
streams.py <usage.db copy> <forecast_db binary>; each case is judged at the last reading under 98%."""
import datetime as D, math, os, re, shutil, sqlite3, subprocess, sys
db, binary = sys.argv[1:3]
us = lambda s: int(D.datetime.fromisoformat(s + '+00:00').timestamp() * 1e6)
A, B = (us('2026-11-29 23:52'), us('2026-12-02 23:00')), (us('2026-12-02 23:00'), us('2026-12-09 23:00'))
cases = [('A, 1%/h for 12 h', A, 30, 42, 1), ('A, 5%/h for 3 h', A, 40, 43, 5),
         ('B, 1%/h for 10 h overnight', B, 30, 40, 1), ('B, 1%/h for 24 h', B, 100, 124, 1),
         ('B, .5%/h for 48 h', B, 60, 108, .5), ('B, 4%/h for 5 h', B, 120, 125, 4),
         ('B, .5%/h for 8 h', B, 72, 80, .5), ('B, .15%/h all week', B, 0, 168, .15)]
for name, (start, end), h0, h1, rate in cases:
    path = '/tmp/usage-scale/stream.db'
    for s in ('', '-wal', '-shm'):
        if os.path.exists(path + s): os.remove(path + s)
    shutil.copy(db, path)
    c = sqlite3.connect(path)
    rows = c.execute("select l.rowid, s.fetched_at, l.percent from limit_readings l join snapshots s on s.id=l.snapshot_id "
                     "where l.kind='weekly_all' and s.fetched_at>? and s.fetched_at<? order by 2", (start, end)).fetchall()
    last = None
    for rowid, at, percent in rows:
        added = rate * min(max((at - start) / 3.6e9 - h0, 0), h1 - h0)
        total = min(math.floor(percent + added + 1e-9), 100)
        c.execute('update limit_readings set percent=? where rowid=?', (total, rowid))
        if total < 98: last = (at, added, total)
    c.commit(); c.close()
    when = D.datetime.fromtimestamp(last[0] / 1e6, D.timezone.utc).strftime('%Y-%m-%dT%H:%M:%S.%fZ')
    out = subprocess.run([binary, path, when], capture_output=True, text=True, check=True).stdout
    line = next(l for l in out.splitlines() if ' default ' in l and 'WeeklyAll' in l)
    e, usd = re.search(r'elsewhere ([\d.]+)%', line)[1], float(re.search(r'1% = \$([\d.]+)', line)[1])
    print(f'{name:28} at {when[5:16]} reading {last[2]:3}%, added {last[1]:5.1f}, found {e:>5}, scale {1 / usd:.4f}')
