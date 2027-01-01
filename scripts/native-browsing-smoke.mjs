// Exercise normal link navigation, SPA updates and tab changes in real WebView2.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { mkdtemp, mkdir, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { chromium } from '@playwright/test';
import { createLegacyNativeProfile } from './native-profile-fixture.mjs';

const profile = await mkdtemp(join(tmpdir(), 'rove-browsing-'));
createLegacyNativeProfile(profile);
const db = new DatabaseSync(join(profile, 'era.sqlite'));
const state = JSON.parse(db.prepare('SELECT json FROM session WHERE id=1').get().json);
state.favorites = [];
state.tabs = state.tabs.filter(tab => tab.id === 'start');
state.settings = { ...state.settings, askBeforeQuit: false, searchSuggestions: false };
db.prepare('UPDATE session SET json=? WHERE id=1').run(JSON.stringify(state));
db.close();
const output = resolve(process.env.ERA_SMOKE_OUTPUT || 'test-results/native-browsing');
await mkdir(output, { recursive: true });
const port = Number(process.env.ERA_SMOKE_PORT || 19984);
const rounds = Number(process.env.ERA_BROWSING_ROUNDS || 100);
const checks = [];
const samples = [];
const server = createServer((req, res) => {
  if (req.url === '/favicon.ico') { res.writeHead(204); res.end(); return; }
  if (req.url === '/popup-child') {
    res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' });
    res.end('<!doctype html><title>Popup child</title><button id="close" onclick="window.close()">Close popup</button><script>addEventListener("message", e => { if(e.origin === location.origin && e.source === opener && e.data === "rove-popup-close") window.close(); }); opener?.postMessage("rove-popup-ready", location.origin);</script>');
    return;
  }
  const index = Number(new URL(req.url, 'http://localhost').pathname.split('/').pop()) || 0;
  res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' });
  res.end(`<!doctype html><title>Browsing fixture ${index}</title>
    <style>body{background:#164e63;color:white;font:24px system-ui;padding:32px}a{color:white}</style>
    <h1>Browsing fixture ${index}</h1><a id="next" href="/page/${index + 1}">Next article</a>
    <button id="route">Change route</button><button id="popup">Open popup</button>
    <p><span id="url-text">http://${req.headers.host}/selected?q=1#part</span></p><div style="height:1800px"></div>
    <script>window.documentId=${index};window.marker=crypto.randomUUID();
    if(location.pathname === '/page/0'){
      window.unwantedPopup = window.open('/popup-child', '_blank');
    }
    window.popupConfirmed = false;
    addEventListener('message', event => {
      if(event.origin === location.origin && event.source === window.popupHandle &&
         event.data === 'rove-popup-ready') window.popupConfirmed = true;
    });
    document.querySelector('#popup').onclick=()=>{
      window.popupHandle = window.open('', '_blank', 'popup,width=500,height=500');
      setTimeout(() => { if (window.popupHandle) window.popupHandle.location.href = '/popup-child'; }, 100);
    };
    document.querySelector('#route').onclick=()=>{
      history.pushState({},'', '/route/'+(++window.documentId));
      document.title='Route fixture '+window.documentId;
    };</script>`);
});
await new Promise(done => server.listen(0, '127.0.0.1', done));
const base = `http://127.0.0.1:${server.address().port}`;
let child, uiBrowser, pageBrowser, ui;
async function bounded(promise, label, timeout = 5000) {
  let timer;
  try {
    return await Promise.race([promise, new Promise((_, reject) => {
      timer = setTimeout(() => reject(Error(`Timed out: ${label}`)), timeout);
    })]);
  } finally { clearTimeout(timer); }
}
async function waitFor(fn, label) {
  const end = Date.now() + 15000;
  do {
    try { const value = await bounded(Promise.resolve().then(fn), label, 1000); if (value) return value; } catch {}
    await new Promise(done => setTimeout(done, 40));
  } while (Date.now() < end);
  throw Error(`Timed out: ${label}`);
}
try {
  child = spawn(resolve(process.env.ERA_SMOKE_EXE || 'native/target/debug/rove.exe'), [], {
    env: { ...process.env, ERA_DATA_DIR: profile, ERA_DEBUG_PORT: String(port) }, windowsHide: true, stdio: 'pipe',
  });
  child.stderr.on('data', data => process.stderr.write(data));
  child.on('error', error => console.error(error));
  uiBrowser = await waitFor(() => chromium.connectOverCDP(`http://127.0.0.1:${port}`), 'shell debugger');
  ui = await waitFor(() => uiBrowser.contexts().flatMap(c => c.pages()).find(p => p.url() === 'https://era.ui/index.html'), 'shell');
  ui.setDefaultTimeout(5000);
  await ui.waitForSelector('.sidebar');
  const send = command => bounded(ui.evaluate(command => window.ipc.postMessage(JSON.stringify(command)), command), 'send command');
  await ui.evaluate(() => {
    window.__browsingState = window.__ERA_INITIAL_STATE__;
    window.__browsingHistory = 0;
    const receive = window.__ERA_RECEIVE__;
    window.__ERA_RECEIVE__ = event => {
      if (event.type === 'state') window.__browsingState = event.state;
      if (event.type === 'history') window.__browsingHistory++;
      receive(event);
    };
  });
  const heartbeat = async () => {
    const before = await ui.evaluate(() => window.__browsingHistory);
    const started = performance.now();
    await send({ type: 'history', query: 'fixture' });
    await ui.waitForFunction(before => window.__browsingHistory > before, before, { timeout: 1500 });
    samples.push(Math.round(performance.now() - started));
  };
  await send({ type: 'navigate', url: base + '/page/0' });
  pageBrowser = await waitFor(() => chromium.connectOverCDP(`http://127.0.0.1:${port + 1}`), 'page debugger');
  const web = await waitFor(() => pageBrowser.contexts().flatMap(c => c.pages()).find(p => p.url() === base + '/page/0'), 'fixture');
  web.setDefaultTimeout(5000);
  await web.waitForSelector('#next');
  await web.emulateMedia({ reducedMotion: 'no-preference' });
  const waitForScrollStyle = behavior => web.waitForFunction(
    expected => getComputedStyle(document.documentElement).scrollBehavior === expected, behavior,
    { timeout: 5000 },
  );
  await waitForScrollStyle('smooth');
  const positions = await web.evaluate(async () => {
    const samples = [];
    scrollTo(0, 600);
    for (let frame = 0; frame < 120 && scrollY < 600; frame++) {
      await new Promise(requestAnimationFrame);
      samples.push(scrollY);
    }
    scrollTo({ top: 0, behavior: 'instant' });
    return samples;
  });
  assert(positions.some(y => y > 0 && y < 600) && positions.at(-1) === 600);
  await web.emulateMedia({ reducedMotion: 'reduce' });
  await waitForScrollStyle('auto');
  await web.emulateMedia({ reducedMotion: 'no-preference' });
  await web.evaluate(() => document.documentElement.style.scrollBehavior = 'auto');
  await waitForScrollStyle('auto');
  checks.push('viewport scrolls animate and respect reduced motion and site overrides');
  for (let index = 1; index <= rounds; index++) {
    await web.locator('#next').click();
    await web.waitForFunction(index => window.documentId === index, index, { timeout: 5000 });
    await heartbeat();
    if (index % 20 === 0) console.log(`Navigated ${index}/${rounds} articles`);
  }
  await waitForScrollStyle('smooth');
  checks.push(`${rounds} ordinary link navigations keep the host responsive`);
  for (let index = 1; index <= 30; index++) {
    await web.locator('#route').click();
    await ui.waitForFunction(url => window.__browsingState.tabs.some(tab => tab.url === url), base + '/route/' + (rounds + index));
    await heartbeat();
  }
  checks.push('30 SPA route/title changes keep the host responsive');
  const marker = await web.evaluate(() => window.marker);
  const first = await ui.evaluate(() => window.__browsingState.activeTab);
  // Billing and sign-in flows can open an empty window in the click handler,
  // then navigate it when an asynchronous request returns.
  await web.locator('#popup').click();
  await ui.waitForFunction(url => window.__browsingState.tabs.some(tab => tab.url === url), base + '/popup-child');
  await web.waitForFunction(() => window.popupConfirmed);
  const popupState = await ui.evaluate(() => window.__browsingState);
  assert.notEqual(popupState.activeTab, first);
  assert.equal(popupState.tabs.find(tab => tab.id === popupState.activeTab)?.url, base + '/popup-child');
  await web.evaluate(() => window.popupHandle.postMessage('rove-popup-close', location.origin));
  await ui.waitForFunction(id => window.__browsingState.activeTab === id &&
    !window.__browsingState.tabs.some(tab => tab.url.endsWith('/popup-child')), first);
  assert.equal(await web.evaluate(() => !window.unwantedPopup || window.unwantedPopup.closed), true);
  checks.push('a clicked blank popup keeps its opener, navigates asynchronously and can close itself; unsolicited popups are blocked');

  for (let index = 0; index < 20; index++) {
    await send({ type: 'new', url: base + '/tab/' + index });
    await ui.waitForFunction(url => window.__browsingState.tabs.some(tab => tab.url === url && !tab.loading), base + '/tab/' + index);
    await heartbeat();
    await send({ type: 'close' });
    await ui.waitForFunction(id => window.__browsingState.activeTab === id, first);
  }
  assert.equal(await web.evaluate(() => window.marker), marker);
  checks.push('20 tab open/close cycles preserve the original page');
  const popup = await waitFor(() => ui.context().pages().find(page => page.url().endsWith('?popup')), 'menu renderer');
  popup.setDefaultTimeout(5000);
  const menu = popup.locator('.page-context-menu');
  const go = menu.getByRole('menuitem', { name: '转到这个页面', exact: true });
  const open = menu.getByRole('menuitem', { name: '在新的页面中打开这个链接', exact: true });
  await web.locator('h1').click({ button: 'right' });
  await menu.waitFor();
  assert.equal(await go.count() + await open.count(), 0);
  await menu.press('Escape');
  await menu.waitFor({ state: 'hidden' });
  await web.locator('#next').click({ button: 'right' });
  await go.waitFor();
  await open.click();
  await ui.waitForFunction(({ first, url }) => {
    const { activeTab, tabs } = window.__browsingState;
    return activeTab !== first && tabs.some(tab => tab.id === activeTab && tab.url === url);
  }, { first, url: base + '/page/' + (rounds + 1) });
  await send({ type: 'close' });
  await ui.waitForFunction(id => window.__browsingState.activeTab === id, first);
  assert.equal(await web.evaluate(() => window.marker), marker);
  await web.locator('#url-text').selectText();
  await web.locator('#url-text').click({ button: 'right' });
  await open.waitFor();
  await go.click();
  await web.waitForURL(base + '/selected?q=1#part');
  assert.equal(await ui.evaluate(() => window.__browsingState.activeTab), first);
  checks.push('link actions open a link in a new tab or a selected URL in place and stay hidden on ordinary text');
  const exited = once(child, 'exit');
  await send({ type: 'window', action: 'close' });
  await bounded(exited, 'graceful shutdown');
  const saved = new DatabaseSync(join(profile, 'era.sqlite'), { readOnly: true });
  assert.equal(JSON.parse(saved.prepare('SELECT json FROM session WHERE id=1').get().json).activeTab, first);
  assert(saved.prepare('SELECT count(*) AS count FROM history').get().count >= rounds);
  saved.close();
  checks.push('history and the final active tab are saved on shutdown');
  const result = { passed: true, profile, checks, maxHostResponseMs: Math.max(...samples) };
  await writeFile(join(output, 'result.json'), JSON.stringify(result, null, 2));
  console.log(JSON.stringify(result, null, 2));
} catch (error) {
  await writeFile(join(output, 'failure.json'), JSON.stringify({ profile, pid: child?.pid, checks, error: String(error) }, null, 2));
  throw error;
} finally {
  if (child?.exitCode === null) child.kill();
  await pageBrowser?.close().catch(() => {});
  await uiBrowser?.close().catch(() => {});
  server.closeAllConnections();
  server.close();
}
