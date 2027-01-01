import { createLegacyNativeProfile } from './native-profile-fixture.mjs';
import { chromium } from '@playwright/test';
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { mkdtemp, mkdir, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import assert from 'node:assert/strict';

let recovered = false;
let peekRecovered = false;
let recoveredHttp = false;
const emptyErrors = new Map([['/empty-404', 404], ['/empty-500', 500]]);
const timeout = 1600;
const requests = new Map();
const count = path => requests.get(path)?.length || 0;
const server = createServer((req, res) => {
  if (!requests.has(req.url)) requests.set(req.url, []);
  requests.get(req.url).push(req.method);
  if (req.url.startsWith('/failure') && !(req.url === '/failure-peek' ? peekRecovered : recovered)) { req.socket.destroy(); return; }
  if (['/slow', '/post'].includes(req.url)) return;
  if (req.url.startsWith('/stall-') && count(req.url) === 1) return;
  if (req.url === '/unresponsive' && count(req.url) < 3) return;
  if (req.url === '/stream') {
    res.writeHead(200, { 'Content-Type': 'text/html' });
    res.write('<!doctype html><title>Stream</title><h1>Partial page</h1><input>');
    return;
  }
  const emptyStatus = emptyErrors.get(req.url);
  if (emptyStatus && !recoveredHttp) {
    res.writeHead(emptyStatus, { 'Content-Length': 0, 'Cache-Control': 'no-store' });
    res.end();
    return;
  }
  res.writeHead(req.url === '/missing' ? 404 : 200, { 'Content-Type': 'text/html; charset=utf-8' });
  res.end(`<!doctype html><title>Fixture ${req.url}</title><h1>Fixture ${req.url}</h1>`);
});
await new Promise(done => server.listen(0, '127.0.0.1', done));
const base = `http://127.0.0.1:${server.address().port}`;
const profile = await mkdtemp(join(tmpdir(), 'rove-error-page-'));
createLegacyNativeProfile(profile);
const output = resolve(process.env.ERA_SMOKE_OUTPUT || 'test-results/native-error-page');
const port = Number(process.env.ERA_SMOKE_PORT || 19906);
await mkdir(output, { recursive: true });
const checks = [];
let child, uiBrowser, pageBrowser, ui, web;
async function waitFor(fn, label) {
  for (let i = 0; i < 200; i++) {
    try { const value = await fn(); if (value) return value; } catch {}
    await new Promise(done => setTimeout(done, 100));
  }
  throw Error('Timed out: ' + label);
}
async function send(command) {
  await ui.evaluate(command => window.ipc.postMessage(JSON.stringify(command)), command);
}
async function errorAt(url, page = web) {
  const session = await page.context().newCDPSession(page);
  await waitFor(async () => {
    const history = await session.send('Page.getNavigationHistory');
    return history.entries[history.currentIndex].url === url &&
      await page.evaluate(() => !!document.getElementById('retry'));
  }, 'custom error page at ' + url);
  await session.detach();
  assert.equal(await page.title(), '无法加载页面');
  assert.equal(await page.locator('#address').textContent(), new URL(url).hostname);
  assert.ok(!(await page.locator('main').textContent()).includes(new URL(url).pathname));
  assert.equal(await page.getByRole('button').count(), 1);
  assert.equal(await page.locator('main > svg[aria-hidden="true"]').count(), 1);
  assert.equal(await page.locator('img, canvas, iframe').count(), 0, 'no external artwork');
}
try {
  child = spawn(resolve(process.env.ERA_SMOKE_EXE || 'native/target/debug/rove.exe'), [], {
    env: { ...process.env, ERA_DATA_DIR: profile, ERA_DEBUG_PORT: String(port), ERA_NAVIGATION_TIMEOUT_MS: String(timeout) }, windowsHide: true, stdio: 'pipe',
  });
  child.stderr.on('data', chunk => process.stderr.write(chunk));
  uiBrowser = await waitFor(() => chromium.connectOverCDP(`http://127.0.0.1:${port}`), 'UI debugger');
  ui = await waitFor(() => uiBrowser.contexts().flatMap(context => context.pages()).find(page => page.url() === 'https://era.ui/index.html'), 'UI page');
  await ui.waitForSelector('.sidebar');
  await send({ type: 'settingsUpdate', settings: { ...await ui.evaluate(() => window.__ERA_INITIAL_STATE__.settings), askBeforeQuit: false } });
  await ui.evaluate(() => {
    window.__lastState = window.__ERA_INITIAL_STATE__;
    window.slowMessages = [];
    const receive = window.__ERA_RECEIVE__;
    window.__ERA_RECEIVE__ = event => {
      if (event.state) window.__lastState = event.state;
      if (event.type === 'toast' && event.message.includes('网站响应时间过长')) window.slowMessages.push(event.message);
      receive?.(event);
    };
  });
  await send({ type: 'navigate', url: base + '/first' });
  pageBrowser = await waitFor(() => chromium.connectOverCDP(`http://127.0.0.1:${port + 1}`), 'page debugger');
  web = await waitFor(() => pageBrowser.contexts().flatMap(context => context.pages()).find(page => page.url() === base + '/first'), 'fixture page');
  await web.getByRole('heading', { name: 'Fixture /first' }).waitFor();

  const failed = base + '/failure?value=%3Cscript%3E%22%26';
  await send({ type: 'navigate', url: failed });
  await errorAt(failed);
  assert.match(await web.locator('#code').textContent(), /^ERR_/);
  assert.equal(await web.locator('#description').textContent(), '暂时无法加载，请稍后重试。');
  await waitFor(() => ui.evaluate(url => {
    const tab = window.__lastState.tabs.find(tab => tab.id === window.__lastState.activeTab);
    return tab.url === url && !tab.loading;
  }, failed), 'host URL and loading state');
  checks.push('连接失败时仅展示域名和错误信息，完整地址与加载状态正确');
  await web.screenshot({ path: join(output, 'error-light.png') });
  await web.locator('main').screenshot({ path: join(output, 'error-layout.png'), scale: 'css' });

  await send({ type: 'back' });
  await web.getByRole('heading', { name: 'Fixture /first' }).waitFor();
  await send({ type: 'forward' });
  await errorAt(failed);
  checks.push('前进和后退保留原生导航历史');

  await send({ type: 'theme' });
  await waitFor(() => web.evaluate(() => getComputedStyle(document.documentElement).backgroundColor === 'rgb(30, 30, 32)'), 'dark background');
  assert.equal(await web.evaluate(() => getComputedStyle(document.documentElement).color), 'rgb(242, 243, 246)');
  await web.screenshot({ path: join(output, 'error-dark.png') });
  await send({ type: 'theme' });
  await waitFor(() => web.evaluate(() => getComputedStyle(document.documentElement).backgroundColor === 'rgb(255, 255, 255)'), 'light background');
  checks.push('错误页实时跟随明暗主题');

  await web.evaluate(() => document.body.dataset.beforeReload = 'true');
  await send({ type: 'reload' });
  await waitFor(() => web.evaluate(() => !document.body.dataset.beforeReload), 'fresh error document after reload');
  await errorAt(failed);
  recovered = true;
  await web.getByRole('button', { name: '重新加载', exact: true }).click();
  await web.getByRole('heading', { name: 'Fixture /failure?value=%3Cscript%3E%22%26' }).waitFor();
  assert.equal(web.url(), failed);
  checks.push('工具栏重载和页面重试均访问原网址，恢复后正常显示网站');

  await send({ type: 'navigate', url: base + '/missing' });
  await web.getByRole('heading', { name: 'Fixture /missing' }).waitFor();
  assert.equal(await web.locator('#retry').count(), 0);
  checks.push('保留网站自身的 HTTP 404 页面');

  for (const [path, status] of emptyErrors) {
    const url = base + path;
    await send({ type: 'navigate', url });
    await errorAt(url);
    assert.equal(await web.locator('#code').textContent(), `HTTP ${status}`);
  }
  await send({ type: 'back' });
  await errorAt(base + '/empty-404');
  assert.equal(await web.locator('#code').textContent(), 'HTTP 404');
  const settings = await ui.evaluate(() => window.__lastState.settings);
  await send({ type: 'settingsUpdate', settings: { ...settings, language: 'en' } });
  await web.getByRole('heading', { name: 'This page could not be opened', exact: true }).waitFor();
  assert.equal(await web.locator('html').getAttribute('lang'), 'en');
  assert.equal(await web.locator('#description').textContent(), 'could not find this page. Check the address and try again.');
  await web.getByRole('button', { name: 'Reload', exact: true }).waitFor();
  await send({ type: 'navigate', url: base + '/empty-500' });
  await waitFor(() => web.locator('#code').textContent().then(code => code === 'HTTP 500'), 'English HTTP 500');
  assert.equal(await web.title(), 'This page could not be opened');
  assert.equal(await web.locator('#description').textContent(), 'could not process the request. Try again later.');
  await send({ type: 'back' });
  await waitFor(() => web.locator('#code').textContent().then(code => code === 'HTTP 404'), 'English HTTP 404');
  await send({ type: 'settingsUpdate', settings });
  await web.getByRole('heading', { name: '无法加载页面', exact: true }).waitFor();
  checks.push('英文设置即时更新当前错误页，也应用于后续导航');
  recoveredHttp = true;
  await web.getByRole('button', { name: '重新加载', exact: true }).click();
  await web.getByRole('heading', { name: 'Fixture /empty-404' }).waitFor();
  checks.push('空 HTTP 404 和 500 响应显示自定义错误页和状态码，后退和重试可用');

  await send({ type: 'navigate', url: base + '/slow' });
  await waitFor(() => requests.has('/slow'), 'pending request');
  await send({ type: 'navigate', url: base + '/second' });
  await web.getByRole('heading', { name: 'Fixture /second' }).waitFor();
  assert.equal(await web.locator('#retry').count(), 0);
  checks.push('被后续导航取消的请求不会覆盖新网页');

  const loaded = path => waitFor(() => ui.evaluate(url => {
    const tab = window.__lastState.tabs.find(t => t.id === window.__lastState.activeTab);
    return tab.url === url && !tab.loading && tab.title === 'Fixture ' + new URL(url).pathname;
  }, base + path), 'finished ' + path);
  await send({ type: 'navigate', url: base + '/stall-manual#section' });
  await waitFor(() => count('/stall-manual') === 1, 'stalled page');
  await send({ type: 'reload' });
  await loaded('/stall-manual#section');
  assert.equal(count('/second'), 1, 'reload must not request the old document');
  assert.equal(web.url(), base + '/stall-manual#section');
  checks.push('首个响应到达前刷新会重试目标网址并保留锚点');

  await send({ type: 'navigate', url: base + '/stall-auto' });
  await loaded('/stall-auto');
  assert.equal(count('/stall-auto'), 2);
  assert.equal(count('/slow'), 1);
  checks.push('首个请求无响应时自动恢复，旧请求不会抢回焦点');

  await send({ type: 'navigate', url: base + '/stall-auto#anchor' });
  await web.waitForURL(base + '/stall-auto#anchor');
  await web.evaluate(() => { window.sameDocument = true; });
  await ui.waitForTimeout(2 * timeout + 300);
  assert.equal(await web.evaluate(() => window.sameDocument), true);
  assert.equal(await ui.evaluate(() => window.slowMessages.length), 0);
  checks.push('同一网页内的锚点跳转不会触发超时重试或提示');

  await send({ type: 'navigate', url: base + '/unresponsive' });
  await waitFor(() => ui.evaluate(() => window.slowMessages.length === 1), 'slow page hint');
  await ui.waitForTimeout(timeout + 300);
  assert.equal(count('/unresponsive'), 2, 'only one automatic retry');
  await send({ type: 'reload' });
  await loaded('/unresponsive');
  checks.push('持续无响应只自动重试一次，提示后仍可手动刷新');

  await send({ type: 'navigate', url: base + '/stream' });
  await web.locator('input').fill('keep');
  await ui.waitForTimeout(timeout + 300);
  assert.equal(count('/stream'), 1);
  assert.equal(await web.locator('input').inputValue(), 'keep');
  await web.evaluate(() => {
    const form = document.createElement('form');
    form.method = 'POST';
    form.action = '/post';
    document.body.append(form);
    form.submit();
  });
  await waitFor(() => count('/post') === 1, 'pending POST');
  await ui.waitForTimeout(timeout + 300);
  assert.deepEqual(requests.get('/post'), ['POST']);
  checks.push('已显示正文的慢网页保留输入，未完成的 POST 不会被重发');

  await send({ type: 'navigate', url: base + '/stall-hidden' });
  await waitFor(() => count('/stall-hidden') === 1, 'stalled background page');
  await send({ type: 'new', url: base + '/stall-new' });
  await waitFor(() => count('/stall-new') === 1, 'stalled new tab');
  await send({ type: 'reload' });
  await loaded('/stall-new');
  await ui.waitForTimeout(timeout + 300);
  assert.equal(count('/stall-hidden'), 1, 'no hidden retries');
  await send({ type: 'close' });
  await loaded('/stall-hidden');
  assert.equal(count('/stall-hidden'), 2);
  checks.push('新标签刷新不会退回空白页，后台标签回到前台才自动恢复');

  recovered = false;
  const previous = web;
  const initialFailure = base + '/failure-initial';
  await send({ type: 'new', url: initialFailure });
  web = await waitFor(() => pageBrowser.contexts().flatMap(context => context.pages()).find(page => page !== previous), 'new tab renderer');
  await errorAt(initialFailure);
  checks.push('新标签首次加载失败也显示自定义错误页');

  const peekFailure = base + '/failure-peek';
  await send({ type: 'peekOpen', url: peekFailure });
  const peek = await waitFor(() => pageBrowser.contexts().flatMap(context => context.pages()).find(page => page !== previous && page !== web), 'Peek renderer');
  await errorAt(peekFailure, peek);
  peekRecovered = true;
  await peek.getByRole('button', { name: '重新加载', exact: true }).click();
  await peek.getByRole('heading', { name: 'Fixture /failure-peek' }).waitFor();
  await errorAt(initialFailure, web);
  checks.push('Peek 首次加载失败使用同一错误页，重试不影响来源标签');

  console.log(JSON.stringify({ passed: true, profile, checks }, null, 2));
  await writeFile(join(output, 'result.json'), JSON.stringify({ passed: true, profile, checks }, null, 2));
} catch (error) {
  await web?.screenshot({ path: join(output, 'failure-web.png'), timeout: 2000 }).catch(() => {});
  const details = { url: web?.url(), requests: Object.fromEntries(requests) };
  console.error(JSON.stringify({ error: String(error), details, checks }, null, 2));
  throw error;
} finally {
  await pageBrowser?.close();
  await uiBrowser?.close();
  child?.kill();
  server.closeAllConnections();
  server.close();
}
