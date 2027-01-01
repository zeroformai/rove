import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, realpath, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { DatabaseSync } from "node:sqlite";
import { setTimeout as delay } from "node:timers/promises";
import { chromium, expect } from "@playwright/test";
import { createLegacyNativeProfile } from "./native-profile-fixture.mjs";

const temp = await realpath(tmpdir());
const profile = await mkdtemp(join(temp, "rove-codex-mcp-"));
createLegacyNativeProfile(profile, { askBeforeQuit: false, reduceMotion: true, devtoolsMcp: false });
const executable = resolve(process.env.ERA_SMOKE_EXE || "native/target/debug/rove.exe");
const debug = Number(process.env.ERA_TEST_CODEX_PORT || 22660);
const server = createServer((req, res) => {
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  if (req.url === "/same-editor" || req.url === "/cross-editor") {
    res.end(`<!doctype html><textarea aria-label="YAML">old: value</textarea>
      <button onclick="document.querySelector('pre').textContent = document.querySelector('textarea').value">Preview YAML</button>
      <pre></pre>`);
    return;
  }
  res.end(`<!doctype html><title>Rove Codex fixture</title><style>body{min-height:200vh}</style><h1>Shared test page</h1>
    <label>Message <input id="message"></label><label>Quantity <input id="quantity" type="number"></label>
    <div contenteditable="true" role="textbox" aria-label="Notes">Old note</div>
    <button>Apply message</button><output></output>
    <button onclick="this.nextElementSibling.hidden = !this.nextElementSibling.hidden">Toggle editors</button>
    <div><iframe title="Same editor" src="/same-editor"></iframe>
      <iframe title="Cross editor" src="http://localhost:${server.address().port}/cross-editor"></iframe></div>
    <script>document.querySelector('button').onclick = () => {
      document.querySelector('output').textContent = 'Applied ' + document.querySelector('#message').value + ' × ' + document.querySelector('#quantity').value;
    };</script>`);
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const url = `http://127.0.0.1:${server.address().port}/`;

const env = { ...process.env, ERA_DATA_DIR: profile, ERA_DEBUG_PORT: String(debug) };
delete env.ROVE_DEVTOOLS_MCP;
const startApp = () => spawn(executable, [url], { env, windowsHide: true, stdio: ["ignore", "ignore", "inherit"] });
let app = startApp();
const helper = spawn(executable, ["--mcp", profile], { windowsHide: true, stdio: ["pipe", "pipe", "inherit"] });
let appExit = once(app, "exit");
const helperExit = once(helper, "exit");
const responses = createInterface({ input: helper.stdout })[Symbol.asyncIterator]();
let requestId = 0;
let browser;

async function rpc(method, params) {
  const id = ++requestId;
  helper.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
  const timeout = new AbortController();
  try {
    const next = await Promise.race([responses.next(), delay(17000, null, { signal: timeout.signal }).then(() => {
      throw new Error(`MCP did not respond to ${method}`);
    })]);
    assert.ok(!next.done, "MCP closed its output");
    const response = JSON.parse(next.value);
    assert.equal(response.id, id);
    return response;
  } finally {
    timeout.abort();
  }
}
async function call(name, args = {}, error) {
  const { result } = await rpc("tools/call", { name, arguments: { agent: "Smoke Agent", action: "Testing " + name, ...args } });
  assert.ok(result, `Expected a tool result from ${name}`);
  const text = result.content[0].text;
  assert.equal(result.isError, Boolean(error), text);
  if (error) assert.match(text, error);
  else return JSON.parse(text);
}
async function waitFor(check, description) {
  let cause;
  for (let count = 0; count < 150; count++) {
    try { const value = await check(); if (value) return value; } catch (error) { cause = error; }
    await delay(100);
  }
  throw new Error(`Timed out waiting for ${description}`, { cause });
}

try {
  const initialized = await rpc("initialize", { protocolVersion: "2025-11-25", capabilities: {}, clientInfo: { name: "smoke", version: "1" } });
  assert.equal(initialized.result.serverInfo.name, "rove");
  assert.match(initialized.result.instructions, /do not switch to Chrome/i);
  assert.match(initialized.result.instructions, /do not silently fall back/i);
  helper.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
  const tools = (await rpc("tools/list")).result.tools;
  assert.ok(tools.some(tool => tool.name === "rove_status" && tool.annotations.readOnlyHint));
  assert.ok(tools.some(tool => tool.name === "rove_frames" && tool.annotations.readOnlyHint));
  for (const name of ["rove_snapshot", "rove_fill", "rove_click"]) {
    assert.equal(tools.find(tool => tool.name === name)?.inputSchema.properties.frame?.type, "string", name);
  }
  const openTab = tools.find(tool => tool.name === "rove_open_tab");
  assert.equal(openTab.annotations.readOnlyHint, false);
  assert.ok(openTab.inputSchema.required.includes("url"));
  assert.ok(tools.some(tool => tool.name === "rove_screenshot" && tool.annotations.readOnlyHint));
  for (const tool of tools) {
    for (const key of ["agent", "action"]) assert.ok(tool.inputSchema.required.includes(key));
  }
  for (const args of [{}, { agent: " ", action: "test" }, { agent: "A", action: "a".repeat(81) }]) {
    assert.equal((await rpc("tools/call", { name: "rove_shared_tab", arguments: args })).error.code, -32602);
  }
  async function waitForManualAccess() {
    await waitFor(async () => {
      const status = await call("rove_status");
      assert.equal(status.connected, true);
      assert.equal(status.helperVersion, initialized.result.serverInfo.version);
      assert.equal(status.browserVersion, status.helperVersion);
      await call("rove_shared_tab", {}, /tab_not_shared/);
      return true;
    }, "MCP listener without automatic site access");
  }
  await waitForManualAccess();
  browser = await waitFor(() => chromium.connectOverCDP(`http://127.0.0.1:${debug}`, { timeout: 750 }), "Rove UI");
  const ui = await waitFor(() => browser.contexts().flatMap(ctx => ctx.pages())
    .find(page => page.url() === "https://era.ui/index.html"), "shell page");
  const popup = await waitFor(() => ui.context().pages().find(page => page.url().endsWith("?popup")), "browser menu surface");
  const send = command => ui.evaluate(command => window.ipc.postMessage(JSON.stringify(command)), command);
  const menu = ui.getByRole("button", { name: "浏览器菜单", exact: true });
  const stop = popup.getByRole("menuitem", { name: "停止与 MCP 共享", exact: true });
  const badge = ui.locator(".agent-badge");
  const agentGroup = ui.locator(".pinned-area").getByRole("tablist", { name: "Agent 操作中", exact: true });
  const regularTabs = ui.getByRole("tablist", { name: "标签页", exact: true });
  async function share() {
    await menu.click();
    const item = popup.getByRole("menuitem", { name: "允许 MCP 使用此标签页", exact: true });
    await expect(item).toBeVisible();
    await item.click();
    await waitFor(() => call("rove_shared_tab"), "manual MCP grant");
    await expect(badge).toBeVisible();
  }
  await expect(ui.getByRole("tab", { name: "Rove Codex fixture" })).toBeVisible();
  await expect(ui.getByRole("button", { name: "刷新", exact: true })).toBeVisible();
  // Let the initial WebView2 focus handoff finish before opening the native popup.
  await delay(750);
  await expect(badge).toHaveCount(0);
  for (const invalid of ["file:///C:/test.txt", "javascript:void(0)", "era://settings", "https://user:pass@example.com/"]) {
    await call("rove_open_tab", { url: invalid }, /invalid_url/);
  }
  const initialCount = await regularTabs.getByRole("tab").count();
  const opened = await call("rove_open_tab", { url });
  assert.deepEqual(Object.keys(opened), ["id"]);
  await expect(regularTabs.getByRole("tab")).toHaveCount(initialCount + 1);
  await call("rove_snapshot", { id: opened.id }, /tab_not_shared/);
  await expect(ui.getByRole("button", { name: "刷新", exact: true })).toBeVisible();
  await share();
  const tab = await call("rove_shared_tab");
  assert.equal(tab.id, opened.id);
  assert.equal(tab.url, url);
  await call("rove_screenshot", { id: "other-tab" }, /tab_not_shared/);
  async function checkScreenshot(id) {
    const { result } = await rpc("tools/call", {
      name: "rove_screenshot",
      arguments: { id, agent: "Smoke Agent", action: "Testing screenshot" },
    });
    const [screenshot] = result.content;
    assert.equal(result.isError, false, screenshot.text);
    assert.equal(screenshot.type, "image");
    assert.equal(screenshot.mimeType, "image/jpeg");
    const jpeg = Buffer.from(screenshot.data, "base64");
    assert.ok(jpeg.subarray(0, 2).equals(Buffer.from([0xff, 0xd8])));
    assert.ok(jpeg.length <= 300 * 1024);
    const [width, height, blue, dark, light] = await ui.evaluate(async data => {
      const image = new Image();
      image.src = `data:image/jpeg;base64,${data}`;
      await image.decode();
      // The fixture is monochrome. Reject blank images and the blue agent banner.
      const canvas = new OffscreenCanvas(image.naturalWidth, image.naturalHeight);
      const ctx = canvas.getContext("2d");
      ctx.drawImage(image, 0, 0);
      const pixels = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
      let blue = 0, dark = 0, light = 0;
      for (let i = 0; i < pixels.length; i += 4) {
        if (pixels[i] < 60 && pixels[i + 1] > 65 && pixels[i + 2] > 210) blue++;
        if (pixels[i] < 80) dark++;
        if (pixels[i] > 200) light++;
      }
      return [canvas.width, canvas.height, blue, dark, light];
    }, screenshot.data);
    assert.ok(width > 0 && height > 0 && width <= 1280 && height <= 960);
    assert.ok(dark > 100 && light > 100, "Empty screenshot");
    assert.ok(blue < 100, `Agent overlay leaked into screenshot: ${blue} blue pixels`);
  }
  await checkScreenshot(tab.id);
  const tabSelector = `[data-tab-id="${tab.id}"]`;
  await expect(regularTabs.locator(tabSelector).locator(".agent-badge")).toBeVisible();
  await call("rove_snapshot", { id: "other-tab" }, /tab_not_shared/);
  const frame = await rpc("tools/call", { name: "rove_snapshot", arguments: { id: tab.id, frame: "other-frame" } });
  assert.equal(frame.error.code, -32602);
  // A persistent overlay must block access. Dismissing it during the next
  // request should let that same MCP call complete without a new grant.
  await send({ type: "overlay", visible: true });
  await delay(150);
  await call("rove_snapshot", { id: tab.id }, /tab_not_visible/);
  const [recovered] = await Promise.all([
    call("rove_snapshot", { id: tab.id }),
    delay(350).then(() => send({ type: "overlay", visible: false })),
  ]);
  assert.match(recovered.text, /Shared test page/);
  const visibleTarget = label => ({ id: tab.id, snapshot: recovered.snapshot, element: recovered.elements.find(entry => entry.label === label).element });
  await call("rove_fill", { ...visibleTarget("Message"), text: "visible" });
  await call("rove_fill", { ...visibleTarget("Quantity"), text: "7" });
  await call("rove_fill", { ...visibleTarget("Notes"), text: "Visible note" });
  await call("rove_click", visibleTarget("Apply message"));
  const visibleResult = await call("rove_snapshot", { id: tab.id });
  assert.match(visibleResult.text, /Applied visible × 7/);
  assert.match(visibleResult.text, /Visible note/);
  // The top-level activity overlay must not redirect frame actions to the root document.
  const editors = await waitFor(async () => {
    const { frames } = await call("rove_frames", { id: tab.id });
    const targets = ["/same-editor", "/cross-editor"].map(path => frames.find(f => f.url?.endsWith(path)));
    return targets.every(Boolean) && targets;
  }, "same-origin and cross-origin editors");
  // Desktop-style apps hide their windows without navigating the child frame.
  const toggle = { id: tab.id, snapshot: visibleResult.snapshot,
    element: visibleResult.elements.find(e => e.label === "Toggle editors").element };
  await call("rove_click", toggle);
  for (const { frame } of editors) {
    await call("rove_snapshot", { id: tab.id, frame }, /frame_not_visible/);
  }
  await call("rove_click", toggle);
  for (const { frame, url: editorUrl } of editors) {
    const target = { id: tab.id, frame };
    const before = await call("rove_snapshot", target);
    const field = label => ({ ...target, snapshot: before.snapshot, element: before.elements.find(e => e.label === label).element });
    const yaml = `services:\n  demo:\n    name: 测试${new URL(editorUrl).pathname}`;
    await call("rove_fill", { ...field("YAML"), text: yaml });
    await call("rove_click", field("Preview YAML"));
    const after = await call("rove_snapshot", target);
    assert.ok(after.text.includes(yaml), `${editorUrl}: ${after.text}`);
  }
  await call("rove_click", { id: tab.id, snapshot: visibleResult.snapshot,
    element: visibleResult.elements.find(e => e.label === "Apply message").element });
  assert.match((await call("rove_snapshot", { id: tab.id })).text, /Applied visible × 7/);
  // MainWindowHandle can point to an untitled helper once Rove is minimized.
  const windowState = (restore = false) => execFileSync("powershell.exe", [
    "-NoProfile", "-NonInteractive", "-Command",
    `Add-Type -Name Window -Namespace RoveTest -MemberDefinition '
      [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
      [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr h, int cmd);
      [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, IntPtr cls, string title);
      [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);'
    $h = [IntPtr]::Zero
    do {
      $h = [RoveTest.Window]::FindWindowEx([IntPtr]::Zero, $h, [IntPtr]::Zero, 'Rove')
      if (!$h.ToInt64()) { throw 'No Rove window' }
      [uint32]$owner = 0
      [void][RoveTest.Window]::GetWindowThreadProcessId($h, [ref]$owner)
    } while ($owner -ne ${app.pid})
    if (${restore ? "$true" : "$false"}) { [void][RoveTest.Window]::ShowWindowAsync($h, 9) }
    [RoveTest.Window]::IsIconic($h)`,
  ], { windowsHide: true, encoding: "utf8" }).trim();
  await send({ type: "window", action: "minimize" });
  await delay(500);
  assert.equal(windowState(), "True");
  assert.equal((await call("rove_shared_tab")).id, tab.id);
  await checkScreenshot(tab.id);
  const snapshot = await call("rove_snapshot", { id: tab.id });
  assert.doesNotMatch(snapshot.text, /Smoke Agent|Testing rove/);
  assert.match(snapshot.text, /Shared test page/);
  const target = label => ({ id: tab.id, snapshot: snapshot.snapshot, element: snapshot.elements.find(entry => entry.label === label).element });
  await call("rove_fill", { ...target("Message"), text: "hello" });
  await call("rove_fill", { ...target("Quantity"), text: "42" });
  await call("rove_fill", { ...target("Notes"), text: "Minimized note" });
  await call("rove_click", target("Apply message"));
  const latest = await call("rove_snapshot", { id: tab.id });
  assert.match(latest.text, /Applied hello × 42/);
  assert.match(latest.text, /Minimized note/);
  const moved = await call("rove_scroll", { id: tab.id, dx: 0, dy: 120 });
  assert.equal(moved.scroll.y, 120);
  assert.equal(windowState(), "True");
  windowState(true);
  await delay(500);
  assert.equal(windowState(), "False");
  await menu.click();
  await stop.click();
  await expect(badge).toHaveCount(0);
  await expect(regularTabs.locator(tabSelector)).toBeVisible();
  await call("rove_snapshot", { id: tab.id }, /tab_not_shared/);
  await call("rove_screenshot", { id: tab.id }, /tab_not_shared/);
  await call("rove_open_tab", { url }, /agent_cancelled/);
  await share();
  await call("rove_click", { ...target("Apply message"), snapshot: latest.snapshot }, /stale_snapshot/);
  await ui.keyboard.press("Escape");
  await expect(badge).toHaveCount(0);
  await call("rove_shared_tab", {}, /tab_not_shared/);
  await share();
  await send({ type: "navigate", id: tab.id, url: url.replace("127.0.0.1", "localhost") });
  await expect(stop).toHaveCount(0);
  await expect(badge).toHaveCount(0);
  await call("rove_shared_tab", {}, /tab_not_shared/);

  const spaceId = "personal";
  const folderName = "Existing pins";
  await send({ type: "pinFolderCreate", spaceId, name: folderName });
  const folder = ui.getByRole("button", { name: folderName, exact: true });
  await expect(folder).toBeVisible();
  const folderId = await folder.locator("..").getAttribute("data-pin-folder-header");
  assert.ok(folderId);
  await send({ type: "pinPlace", id: tab.id, spaceId, folderId });
  const savedRow = ui.getByRole("tablist", { name: `${folderName}内的固定标签` }).locator(tabSelector);
  await expect(savedRow).toBeVisible();
  const bookmarkId = await savedRow.getAttribute("data-bookmark-id");
  assert.ok(bookmarkId);
  await folder.click();
  await expect(folder).toHaveAttribute("aria-expanded", "false");
  await share();
  await expect(agentGroup.locator(tabSelector)).toHaveAttribute("data-bookmark-id", bookmarkId);
  const nextTab = await call("rove_open_tab", { url });
  assert.notEqual(nextTab.id, tab.id);
  await expect(stop).toHaveCount(0);
  await expect(badge).toHaveCount(0);
  await expect(folder).toHaveAttribute("aria-expanded", "false");
  await folder.click();
  await expect(savedRow).toHaveAttribute("data-bookmark-id", bookmarkId);
  await call("rove_shared_tab", {}, /tab_not_shared/);

  const automaticAccess = { kind: "site", list: "allowlist", site: "127.0.0.1" };
  await send({ type: "codexAccessUpdate", change: { ...automaticAccess, add: true } });
  await menu.click();
  await expect(popup.getByRole("menuitem", { name: "管理 MCP 网站访问", exact: true })).toBeVisible();
  await popup.keyboard.press("Escape");
  await expect(badge).toHaveCount(0);
  const automaticTab = await waitFor(() => call("rove_shared_tab"), "visible tab after closing the menu");
  assert.equal(automaticTab.url, url);
  assert.equal(automaticTab.id, nextTab.id);
  await expect(regularTabs.locator(`[data-tab-id="${automaticTab.id}"] .agent-badge`)).toBeVisible();
  await send({ type: "window", action: "minimize" });
  await delay(500);
  assert.equal(windowState(), "True");
  await call("rove_snapshot", { id: automaticTab.id });
  await send({ type: "codexAccessUpdate", change: { ...automaticAccess, add: false } });
  await delay(200);
  await call("rove_snapshot", { id: automaticTab.id }, /tab_not_shared/);
  assert.equal(windowState(), "True");
  windowState(true);
  await delay(500);
  await expect(badge).toHaveCount(0);
  await call("rove_shared_tab", {}, /tab_not_shared/);

  const allowAll = ui.getByRole("switch", { name: "允许 MCP 访问所有网站" });
  const allowlist = ui.getByRole("region", { name: "白名单" });
  const blocklist = ui.getByRole("region", { name: "黑名单" });
  const localUrl = url.replace("127.0.0.1", "localhost");
  const openAgentSettings = async () => {
    await send({ type: "settingsOpen", pane: "ai-agent" });
    await expect(allowAll).toBeVisible();
  };
  const addRule = async (list, site, expected) => {
    const address = list.getByRole("textbox", { name: "网站地址" });
    await address.fill(site);
    await address.press("Enter");
    await expect(list.getByRole("listitem")).toHaveText(expected);
  };
  await menu.click();
  await expect(popup.getByRole("menuitem", { name: "允许 MCP 使用此标签页" })).toBeVisible();
  await expect(popup.getByRole("menuitem", { name: /MCP 配置|连接提示词/ })).toHaveCount(0);
  await popup.keyboard.press("Escape");
  await openAgentSettings();
  await call("rove_status");
  await expect(ui.getByRole("status").filter({ hasText: "最近通过连接检查" })).toContainText("Smoke Agent");
  await ui.getByText("手动配置客户端", { exact: true }).click();
  await expect(ui.getByRole("button", { name: /^复制配置/ })).toHaveCount(4);
  await ui.getByText("手动配置客户端", { exact: true }).click();
  const promptButton = ui.getByRole("button", { name: /^复制提示词/ });
  await expect(promptButton).toBeVisible();
  await promptButton.click();
  await expect(allowAll).not.toBeChecked();
  await allowAll.click();
  await expect(allowAll).toBeChecked();
  await addRule(allowlist, localUrl, "localhost");
  await addRule(blocklist, "localhost", "localhost");

  const automaticOpen = await call("rove_open_tab", { url });
  const automaticallyShared = await waitFor(async () => {
    const shared = await call("rove_shared_tab");
    return shared.url === url && shared;
  }, "automatic access to an unlisted site");
  assert.equal(automaticallyShared.id, automaticOpen.id);
  await call("rove_open_tab", { url: localUrl }, /site_blocked/);
  assert.match((await call("rove_snapshot", { id: automaticallyShared.id })).text, /Shared test page/);
  await send({ type: "navigate", id: automaticallyShared.id, url: localUrl });
  await waitFor(async () => {
    await call("rove_snapshot", { id: automaticallyShared.id }, /site_blocked/);
    return true;
  }, "blacklist precedence over both automatic grants");
  await send({ type: "codexShareTab", id: automaticallyShared.id, url: localUrl });
  await call("rove_shared_tab", {}, /site_blocked/);
  await call("rove_screenshot", { id: automaticallyShared.id }, /site_blocked/);

  await openAgentSettings();
  await allowAll.click();
  await expect(allowAll).not.toBeChecked();
  await blocklist.getByRole("button", { name: "移除 localhost" }).click();
  await expect(blocklist.getByRole("listitem")).toHaveCount(0);
  await send({ type: "new", url: localUrl });
  await waitFor(async () => (await call("rove_shared_tab")).url === localUrl, "automatic access to an allowlisted site");
  await expect(badge).toBeVisible();
  await ui.keyboard.press("Escape");
  await expect(badge).toHaveCount(0);
  await call("rove_shared_tab", {}, /agent_cancelled/);
  await call("rove_open_tab", { url }, /agent_cancelled/);
  await send({ type: "new", url });
  await waitFor(async () => {
    await call("rove_shared_tab", {}, /tab_not_shared/);
    return true;
  }, "revocation on unlisted sites after disabling global access");

  const db = new DatabaseSync(join(profile, "era.sqlite"), { readOnly: true });
  try {
    await waitFor(() => {
      const saved = JSON.parse(db.prepare("SELECT json FROM session").get().json).settings.codexAccess;
      assert.deepEqual(saved, { allowAll: false, allowlist: ["localhost"], blocklist: [] });
      return true;
    }, "persisted AI Agent settings");
  } finally { db.close(); }
  await send({ type: "codexAccessUpdate", change: { ...automaticAccess, site: "localhost", add: false } });
  await share();
  await send({ type: "window", action: "close" });
  await waitFor(() => app.exitCode !== null, "Rove shutdown");
  await call("rove_shared_tab", {}, /not available/i);
  await call("rove_status", {}, /not available/i);
  // Keep the initialized stdio client alive across the browser restart.
  app = startApp();
  appExit = once(app, "exit");
  await waitForManualAccess();
  console.log("Rove MCP verified site rules, manual and automatic access, and reconnection after restart.");
} finally {
  helper.stdin.end();
  helper.kill();
  await helperExit;
  await browser?.close().catch(() => {});
  app.kill();
  await appExit;
  server.close();
  const target = await realpath(profile);
  if (dirname(target) === temp && basename(target).startsWith("rove-codex-mcp-")) {
    await rm(target, { recursive: true, force: true, maxRetries: 8, retryDelay: 150 });
  }
}
