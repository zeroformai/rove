// Exercise real WebView2 failures only in the child host's temporary profile.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { setTimeout as delay } from 'node:timers/promises';
import { chromium } from '@playwright/test';
import { createLegacyNativeProfile } from './native-profile-fixture.mjs';

const profile = await mkdtemp(join(tmpdir(), 'rove-recovery-'));
const downloadFolder = join(profile, 'Downloads');
await mkdir(downloadFolder);
createLegacyNativeProfile(profile, {
  askBeforeQuit: true, devtoolsMcp: false, autoCheckUpdates: false,
  searchSuggestions: false, websiteLanguage: 'ja-JP', downloadFolder,
});
const db = new DatabaseSync(join(profile, 'era.sqlite'));
const state = JSON.parse(db.prepare('SELECT json FROM session WHERE id=1').get().json);
state.favorites = [];
state.tabs = state.tabs.filter(tab => tab.id === 'start');
state.activeTab = state.tabs[0].id = randomUUID();
db.prepare('UPDATE session SET json=? WHERE id=1').run(JSON.stringify(state));
db.close();

const port = Number(process.env.ERA_SMOKE_PORT || 19992);
const output = resolve(process.env.ERA_SMOKE_OUTPUT || 'test-results/native-recovery');
await mkdir(output, { recursive: true });
const requests = [];
const count = path => requests.filter(req => req.path === path).length;
const server = createServer((req, res) => {
  if (req.url === '/favicon.ico') { res.writeHead(204); res.end(); return; }
  if (req.url === '/slow.txt') {
    res.writeHead(200, {
      'Content-Type': 'text/plain', 'Content-Length': 102400,
      'Content-Disposition': 'attachment; filename="slow.txt"',
    });
    res.write('partial download\n'.repeat(1024));
    return;
  }
  requests.push({ path: req.url, method: req.method, language: req.headers['accept-language'] });
  if (req.url === '/redirect') { res.writeHead(302, { Location: '/left' }); res.end(); return; }
  res.writeHead(200, { 'Content-Type': 'text/html', 'Cache-Control': 'no-store' });
  // Keep these documents loading until the test closes or crashes them.
  if (req.url === '/preview' || (req.url === '/loading' && count('/loading') === 1)) {
    res.write('<!doctype html><title>Still loading</title><h1>Partial</h1>');
    return;
  }
  res.end('<!doctype html><title>Test ' + req.url + '</title><h1>Loaded</h1><input>' +
    (req.url === '/right' ? '<a href="/slow.txt" download>Download</a>' : '') +
    (req.url === '/submitted' || req.url === '/left' ? '<iframe src="/frame"></iframe>' : ''));
});
await new Promise(done => server.listen(0, '127.0.0.1', done));
const base = 'http://127.0.0.1:' + server.address().port;
const checks = [];
const child = spawn(resolve(process.env.ERA_SMOKE_EXE || 'native/target/debug/rove.exe'), [], {
  env: { ...process.env, ERA_DATA_DIR: profile, ERA_DEBUG_PORT: String(port) },
  windowsHide: true, stdio: 'pipe',
});
child.stderr.on('data', chunk => process.stderr.write(chunk));
let uiBrowser, pageBrowser, ui;
async function waitFor(fn, label) {
  const until = Date.now() + 18000;
  while (Date.now() < until) {
    assert.equal(child.exitCode, null, 'host exited while waiting for ' + label);
    try { const value = await fn(); if (value) return value; } catch {}
    await delay(50);
  }
  throw Error('Timed out waiting for ' + label);
}
const connect = port => waitFor(() => chromium.connectOverCDP('http://127.0.0.1:' + port, { timeout: 2000 }), 'debugger ' + port);
const find = (browser, url) => waitFor(() => browser.contexts().flatMap(c => c.pages()).find(p => p.url() === url), url);
const send = command => ui.evaluate(cmd => window.ipc.postMessage(JSON.stringify(cmd)), command);
const snapshot = () => ui.evaluate(() => window.recoveryState);
const errors = () => ui.evaluate(() => window.recoveryErrors);
const ready = path => waitFor(async () => (await snapshot()).tabs.find(t =>
  t.url === base + path && t.title === 'Test ' + path && !t.loading), 'loaded ' + path);
async function crashRenderer(page) {
  const session = await page.context().newCDPSession(page);
  const crashed = page.waitForEvent('crash', { timeout: 18000 });
  void session.send('Page.crash').catch(() => {});
  await crashed;
}

// Queue layout requests across a controller's lifetime boundary, as during
// live resizing. The host must stop using the HWND as soon as Wry closes it.
async function whileResizingPeek(id, action) {
  await ui.evaluate(id => {
    let tick = 0;
    window.resizeTimer = setInterval(() => {
      const rect = { x: 235, y: 120, width: 510 + tick++ % 37, height: 360 };
      window.ipc.postMessage(JSON.stringify({ type: 'peekLayout', id, rect }));
    }, 9);
  }, id);
  try {
    await delay(60);
    await action();
  } finally {
    await ui.evaluate(() => clearInterval(window.resizeTimer));
  }
}

// Do not select a process by name alone. The browsing process must be a
// direct child of this host and own this test's unique WebView2 directory.
function exitTestBrowser() {
  assert.ok(child.pid && child.exitCode === null);
  execFileSync('powershell.exe', ['-NoProfile', '-Command', [
    "$ErrorActionPreference = 'Stop'",
    '$directory = Join-Path $env:ROVE_RECOVERY_TEST_DIR WebView2',
    '$processes = @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $env:ROVE_RECOVERY_TEST_PID AND Name = \'msedgewebview2.exe\'" |',
    "  Where-Object { $_.CommandLine.Contains($directory) -and !$_.CommandLine.Contains('--type=') })",
    "if ($processes.Count -ne 1) { throw 'Expected exactly one isolated WebView2 browser' }",
    'Stop-Process -Id $processes[0].ProcessId -Force',
  ].join('\n')], {
    windowsHide: true,
    env: { ...process.env, ROVE_RECOVERY_TEST_PID: String(child.pid), ROVE_RECOVERY_TEST_DIR: profile },
  });
}

try {
  uiBrowser = await connect(port);
  ui = await find(uiBrowser, 'https://era.ui/index.html');
  await ui.waitForSelector('.sidebar');
  assert.equal(await ui.evaluate(() => window.__ERA_INITIAL_STATE__.activeTab), state.activeTab, 'isolated test host');
  await ui.evaluate(() => {
    window.recoveryState = window.__ERA_INITIAL_STATE__;
    window.recoveryErrors = [];
    const receive = window.__ERA_RECEIVE__;
    window.__ERA_RECEIVE__ = e => {
      if (e.type === 'state') window.recoveryState = e.state;
      if (e.type === 'peek') {
        window.recoveryPeek = e.peek;
        window.recoveryPeekPhase = e.phase;
      }
      if (e.type === 'tabPreviewUnavailable') window.unavailablePreview = e.id;
      if (e.type === 'downloads') window.recoveryDownloads = e.items;
      if (e.type === 'quitConfirmation') window.quitPrompt = e.visible;
      if (e.type === 'error') window.recoveryErrors.push(e.message);
      receive(e);
    };
  });
  await send({ type: 'navigate', url: base + '/keep' });
  pageBrowser = await connect(port + 1);
  const kept = await find(pageBrowser, base + '/keep');
  const source = await ready('/keep');
  await kept.locator('input').fill('must survive');
  await send({ type: 'new', url: base + '/self-close' });
  const close = await ready('/self-close');
  await (await find(pageBrowser, close.url)).evaluate(() => window.close()).catch(() => {});
  await waitFor(async () => {
    const s = await snapshot();
    return s.activeTab === source.id && !s.tabs.some(t => t.id === close.id);
  }, 'closed tab removed');
  await send({ type: 'new', url: base + '/background' });
  const background = await ready('/background');
  const hidden = await find(pageBrowser, background.url);
  await send({ type: 'activate', id: source.id });
  await send({ type: 'peekOpen', url: base + '/peek' });
  const peek = await find(pageBrowser, base + '/peek');
  await peek.locator('h1').waitFor();
  await hidden.evaluate(() => window.close()).catch(() => {});
  await waitFor(async () => !(await snapshot()).tabs.some(t => t.id === background.id), 'background close');
  assert.equal(await ui.evaluate(() => window.recoveryPeek?.url), base + '/peek');
  const peekId = await waitFor(() => ui.evaluate(() =>
    window.recoveryPeekPhase === 'open' && window.recoveryPeek.id), 'Peek ready');
  await whileResizingPeek(peekId, () => peek.evaluate(() => window.close()).catch(() => {}));
  await waitFor(() => ui.evaluate(() => window.recoveryPeek === null), 'Peek closed');
  assert.equal(await kept.locator('input').inputValue(), 'must survive');
  assert.equal((await snapshot()).activeTab, source.id);
  checks.push('window.close removes only the originating tab or Peek');

  await send({ type: 'favoriteSave', title: 'Preview', url: base + '/preview' });
  const saved = await waitFor(async () => (await snapshot()).favorites.find(f => f.url === base + '/preview'), 'saved link');
  await send({ type: 'tabPreview', id: saved.id, ticket: 1, rect: { x: 220, y: 100, width: 256, height: 180 } });
  const preview = await find(pageBrowser, saved.url);
  await preview.evaluate(() => window.close()).catch(() => {});
  await waitFor(() => ui.evaluate(id => window.unavailablePreview === id, saved.id), 'preview released');
  await send({ type: 'tabPreview', id: null, rect: null, ticket: 2 });
  assert.ok((await snapshot()).favorites.some(f => f.id === saved.id));
  assert.equal((await snapshot()).activeTab, source.id);
  checks.push('a self-closing temporary preview leaves the saved link and active page intact');

  await send({ type: 'new', url: base + '/before' });
  await ready('/before');
  await send({ type: 'navigate', url: base + '/redirect' });
  const left = await ready('/left');
  const page = await find(pageBrowser, left.url);
  await crashRenderer(page);
  await waitFor(() => count('/left') === 2, 'automatic renderer reload');
  await ready('/left');
  await send({ type: 'back' });
  await ready('/before');
  await send({ type: 'forward' });
  await ready('/left');
  assert.equal(await kept.locator('input').inputValue(), 'must survive');
  checks.push('a renderer crash preserves navigation history and unrelated documents');

  await send({ type: 'new', url: base + '/form' });
  const form = await find(pageBrowser, base + '/form');
  await form.locator('h1').waitFor();
  await form.evaluate(() => {
    const form = document.createElement('form');
    form.method = 'post';
    form.action = '/submitted';
    document.body.appendChild(form);
    form.submit();
  });
  await ready('/submitted');
  await crashRenderer(form);
  await waitFor(() => count('/submitted') >= 2, 'restore after a form submission');
  assert.deepEqual(requests.filter(r => r.path === '/submitted').map(r => r.method), ['POST', 'GET']);
  await send({ type: 'close' });
  await waitFor(async () => (await snapshot()).activeTab === left.id, 'return to left pane');
  checks.push('renderer recovery never resubmits a POST');

  await send({ type: 'new', url: base + '/right' });
  const right = await ready('/right');
  await send({ type: 'split', id: left.id, other: right.id });
  await ui.locator('.split-divider').waitFor();
  const rightPage = await find(pageBrowser, right.url);
  const downloadSession = await rightPage.context().newCDPSession(rightPage);
  await downloadSession.send('Browser.setDownloadBehavior', { behavior: 'default' });
  await rightPage.locator('a').click();
  const download = () => ui.evaluate(() => window.recoveryDownloads?.find(item => item.filename === 'slow.txt'));
  await waitFor(async () => (await download())?.state === 'inProgress', 'partial download');
  await send({ type: 'peekOpen', url: base + '/floating' });
  const floating = await waitFor(() => ui.evaluate(() =>
    window.recoveryPeekPhase === 'open' && !window.recoveryPeek.loading && window.recoveryPeek), 'open Peek');
  assert.equal(floating.url, base + '/floating');
  const before = count('/left');
  await whileResizingPeek(floating.id, exitTestBrowser);
  await waitFor(() => count('/left') > before && count('/right') > 1, 'both visible panes restored');
  pageBrowser = await connect(port + 1);
  for (const tab of [left, right, floating]) {
    const restored = await find(pageBrowser, tab.url);
    await restored.locator('h1').waitFor();
    await restored.waitForFunction(() => document.visibilityState === 'visible');
    if (tab === floating) {
      assert.equal(await ui.evaluate(() => window.recoveryPeek?.id), floating.id);
    } else {
      assert.ok((await snapshot()).tabs.some(t => t.id === tab.id && t.url === tab.url));
    }
  }
  assert.equal(count('/keep'), 1, 'no background reload');
  assert.equal(count('/left'), before + 1, 'one restart per failed process');
  assert.equal(count('/right'), 2);
  assert.equal(count('/floating'), 2);
  assert.ok(requests.every(req => req.language?.startsWith('ja')), 'startup language preserved');
  checks.push('browser exit restores the visible split once with the original profile options');
  await send({ type: 'peekClose' });
  await waitFor(() => ui.evaluate(() => window.recoveryPeek === null), 'restored Peek closed');
  await ui.locator('.split-divider').waitFor();
  checks.push('live Peek resizing across browser exit preserves the split and allows dismissal');
  await waitFor(async () => (await download())?.state === 'failed', 'download interruption');
  checks.push('an interrupted download leaves the active queue after browser exit');

  await send({ type: 'theme' });
  await send({ type: 'activate', id: source.id });
  await waitFor(() => count('/keep') === 2, 'lazy background restore');
  await (await find(pageBrowser, source.url)).locator('h1').waitFor();
  await ready('/keep');
  await send({ type: 'reload' });
  await waitFor(() => count('/keep') === 3, 'manual reload');
  await send({ type: 'new', url: base + '/after' });
  await ready('/after');
  assert.deepEqual(await errors(), []);
  checks.push('background tabs restore on demand, theme changes, reload and new tabs work');

  exitTestBrowser();
  await waitFor(async () => (await errors()).length > 0, 'bounded recovery message');
  assert.deepEqual(await errors(), ['网页进程意外退出，请重新加载。']);
  assert.equal(count('/after'), 1);
  await send({ type: 'reload' });
  await waitFor(() => count('/after') === 2, 'explicit reload after repeated failure');
  pageBrowser = await connect(port + 1);
  await (await find(pageBrowser, base + '/after')).locator('h1').waitFor();
  await ready('/after');
  assert.equal((await errors()).length, 1);
  checks.push('repeated browser failures stop automatic retries and allow manual reload');

  await send({ type: 'window', action: 'close' });
  await waitFor(() => ui.evaluate(() => window.quitPrompt), 'quit prompt');
  await crashRenderer(await find(pageBrowser, base + '/after'));
  assert.equal(count('/after'), 2, 'no automatic navigation behind the quit prompt');
  await send({ type: 'quitResponse', confirm: false });
  await waitFor(() => count('/after') === 3, 'new renderer recovered');
  // Playwright marks the old target as crashed even after WebView2 recovers.
  await pageBrowser.close();
  pageBrowser = await connect(port + 1);
  await (await find(pageBrowser, base + '/after')).locator('h1').waitFor();
  checks.push('canceling the quit prompt resumes pending renderer recovery');
  await send({ type: 'navigate', url: base + '/loading' });
  await waitFor(async () => (await snapshot()).tabs.some(t =>
    t.url === base + '/loading' && t.title === 'Still loading' && t.loading), 'unfinished navigation');
  const loading = await find(pageBrowser, base + '/loading');
  await loading.locator('h1').waitFor();
  await crashRenderer(loading);
  await waitFor(async () => (await errors()).length >= 2, 'bounded renderer retries');
  assert.deepEqual(await errors(), Array(2).fill('网页进程意外退出，请重新加载。'));
  assert.equal(count('/loading'), 1);
  await waitFor(async () => (await snapshot()).tabs.some(t =>
    t.url === base + '/loading' && !t.loading), 'spinner stopped');
  await send({ type: 'reload' });
  await ready('/loading');
  assert.equal(count('/loading'), 2);
  checks.push('repeated renderer exits stop the loading indicator and still allow reload');
  const result = { passed: true, checks };
  await writeFile(join(output, 'result.json'), JSON.stringify(result, null, 2));
  console.log(JSON.stringify(result, null, 2));
} catch (error) {
  const current = ui && await snapshot().catch(() => null);
  console.error({
    checks, requests: requests.map(r => r.method + ' ' + r.path),
    active: current?.tabs.find(t => t.id === current.activeTab)?.title,
    errors: ui && await errors().catch(() => []),
  });
  throw error;
} finally {
  if (child.exitCode === null) child.kill();
  await pageBrowser?.close().catch(() => {});
  await uiBrowser?.close().catch(() => {});
  server.closeAllConnections();
  server.close();
  await rm(profile, { recursive: true, force: true, maxRetries: 12, retryDelay: 100 });
}
