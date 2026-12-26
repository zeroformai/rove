// Launch a verified previous Windows release, then the candidate twice in the
// same disposable profile. No CDP, production profile or real login is used.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, realpath, rm } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { setTimeout as delay } from 'node:timers/promises';
import { createLegacyNativeProfile } from './native-profile-fixture.mjs';

const [oldPath, newPath] = process.argv.slice(2);
assert.ok(oldPath && newPath, 'Pass the previous and candidate Rove.exe paths');
const previous = await realpath(oldPath);
const candidate = await realpath(newPath);
assert.notEqual(previous, candidate);
const profile = await mkdtemp(join(tmpdir(), 'rove-upgrade-'));
const database = join(profile, 'era.sqlite');
const reports = [];
let launch = 0;
const server = createServer((req, res) => {
  if (req.url === '/left' || req.url === '/right') {
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' });
    res.end(`<!doctype html><title>Launch ${launch} ${req.url}</title>
      <script>
        const key = location.pathname;
        const stored = localStorage.getItem(key);
        const cookie = document.cookie.includes(key.slice(1) + '=saved');
        localStorage.setItem(key, 'remembered');
        document.cookie = key.slice(1) + '=saved; Max-Age=3600; Path=/';
        fetch('/ready?pane=' + key + '&storage=' + stored + '&cookie=' + cookie);
      </script>`);
    return;
  }
  if (req.url.startsWith('/ready?')) reports.push(new URL(req.url, 'http://localhost').searchParams);
  res.writeHead(204).end();
});

function withDb(callback) {
  const db = new DatabaseSync(database);
  try { return callback(db); } finally { db.close(); }
}
const stateOf = db => JSON.parse(db.prepare('SELECT json FROM session WHERE id=1').get().json);

async function run(exe) {
  launch++;
  reports.length = 0;
  const child = spawn(exe, [], {
    env: { ...process.env, ERA_DATA_DIR: profile, ROVE_DEVTOOLS_MCP: '0', ERA_DEBUG_PORT: '' },
    windowsHide: true, stdio: ['ignore', 'ignore', 'inherit'],
  });
  const exited = once(child, 'exit');
  try {
    const deadline = Date.now() + 45000;
    while (reports.length < 2 && Date.now() < deadline && child.exitCode === null) await delay(100);
    assert.equal(child.exitCode, null, 'browser exited before restoring the split');
    assert.deepEqual(reports.map(r => r.get('pane')).sort(), ['/left', '/right']);
    if (launch > 1) {
      assert.ok(reports.every(r => r.get('storage') === 'remembered'), 'website localStorage preserved');
      assert.ok(reports.every(r => r.get('cookie') === 'true'), 'persistent website cookies preserved');
    }
    execFileSync('powershell.exe', ['-NoProfile', '-Command', [
      '$p = Get-Process -Id $env:ROVE_UPGRADE_PID -ErrorAction Stop',
      'if ($p.Path -ne $env:ROVE_UPGRADE_EXE -or !$p.CloseMainWindow()) { throw "Could not close test host" }',
    ].join('\n')], { env: { ...process.env, ROVE_UPGRADE_PID: String(child.pid), ROVE_UPGRADE_EXE: exe }, windowsHide: true });
    const quitBy = Date.now() + 15000;
    while (child.exitCode === null && Date.now() < quitBy) await delay(100);
    assert.equal(child.exitCode, 0, 'normal quit');
  } finally {
    if (child.exitCode === null) child.kill();
    await exited;
  }
}

try {
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const base = 'http://127.0.0.1:' + server.address().port;
  createLegacyNativeProfile(profile, {
    devtoolsMcp: false, askBeforeQuit: false, searchSuggestions: false,
    defaultPageZoom: 1.1, rememberHistory: true,
  });
  withDb(db => {
    const state = stateOf(db);
    const tab = state.tabs.find(t => t.id === 'start');
    state.tabs = [
      { ...tab, url: base + '/left', splitWith: 'peer', customTitle: '已保存的标签' },
      { ...tab, id: 'peer', url: base + '/right', muted: true },
    ];
    state.splitRatios = [{ left: 'start', right: 'peer', ratio: 0.38 }];
    state.sidebarWidth = 267;
    state.favorites = [{ id: 'saved', title: '收藏', url: base + '/saved' }];
    state.pins = [{ id: 'pinned', spaceId: 'personal', title: '固定', url: base + '/pin' }];
    db.prepare('UPDATE session SET json=? WHERE id=1').run(JSON.stringify(state));
    // Profiles predating visit counts have the original three-column table.
    db.exec('CREATE TABLE history(url TEXT PRIMARY KEY, title TEXT NOT NULL, visited INTEGER NOT NULL)');
    db.prepare('INSERT INTO history VALUES(?, ?, ?)').run(base + '/original', '旧版搜索记录', 100);
  });
  await run(previous);
  const original = withDb(db => {
    const state = stateOf(db);
    assert.equal(state.settings.defaultPageZoom, 1.1);
    assert.equal(state.favorites[0].title, '收藏');
    assert.equal(state.pins[0].title, '固定');
    assert.equal(state.splitRatios[0].ratio, 0.38);
    const item = { id: 'saved', started: 123, finished: 124, filename: 'saved.txt', path: join(profile, 'saved.txt'),
      url: base + '/saved.txt', state: 'finished', received: 42, total: 42 };
    db.prepare('INSERT INTO downloads(id,started,json) VALUES(?,?,?)').run(item.id, item.started, JSON.stringify(item));
    return state;
  });
  for (const exe of [candidate, candidate]) {
    await run(exe);
    withDb(db => {
      const restored = stateOf(db);
      for (const key of ['activeSpace', 'activeTab', 'spaces', 'splitRatios', 'sidebarWidth', 'pins', 'favorites']) {
        assert.deepEqual(restored[key], original[key], key);
      }
      for (const key of ['askBeforeQuit', 'searchSuggestions', 'defaultPageZoom', 'rememberHistory']) {
        assert.equal(restored.settings[key], original.settings[key], key);
      }
      assert.deepEqual(restored.tabs.map(t => [t.id, t.url, t.splitWith, t.muted, t.customTitle]),
        original.tabs.map(t => [t.id, t.url, t.splitWith, t.muted, t.customTitle]));
      assert.equal(JSON.parse(db.prepare('SELECT json FROM downloads WHERE id=?').get('saved').json).filename, 'saved.txt');
      assert.equal(db.prepare('SELECT visit_count FROM history WHERE url=?').get(base + '/original').visit_count, 1);
      assert.equal(db.prepare('SELECT url FROM history_fts WHERE history_fts MATCH ?').get('旧版搜索').url, base + '/original');
      assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check, 'ok');
    });
  }
  console.log('Upgrade and restart passed', { previous, candidate });
} finally {
  server.closeAllConnections();
  server.close();
  await rm(profile, { recursive: true, force: true, maxRetries: 12, retryDelay: 100 });
}
