import { chooseBrowserMenuItem } from "./browser-menu";
import { expect, test } from "@playwright/test";
import { settingsFor, type Settings } from "../../src/lib/settings";
import type { Command } from "../../src/lib/types";

test.beforeEach(async ({ page }) => {
  await page.route("**/favicon.ico", (route) => route.abort());
  await page.goto("/");
  await chooseBrowserMenuItem(page, "设置");
});

test("sidebar switches edges once without remounting and restores on reload", async ({ page }) => {
  await page.getByRole("button", { name: "外观", exact: true }).click();
  const toggle = page.getByRole("switch", { name: "侧边栏右置", exact: true });
  await expect(toggle).not.toBeChecked();
  for (const right of [true, false]) {
    const frames = await toggle.evaluate(async (button, right) => {
      const sidebar = document.querySelector(".sidebar")!;
      const track = sidebar.parentElement!;
      const xs: number[] = [];
      (button as HTMLElement).click();
      for (let i = 0; i < 100; i++) {
        await new Promise(requestAnimationFrame);
        if (sidebar !== document.querySelector(".sidebar")) throw Error("sidebar remounted");
        const rect = sidebar.getBoundingClientRect();
        xs.push(rect.x);
        if ((right ? rect.right === innerWidth : rect.x === 0) && track.clientWidth === 240) break;
      }
      return xs;
    }, right);
    expect(frames.some(x => x < 0)).toBe(true);
    expect(frames.some(x => x > 1040)).toBe(true);
    expect(frames.every(x => x <= 0 || x >= 1040)).toBe(true);
    expect(frames.filter((x, i) => i && (x > 0) !== (frames[i - 1] > 0))).toHaveLength(1);
    expect(frames.at(-1)).toBe(right ? 1040 : 0);
  }
  await page.emulateMedia({ reducedMotion: "reduce" });
  await toggle.click();
  const handle = page.locator(".sidebar-resize-handle");
  await expect(handle).toHaveCSS("left", "0px");
  await handle.press("ArrowLeft");
  await expect(handle).toHaveAttribute("aria-valuenow", "248");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.reload();
  await expect(page.locator(".browser-shell")).toHaveClass(/sidebar-right/);
  expect(await page.locator(".sidebar-track").evaluate(el => [el.getBoundingClientRect().x, el.getAnimations().length])).toEqual([1040, 0]);
});

test("search engine dropdown opens in the page and updates its label and icon", async ({ page }) => {
  const engine = page.getByRole("combobox", { name: "搜索引擎", exact: true });
  const openEngine = engine.and(page.locator("select:open"));
  const selectedContent = engine.locator("selectedcontent");

  await engine.click();
  await expect(openEngine).toBeVisible();
  await expect(openEngine.locator("option:checked")).toHaveText("Google");
  const bing = openEngine.locator('option[value="bing"]');
  const bingIcon = await bing.locator("img").getAttribute("src");
  await bing.click();
  await expect(openEngine).toHaveCount(0);
  await expect(engine).toHaveValue("bing");
  await expect(selectedContent).toHaveText("Bing");
  await expect(selectedContent.locator("img")).toHaveAttribute("src", bingIcon!);

  await engine.press("Space");
  await expect(openEngine).toBeVisible();
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Escape");
  await expect(openEngine).toHaveCount(0);
  await expect(engine).toBeFocused();
  await expect(engine).toHaveValue("bing");

  await engine.click();
  await openEngine.locator('option[value="custom"]').click();
  await expect(page.getByRole("textbox", { name: "搜索地址", exact: true })).toBeFocused();
});

test("default page zoom is selectable and searchable in accessibility settings", async ({ page }) => {
  const zoom = page.getByRole("combobox", { name: "默认页面缩放", exact: true });
  await expect(zoom).toHaveCount(0);
  await page.getByRole("button", { name: "无障碍", exact: true }).click();
  await expect(zoom).toHaveValue("1");
  await zoom.selectOption({ label: "125%" });
  await page.getByRole("button", { name: "通用", exact: true }).click();
  await expect(zoom).toHaveCount(0);
  await page.getByRole("searchbox", { name: "查找设置" }).fill("默认页面缩放");
  await expect(zoom).toHaveValue("1.25");
});

test("AI Agent settings can be found and site rules can be managed independently", async ({ page }) => {
  await page.getByRole("searchbox", { name: "查找设置" }).fill("黑名单");
  await page.getByRole("button", { name: /AI Agent.*黑名单/ }).click();
  await expect(page.getByRole("tab", { name: "设置", exact: true })).toHaveAttribute("data-tooltip", "rove://settings/ai-agent");
  const allowAll = page.getByRole("switch", { name: "允许 MCP 访问所有网站" });
  await expect(allowAll).not.toBeChecked();
  await allowAll.click();
  await expect(allowAll).toBeChecked();

  const allowlist = page.getByRole("region", { name: "白名单" });
  const blocklist = page.getByRole("region", { name: "黑名单" });
  const allowed = allowlist.getByRole("textbox", { name: "网站地址" });
  await allowed.fill("file:///example.com");
  await allowed.press("Enter");
  await expect(allowlist.getByRole("alert")).toHaveText("请输入有效的域名或 HTTP(S) 网址。");
  await allowed.fill("https://EXAMPLE.com:8443/path");
  await allowed.press("Enter");
  await expect(allowlist.getByRole("listitem")).toHaveText("example.com");

  const blocked = blocklist.getByRole("textbox", { name: "网站地址" });
  await blocked.fill("example.com");
  await blocklist.getByRole("button", { name: "添加", exact: true }).click();
  await allowlist.getByRole("button", { name: "移除 example.com" }).click();
  await expect(allowlist.getByRole("listitem")).toHaveCount(0);
  await expect(blocklist.getByRole("listitem")).toHaveText("example.com");
  await allowAll.click();
  await expect(allowAll).not.toBeChecked();
  await expect(blocklist.getByRole("listitem")).toHaveCount(1);
});

test("privacy settings expose selectable defaults and a confirmation for selected data", async ({ page }) => {
  const privacy = page.getByRole("button", { name: "隐私", exact: true });
  await privacy.click();
  const tracking = page.getByRole("combobox", { name: "跟踪防护", exact: true });
  await expect(tracking).toHaveValue("balanced");
  await tracking.selectOption("strict");
  await expect(tracking).toHaveValue("strict");
  await expect(tracking).toHaveAccessibleDescription(/请刷新网页/);
  const permissions = page.getByRole("region", { name: "网站权限" });
  const camera = permissions.getByRole("button", { name: "摄像头" });
  const more = permissions.getByRole("button", { name: "更多权限" });
  await expect(permissions.getByRole("listitem")).toHaveCount(4);
  await expect(more).toHaveAttribute("aria-expanded", "false");
  await more.click();
  await expect(permissions.getByRole("button", { name: "屏幕共享" })).toBeVisible();
  await camera.click();
  const details = page.getByRole("region", { name: "摄像头", exact: true });
  await expect(details.getByRole("heading", { name: "摄像头" })).toBeFocused();
  await expect(page.getByRole("tab", { name: "设置", exact: true })).toHaveAttribute("data-tooltip", "rove://settings/privacy/permissions/camera");
  await expect(details.getByRole("radio", { name: "网站可以请求使用摄像头" })).toBeChecked();
  await details.getByRole("radio", { name: "阻止网站使用摄像头" }).check();
  const blockedSites = details.getByRole("group", { name: "阻止的网站" });
  const allowedSites = details.getByRole("group", { name: "允许的网站" });
  await blockedSites.getByRole("button", { name: "添加" }).click();
  const add = page.getByRole("dialog", { name: "添加阻止的网站" });
  const site = add.getByRole("textbox", { name: "网站地址" });
  await expect(site).toBeFocused();
  await site.fill("file:///example.com");
  await add.getByRole("button", { name: "添加" }).click();
  await expect(add.getByRole("alert")).toBeVisible();
  await site.fill("example.com");
  await site.press("Enter");
  const rule = details.getByRole("combobox", { name: "更改 https://example.com 的权限" });
  await expect(blockedSites.getByRole("combobox")).toHaveValue("block");
  const filter = details.getByRole("searchbox", { name: "筛选网站" });
  await filter.fill("another.site");
  await expect(rule).toHaveCount(0);
  await expect(blockedSites.getByText("没有匹配的网站。")).toBeVisible();
  await filter.fill("EXAMPLE");
  await expect(rule).toBeVisible();
  await rule.selectOption("allow");
  await expect(allowedSites.getByRole("combobox")).toHaveValue("allow");
  await page.setViewportSize({ width: 360, height: 640 });
  await expect(page.locator(".settings-scroll")).toHaveJSProperty("scrollLeft", 0);
  await expect.poll(() => page.locator(".settings-scroll").evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
  await page.setViewportSize({ width: 1280, height: 820 });
  await rule.selectOption("default");
  await expect(rule).toHaveCount(0);
  await details.getByRole("button", { name: "返回网站权限" }).click();
  await expect(camera).toBeFocused();
  await expect(camera).toHaveAccessibleDescription("阻止网站使用摄像头");
  await expect(permissions.getByRole("button", { name: "麦克风" })).toHaveAccessibleDescription("网站可以请求使用麦克风");

  const clear = page.getByRole("button", { name: "清除浏览数据" });
  const dialog = page.getByRole("dialog", { name: "清除浏览数据" });
  await clear.click();
  const confirm = dialog.getByRole("button", { name: "确认清除" });
  const checkboxes = dialog.getByRole("checkbox");
  await expect(checkboxes).toHaveCount(4);
  for (const checkbox of await checkboxes.all()) await expect(checkbox).not.toBeChecked();
  await expect(confirm).toBeDisabled();
  const cookies = dialog.getByRole("checkbox", { name: "Cookie 和网站数据" });
  await cookies.check();
  await expect(confirm).toBeEnabled();
  await expect(dialog.getByRole("status")).toContainText("退出网站登录");
  await dialog.getByRole("button", { name: "取消" }).click();
  await expect(clear).toBeFocused();
  await clear.click();
  await expect(cookies).not.toBeChecked();
  await dialog.press("Escape");
  await expect(dialog).toHaveCount(0);

  await page.getByRole("button", { name: "转到搜索建议" }).click();
  await expect(page.getByRole("heading", { name: "通用", exact: true })).toBeVisible();
  await expect(page.getByRole("switch", { name: "搜索建议", exact: true })).toBeFocused();
  await page.getByRole("button", { name: "语言", exact: true }).click();
  await page.getByRole("combobox", { name: "界面语言", exact: true }).selectOption("zh-TW");
  await page.getByRole("button", { name: "隱私", exact: true }).click();
  await expect(page.getByRole("combobox", { name: "追蹤防護", exact: true })).toHaveValue("strict");
  await page.getByRole("searchbox", { name: "尋找設定" }).fill("攝影機");
  await page.getByRole("region", { name: "網站權限" }).getByRole("button", { name: "攝影機" }).click();
  await expect(page.getByRole("radio", { name: "封鎖網站使用攝影機" })).toBeChecked();
});

test("new tab placement can be changed in General settings", async ({ page }) => {
  const position = page.getByRole("combobox", { name: "新标签位置", exact: true });
  await expect(position).toHaveValue("bottom");
  await position.selectOption("afterCurrent");
  await expect(position).toHaveValue("afterCurrent");
  await page.getByRole("button", { name: "外观", exact: true }).click();
  await page.getByRole("button", { name: "通用", exact: true }).click();
  await expect(position).toHaveValue("afterCurrent");
});

test("download organization is off by default and available in experimental settings", async ({ page }) => {
  const toggle = page.getByRole("switch", { name: "下载自动归类", exact: true });
  await expect(toggle).toHaveCount(0);
  await page.getByRole("button", { name: "实验性", exact: true }).click();
  await expect(toggle).not.toBeChecked();
  await toggle.click();
  await expect(toggle).toBeChecked();
  await page.getByRole("button", { name: "通用", exact: true }).click();
  await expect(toggle).toHaveCount(0);
  await page.getByRole("searchbox", { name: "查找设置" }).fill("下载自动归类");
  await expect(toggle).toBeChecked();
  await toggle.click();
  await expect(toggle).not.toBeChecked();
});

test("DevTools MCP has a dedicated experimental setting and appears in search", async ({ page }) => {
  const toggle = page.getByRole("switch", { name: "Chrome DevTools MCP", exact: true });
  await expect(toggle).toHaveCount(0);
  await page.getByRole("button", { name: "实验性", exact: true }).click();
  await expect(page.getByRole("heading", { name: "实验性", exact: true })).toBeVisible();
  await expect(toggle).not.toBeChecked();
  await expect(toggle).toHaveAccessibleDescription(/更改后重启 Rove 生效/);
  await toggle.click();
  await expect(toggle).toBeChecked();

  await page.getByRole("button", { name: "通用", exact: true }).click();
  await expect(toggle).toHaveCount(0);
  await page.getByRole("searchbox", { name: "查找设置" }).fill("DevTools MCP");
  await expect(toggle).toBeChecked();
  await toggle.click();
  await expect(toggle).not.toBeChecked();
});

test("restart hints preserve preference failures and environment overrides", async ({ page }) => {
  await page.addInitScript(() => {
    window.__ERA_SECURE_DNS_PREFERENCE_FAILED__ = true;
    window.__ERA_WEB_RTC_PREFERENCE_FAILED__ = true;
    window.__ERA_DEVTOOLS_MCP_FROM_ENV__ = true;
  });
  await page.reload();
  await chooseBrowserMenuItem(page, "设置");
  await page.getByRole("searchbox", { name: "查找设置" }).fill("重启 Rove");
  await expect(page.getByRole("switch", { name: "安全 DNS" })).toHaveAccessibleDescription(/安全 DNS 设置未能应用，请重启 Rove 后重试。$/);
  await expect(page.getByRole("switch", { name: "WebRTC 地址保护" })).toHaveAccessibleDescription(/无法应用 WebRTC 地址保护设置，请重启 Rove 后重试。$/);
  const mcp = page.getByRole("switch", { name: "Chrome DevTools MCP" });
  await expect(mcp).toBeDisabled();
  await expect(mcp).toHaveAccessibleDescription(/清除该变量并重启 Rove 后可在此更改。$/);
});

test("desktop settings offer a restart until all startup preferences are restored", async ({ page }) => {
  type RestartTestWindow = Window & { restartCommands: Command[] };
  await page.addInitScript(() => {
    const w = window as RestartTestWindow;
    w.__ERA_NATIVE__ = true;
    w.__ERA_INITIAL_STATE__ = {
      spaces: [{ id: "personal", name: "Personal", color: "sky" }],
      activeSpace: "personal", activeTab: "settings",
      tabs: [{ id: "settings", spaceId: "personal", title: "设置", url: "rove://settings/privacy", pinned: false }],
      favorites: [], pins: [], theme: "dark", sidebarCollapsed: false, closed: [],
    };
    const initial = w.__ERA_INITIAL_STATE__;
    w.restartCommands = [];
    w.ipc = { postMessage(text) {
      const command: Command = JSON.parse(text);
      if (command.type === "settingsUpdate") {
        w.__ERA_RECEIVE__?.({ type: "state", state: { ...initial, settings: command.settings as Settings } });
      } else if (command.type === "restart") {
        w.restartCommands.push(command);
      }
    } };
  });
  await page.reload();

  const header = page.locator(".settings-page-header");
  const search = header.getByRole("searchbox");
  const restart = header.getByRole("button", { name: "立即重启", exact: true });
  const fonts = page.getByRole("switch", { name: "字体指纹保护", exact: true });
  const dns = page.getByRole("switch", { name: "安全 DNS", exact: true });
  const rtc = page.getByRole("switch", { name: "WebRTC 地址保护", exact: true });
  await page.getByRole("combobox", { name: "跟踪防护", exact: true }).selectOption("strict");
  await expect(restart).toHaveCount(0);
  await fonts.click();
  await expect(restart).toBeVisible();
  await search.fill("网站使用的语言");
  await expect(fonts).toHaveCount(0);
  await expect(restart).toBeVisible();
  await search.clear();
  await fonts.click();
  await expect(restart).toHaveCount(0);
  await dns.click();
  await expect(header.getByRole("status")).toHaveText("重启 Rove 以应用设置更改。");
  await rtc.click();
  await dns.click();
  await expect(restart).toBeVisible();
  await rtc.click();
  await expect(restart).toHaveCount(0);

  await search.fill("更改后重启 Rove 生效");
  const website = page.getByRole("combobox", { name: "网站使用的语言", exact: true });
  await expect(website).toHaveAccessibleDescription(/更改后重启 Rove 生效。$/);
  await website.selectOption("ja-JP");
  await expect(restart).toBeVisible();
  await website.selectOption("");
  await expect(restart).toHaveCount(0);

  await search.fill("DevTools MCP");
  await page.getByRole("switch", { name: "Chrome DevTools MCP", exact: true }).click();
  await expect(restart).toBeVisible();
  await restart.click();
  await expect.poll(() => page.evaluate(() => (window as RestartTestWindow).restartCommands)).toEqual([{ type: "restart" }]);
});

test("read aloud starts off and the accessibility switch follows the interface language", async ({ page }) => {
  const search = page.getByRole("searchbox", { name: "查找设置" });
  await search.fill("文本朗读");
  const readAloud = page.getByRole("switch", { name: "文本朗读", exact: true });
  await expect(readAloud).not.toBeChecked();
  await readAloud.press("Space");
  await expect(readAloud).toBeChecked();

  await search.fill("界面语言");
  await page.getByRole("combobox", { name: "界面语言" }).selectOption("en");
  await page.getByRole("button", { name: "Accessibility", exact: true }).click();
  const english = page.getByRole("switch", { name: "Read aloud", exact: true });
  await expect(english).toBeChecked();
  await english.click();
  await expect(english).not.toBeChecked();
});

test("interface language updates live, works in settings search and survives a reload", async ({ page }) => {
  const html = page.locator("html");
  const search = page.getByRole("searchbox", { name: /查找设置|Search settings/ });
  const selector = page.getByRole("combobox", { name: /^(界面语言|介面語言|Interface language)$/ });
  await expect(html).toHaveAttribute("lang", "zh-CN");
  await search.fill("界面语言");
  await expect(selector).toHaveValue("zh-CN");
  await expect(selector.locator("option")).toHaveText(["简体中文", "繁體中文", "English"]);
  await selector.selectOption("en");
  await expect(html).toHaveAttribute("lang", "en");
  await expect(selector).toHaveValue("en");
  await expect(page.getByRole("tab", { name: "Settings", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Privacy", exact: true })).toBeVisible();
  await expect(page.locator(".space-name.editable")).toHaveAttribute("data-tooltip", / · Edit workspace$/);
  await expect(page.getByRole("separator", { name: "Resize sidebar" })).toHaveAttribute("aria-valuetext", /^\d+ pixels$/);
  await page.getByRole("button", { name: "About Rove", exact: true }).click();
  await page.evaluate(() => window.__ERA_RECEIVE__?.({
    type: "updateStatus",
    channel: "preview",
    phase: "current",
    message: "Preview 通道已是最新版本 0.1.5-beta2。",
  }));
  await expect(page.getByRole("status")).toContainText("Preview is up to date (0.1.5-beta2).");

  await search.fill("cached images");
  const clear = page.getByRole("region", { name: "Browsing data", exact: true });
  await expect(clear.locator(".setting-description p mark")).toHaveText(["cached", "images"]);
  await expect(clear.getByRole("button", { name: "Clear browsing data", exact: true })).toBeVisible();
  await page.reload();
  await page.getByRole("button", { name: "Browser menu", exact: true }).click();
  await page.getByRole("menuitem", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Languages", exact: true }).click();
  await expect(selector).toHaveValue("en");
  await page.setViewportSize({ width: 480, height: 640 });
  await expect(selector).toBeVisible();
  expect(await page.locator(".settings-scroll").evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);

  await selector.selectOption("zh-TW");
  await expect(html).toHaveAttribute("lang", "zh-TW");
  await expect(selector).toHaveValue("zh-TW");
  await expect(page.getByRole("tab", { name: "設定", exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "語言", exact: true })).toBeVisible();

  await selector.selectOption("zh-CN");
  await expect(html).toHaveAttribute("lang", "zh-CN");
  await expect(page.getByRole("heading", { name: "语言", exact: true })).toBeVisible();
});

test("Languages groups preferences, spell check and translation without replacing interface language", async ({ page }) => {
  const menu = page.getByRole("button", { name: "语言", exact: true });
  await expect(page.getByRole("combobox", { name: "界面语言", exact: true })).toHaveCount(0);
  await menu.click();
  await expect(menu).toHaveAttribute("aria-current", "page");
  for (const name of ["首选语言", "拼写检查", "网页翻译"]) {
    await expect(page.getByRole("region", { name, exact: true })).toBeVisible();
  }
  await expect(page.getByRole("region", { name: "拼写检查" })).toContainText("跟随系统");
  await expect(page.getByRole("region", { name: "网页翻译" })).toContainText("暂未提供");
  const website = page.getByRole("combobox", { name: "网站使用的语言", exact: true });
  await expect(website).toHaveValue("");
  await website.selectOption("ja-JP");
  await expect(page.locator("html")).toHaveAttribute("lang", "zh-CN");
  await page.reload();
  await chooseBrowserMenuItem(page, "设置");
  await menu.click();
  await expect(website).toHaveValue("ja-JP");
  await website.selectOption("");
  await expect(website).toHaveValue("");
  await page.getByRole("searchbox", { name: "查找设置" }).fill("拼写检查");
  await expect(page.getByRole("region", { name: "拼写检查" })).toBeVisible();
});

test("individual motion choices work across presets, search and reload", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  const open = async () => {
    await page.getByRole("button", { name: "外观", exact: true }).click();
    await page.getByRole("button", { name: "动态效果设置", exact: true }).click();
  };
  await open();
  const scroll = page.locator(".settings-scroll");
  await expect(scroll).toHaveCSS("scroll-behavior", "smooth");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(scroll).toHaveCSS("scroll-behavior", "auto");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  const jump = page.getByRole("combobox", { name: "跳转到分组" });
  await jump.selectOption({ label: "媒体播放" });
  await expect(page.getByRole("heading", { name: "媒体播放" })).toBeFocused();
  await expect(page.getByRole("switch", { name: "播放卡片出现与移除" })).toBeInViewport();
  await jump.selectOption({ label: "动态效果" });
  const effect = (name: string) => page.getByRole("switch", { name, exact: true });
  const slide = effect("侧栏展开与收起");
  const tilt = effect("拖动标签页时倾斜");
  const tabs = effect("切换标签页");
  const track = page.locator(".sidebar-track");
  await expect(slide).toBeChecked();
  await expect(track).toHaveCSS("transition-duration", "0.18s");
  await slide.click();
  await expect(track).toHaveCSS("transition-duration", "0s");
  await expect(tabs).not.toBeChecked();
  await tilt.click();
  await expect(tilt).toBeChecked();
  await expect(tabs).not.toBeChecked();
  await page.getByRole("combobox", { name: "动画", exact: true }).selectOption("full");
  await expect(tabs).toBeChecked();
  await expect(slide).not.toBeChecked();
  await effect("减少动态效果").click();
  await expect(scroll).toHaveCSS("scroll-behavior", "auto");
  await expect(tilt).toBeChecked();
  await effect("减少动态效果").click();
  await expect(scroll).toHaveCSS("scroll-behavior", "smooth");
  await page.reload();
  await expect(track).toHaveCSS("transition-duration", "0s");
  await chooseBrowserMenuItem(page, "设置");
  const search = page.getByRole("searchbox", { name: "查找设置" });
  await search.fill("侧栏展开与收起");
  await expect(slide).not.toBeChecked();
  await slide.press("Space");
  await expect(track).toHaveCSS("transition-duration", "0.18s");
  await search.fill("");
  await open();
  await page.getByRole("button", { name: "全部关闭", exact: true }).click();
  await expect(page.locator('[id^="setting-animation-"][aria-checked="true"]')).toHaveCount(0);
  await expect(track).toHaveCSS("transition-duration", "0s");
  await expect(effect("减少动态效果")).not.toBeChecked();
  await page.getByRole("button", { name: "全部开启", exact: true }).click();
  await expect(page.locator('[id^="setting-animation-"][aria-checked="false"]')).toHaveCount(0);
  await page.getByRole("combobox", { name: "动画", exact: true }).selectOption("standard");
  await page.getByRole("button", { name: "恢复预设", exact: true }).click();
  await expect(tilt).not.toBeChecked();
  await expect(tabs).not.toBeChecked();
  await expect(slide).toBeChecked();
});

test("the progress ring and completion checkmark can be enabled separately after disabling all motion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.getByRole("button", { name: "外观", exact: true }).click();
  await page.getByRole("button", { name: "动态效果设置", exact: true }).click();
  await page.getByRole("button", { name: "全部关闭", exact: true }).click();
  const status = (phase: string) => page.evaluate(phase => window.__ERA_RECEIVE__?.({
    type: "updateStatus", phase, channel: "preview", message: phase,
  }), phase);
  const ring = page.locator(".update-notice .update-ring");
  const tick = ring.locator("path");
  await status("checking");
  await expect(ring).toHaveCSS("animation-name", "none");
  await status("current");
  await expect(tick).toBeVisible();
  expect(await tick.evaluate(el => el.getAnimations().length)).toBe(0);
  const checkmark = page.getByRole("switch", { name: "更新进度环变为对勾", exact: true });
  await checkmark.click();
  await status("checking");
  await expect(ring.locator(".indeterminate")).toHaveCSS("animation-name", "none");
  await status("current");
  expect(await tick.evaluate(el => el.getAnimations().length)).toBe(1);
  await checkmark.click();
  await page.getByRole("switch", { name: "更新进度环", exact: true }).click();
  await status("checking");
  await expect(ring.locator(".indeterminate")).toHaveCSS("animation-duration", "1.2s");
  await status("current");
  expect(await tick.evaluate(el => el.getAnimations().length)).toBe(0);
  await expect(page.locator(".sidebar-track")).toHaveCSS("transition-duration", "0s");
});

test("motion settings remain navigable in a narrow pane", async ({ page }) => {
  await page.getByRole("button", { name: "外观", exact: true }).click();
  await page.getByRole("button", { name: "动态效果设置", exact: true }).click();
  for (const width of [700, 480, 360]) {
    await page.setViewportSize({ width, height: 640 });
    const jump = page.getByRole("combobox", { name: "跳转到分组" });
    await expect(jump).toBeInViewport();
    await jump.selectOption({ label: "阅读模式" });
    await expect(page.getByRole("heading", { name: "阅读模式", exact: true })).toBeFocused();
    await expect(page.getByRole("switch", { name: "阅读模式淡入淡出" })).toBeInViewport();
    for (const selector of [".settings-scroll", ".settings-page-header"]) {
      await expect.poll(() => page.locator(selector).evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
    }
  }
});

test("disabling one Web Animation leaves CSS motion and Peek completion intact", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.getByRole("button", { name: "外观", exact: true }).click();
  await page.getByRole("button", { name: "动态效果设置", exact: true }).click();
  const press = page.getByRole("switch", { name: "导航按钮按压反馈" });
  await press.click();
  const animate = () => page.locator(".navigation-reload-icons").evaluate(icon => {
    icon.closest("button")!.click();
    return icon.getAnimations().length;
  });
  expect(await animate()).toBe(0);
  await expect(page.locator(".sidebar-track")).toHaveCSS("transition-duration", "0.18s");
  await press.click();
  expect(await animate()).toBe(1);
  await page.getByRole("switch", { name: "快速预览打开与关闭" }).click();
  await page.evaluate(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (frames, options) {
      const animation = animate.call(this, frames, options);
      if (this.matches(".peek-panel, .peek-scrim")) animation.pause();
      return animation;
    };
    window.__ERA_RECEIVE__?.({
      type: "peek", phase: "opening", ticket: 1, origin: { x: 430, y: 240 },
      peek: { id: "peek", spaceId: "personal", title: "Motion", url: "https://example.org", pinned: false },
    });
  });
  await expect(page.locator(".peek-layer")).toHaveAttribute("data-phase", "open");
  await expect(page.locator(".peek-panel")).toHaveCSS("opacity", "1");
  await page.getByRole("button", { name: "关闭 Peek", exact: true }).click();
  await expect(page.locator(".peek-layer")).toHaveCount(0);
});

test("sidebar animation defaults to Standard and remembers Full", async ({ page }) => {
  const appearance = page.getByRole("button", { name: "外观", exact: true });
  const animation = page.getByRole("combobox", { name: "动画", exact: true });
  await appearance.click();
  const motion = page.getByRole("button", { name: "动态效果设置", exact: true });
  await expect(animation).toHaveCount(0);
  await motion.focus();
  await motion.press("Enter");
  const heading = page.getByRole("heading", { name: "动态效果设置", exact: true });
  await expect(heading).toBeFocused();
  await expect(page.getByRole("tab", { name: "设置", exact: true })).toHaveAttribute("data-tooltip", "rove://settings/appearance/motion");
  await expect(appearance).toHaveAttribute("aria-current", "page");
  await expect(animation).toHaveValue("standard");
  await page.getByRole("button", { name: "返回外观", exact: true }).click();
  await expect(appearance).toHaveAttribute("aria-current", "page");
  await expect(motion).toBeFocused();
  await expect(animation).toHaveCount(0);
  await motion.click();
  await animation.selectOption({ label: "完整" });
  await page.reload();
  await chooseBrowserMenuItem(page, "设置");
  await page.getByRole("searchbox", { name: "查找设置" }).fill("动态效果设置");
  await motion.click();
  await expect(heading).toBeVisible();
  await expect(animation).toHaveValue("full");
  await animation.selectOption({ label: "标准" });
  await expect(animation).toHaveValue("standard");
});

test("settings are a reusable tab with searchable sections and live preferences", async ({
  page,
}) => {
  await expect(
    page.getByRole("tab", { name: "设置", exact: true }),
  ).toBeVisible();
  await expect(page.locator(".settings-page")).toBeVisible();
  await page
    .getByRole("combobox", { name: "搜索引擎", exact: true })
    .selectOption("baidu");
  await page.getByRole("button", { name: "外观", exact: true }).click();
  await page
    .getByRole("switch", { name: "大号工作区名称", exact: true })
    .click();
  await expect(page.locator(".space-name")).toHaveCSS("font-size", "13px");
  await page
    .getByRole("combobox", { name: "每行常用网站", exact: true })
    .selectOption("2");
  expect(
    await page
      .locator(".favorites")
      .evaluate(
        (e) => getComputedStyle(e).gridTemplateColumns.split(" ").length,
      ),
  ).toBe(2);
  await expect(page.getByRole("switch", { name: "减少动态效果", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "动态效果设置", exact: true }).click();
  await expect(page.getByRole("heading", { name: "动态效果设置", exact: true })).toBeVisible();
  await page.getByRole("switch", { name: "减少动态效果", exact: true }).click();
  await expect(page.locator("html")).toHaveAttribute(
    "data-reduce-motion",
    "true",
  );
  await page.getByRole("button", { name: "外观", exact: true }).click();
  await page
    .getByRole("combobox", { name: "外观", exact: true })
    .selectOption("dark");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.getByRole("searchbox", { name: "查找设置" }).fill("自动填充");
  await expect(
    page.getByRole("switch", { name: "自动填充表单", exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole("combobox", { name: "搜索引擎", exact: true }),
  ).toHaveCount(0);
  await page.getByRole("searchbox", { name: "查找设置" }).fill("no-result-xyz");
  await expect(page.locator(".settings-empty")).toBeVisible();
  await page.getByRole("button", { name: "隐私", exact: true }).click();
  await expect(
    page.getByRole("tab", { name: "设置", exact: true }),
  ).toHaveAttribute("data-tooltip", "rove://settings/privacy");
  await chooseBrowserMenuItem(page, "设置");
  await expect(
    page.getByRole("tab", { name: "设置", exact: true }),
  ).toHaveCount(1);
  await expect(
    page.getByRole("switch", { name: "记录浏览历史", exact: true }),
  ).toBeVisible();
  await page.screenshot({ path: "test-results/settings-dark-privacy.png" });
  await page.keyboard.press("Control+t");
  await page.getByRole("combobox", { name: "搜索或输入地址", exact: true }).fill("独立搜索词");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("tab", { selected: true })).toHaveAttribute(
    "title",
    /baidu.com\/s\?wd=/,
  );
});

test("sidebar density updates row and tile spacing and survives a reload", async ({ page }) => {
  const density = page.getByRole("combobox", { name: "侧边栏紧凑程度", exact: true });
  const space = page.locator('.space-list[data-space-id="personal"]');
  const tab = space.locator(".tab-row").first();
  const newTab = space.locator(".new-tab");
  const favorites = page.locator(".sidebar .favorites");
  await expect(density).toHaveCount(0);
  await page.getByRole("button", { name: "外观", exact: true }).click();
  await expect(page.getByRole("tab", { name: "设置", exact: true })).toHaveAttribute("data-tooltip", "rove://settings/appearance");
  await expect(density).toHaveValue("standard");
  await expect(tab).toHaveCSS("height", "30px");
  await expect(favorites).toHaveCSS("gap", "6px");

  await density.selectOption("compact");
  await expect(tab).toHaveCSS("height", "26px");
  await expect(tab).toHaveCSS("margin-bottom", "1px");
  await expect(newTab).toHaveCSS("padding", "2px 3px");
  await expect(favorites).toHaveCSS("gap", "3px");

  const search = page.getByRole("searchbox", { name: "查找设置" });
  await search.fill("sidebar density");
  await expect(page.getByRole("region", { name: "侧边栏设置", exact: true }).locator("h3")).toHaveText(/外观\s*›\s*侧边栏设置/);
  await density.selectOption("comfortable");
  await expect(tab).toHaveCSS("height", "34px");
  await expect(tab).toHaveCSS("margin-bottom", "4px");
  await expect(newTab).toHaveCSS("padding", "6px 8px");
  await expect(favorites).toHaveCSS("gap", "9px");

  await page.reload();
  await expect(newTab).toHaveCSS("padding", "6px 8px");
  await chooseBrowserMenuItem(page, "设置");
  await page.getByRole("button", { name: "外观", exact: true }).click();
  await expect(density).toHaveValue("comfortable");
});

for (const motion of ["full", "system-reduced", "app-reduced"] as const) {
  test(`sidebar appearance changes with ${motion} motion`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: motion === "system-reduced" ? "reduce" : "no-preference" });
    if (motion === "app-reduced") {
      await page.getByRole("button", { name: "外观", exact: true }).click();
      await page.getByRole("button", { name: "动态效果设置", exact: true }).click();
      await page.getByRole("switch", { name: "减少动态效果", exact: true }).click();
    }
    await page.getByRole("button", { name: "外观", exact: true }).click();

    const samples = await page.evaluate(async () => {
      const sidebar = document.querySelector<HTMLElement>(".sidebar")!;
      const name = sidebar.querySelector<HTMLElement>(".space-name")!;
      const tab = sidebar.querySelector<HTMLElement>(".space-list .tab-row")!;
      const favorites = sidebar.querySelector<HTMLElement>(".favorites")!;
      const tile = favorites.querySelectorAll(".favorite-tile")[2]!;
      const list = sidebar.querySelector(".space-viewport")!;

      function select(id: string, value: string) {
        const control = document.querySelector<HTMLSelectElement>(`select[id^="setting-${id}-"]`)!;
        control.value = value;
        control.dispatchEvent(new Event("change", { bubbles: true }));
      }
      async function sample(change: () => void, targets: Element[], measure: () => number[]) {
        const before = measure();
        change();
        await new Promise<number>(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
        const animations = targets.flatMap(target => target.getAnimations());
        for (const animation of animations) {
          animation.pause();
          animation.currentTime = 50;
        }
        const midway = measure();
        for (const animation of animations) animation.finish();
        return { before, midway, after: measure() };
      }

      return [
        await sample(() => select("sidebar-density", "compact"), [sidebar],
          () => [tab.getBoundingClientRect().height, parseFloat(getComputedStyle(favorites).gap)]),
        await sample(() => document.querySelector<HTMLButtonElement>('button[id^="setting-names-"]')!.click(), [name],
          () => [parseFloat(getComputedStyle(name).fontSize)]),
        await sample(() => select("favorites", "2"), [favorites, tile],
          () => [tile.getBoundingClientRect().x, tile.getBoundingClientRect().y, tile.getBoundingClientRect().width,
            favorites.getBoundingClientRect().height, list.getBoundingClientRect().top]),
      ];
    });

    for (const { before, midway, after } of samples) {
      for (let i = 0; i < before.length; i++) {
        const start = before[i]!, end = after[i]!;
        expect(end).not.toBe(start);
        if (motion !== "full") expect(midway[i]).toBe(end);
        else {
          expect(midway[i]).toBeGreaterThan(Math.min(start, end));
          expect(midway[i]).toBeLessThan(Math.max(start, end));
        }
      }
    }
  });
}

test("the action toast follows the selected appearance and fades with reduced motion", async ({ page }) => {
  await page.getByRole("button", { name: "外观", exact: true }).click();
  await page.getByRole("button", { name: "动态效果设置", exact: true }).click();
  await page.getByRole("switch", { name: "减少动态效果", exact: true }).click();
  await page.getByRole("button", { name: "外观", exact: true }).click();
  await page.evaluate(() => {
    document.addEventListener("transitionrun", (event) => {
      const target = event.target;
      if (!(target instanceof HTMLElement)) return;
      const toast = target.closest<HTMLElement>(".action-toast");
      if (!toast || (target !== toast && !target.matches(".toast-surface"))) return;
      const motion = `${event.propertyName} ${getComputedStyle(target).transitionDuration}`;
      toast.dataset.motion = `${toast.dataset.motion ?? ""} ${motion}`.trim();
    });
    window.__ERA_RECEIVE__?.({ type: "toast", message: "已复制链接" });
  });
  const toast = page.locator(".action-toast");
  const surface = toast.locator(".toast-surface");
  await expect(surface).toHaveCSS("background-image", /linear-gradient.*rgb\(255, 255, 255\)/);
  await expect(surface.locator("svg")).toBeVisible();
  await expect(toast).toHaveAttribute("data-motion", "opacity 0.08s");
  await page.getByRole("combobox", { name: "外观", exact: true }).selectOption("dark");
  await expect(surface).toHaveCSS("background-image", /linear-gradient.*rgb\(52, 54, 60\)/);
});

test("custom engine validates its address and shortcut recording changes actual keys", async ({
  page,
}) => {
  await page
    .getByRole("combobox", { name: "搜索引擎", exact: true })
    .selectOption("custom");
  const template = page.getByRole("textbox", { name: "搜索地址", exact: true });
  await template.fill("javascript:%s");
  await template.press("Enter");
  await expect(page.getByRole("status")).toContainText("需要包含 %s");
  await template.fill("https://example.com/search?q=%s");
  await template.press("Enter");
  await page.getByRole("button", { name: "快捷键", exact: true }).click();
  await page
    .getByRole("button", { name: "修改快捷键：新建标签页", exact: true })
    .click();
  await page.keyboard.press("Control+Shift+y");
  await expect(
    page.getByRole("button", { name: "修改快捷键：新建标签页", exact: true }),
  ).toContainText("Ctrl + Shift + Y");
  await expect(
    page.locator('.space-list[data-space-id="personal"] .new-tab kbd'),
  ).toHaveText("Ctrl + Shift + Y");
  await page.keyboard.press("Control+Shift+y");
  await expect(page.getByRole("combobox")).toBeFocused();
  await page.getByRole("combobox").fill("a & b");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("tab", { selected: true })).toHaveAttribute(
    "title",
    "https://example.com/search?q=a%20%26%20b",
  );
  await page.keyboard.press("Control+Comma");
  await page
    .getByRole("button", { name: "修改快捷键：新建标签页", exact: true })
    .click();
  await page.keyboard.press("Control+l");
  await expect(page.getByRole("status")).toContainText("重复");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "恢复默认", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "修改快捷键：新建标签页", exact: true }),
  ).toContainText("Ctrl + T");
  await expect(
    page.locator('.space-list[data-space-id="personal"] .new-tab kbd'),
  ).toHaveText("Ctrl + T");
});

test("settings search highlights titles, descriptions and result paths without changing controls", async ({ page }) => {
  const search = page.getByRole("searchbox", { name: "查找设置" });
  const group = page.getByRole("region", { name: "自动填充", exact: true });
  await search.fill("自动填充");
  await expect(group.locator("h3")).toHaveText(/密码\s*›\s*自动填充/);
  await expect(group.locator("h3 mark")).toHaveText("自动填充");
  await expect(group.locator("label mark")).toHaveText("自动填充");
  const toggle = group.getByRole("switch", { name: "自动填充表单", exact: true });
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await expect(group.locator("label").filter({ hasText: "自动填充表单" })).toHaveText("自动填充表单");

  await search.fill("表单 登录");
  await expect(group.locator("label mark")).toHaveText("表单");
  await expect(group.locator(".setting-description p mark")).toHaveText(["表单", "登录"]);
  await search.fill("隐私");
  await expect(page.locator(".settings-result-pane mark")).toHaveText(["隐私", "隐私", "隐私"]);
  await search.fill("DNS over HTTPS");
  const secureDns = page.getByRole("switch", { name: "安全 DNS", exact: true });
  await expect(secureDns).toHaveAccessibleDescription(/使用系统 DNS.*重启 Rove 生效/);
  await expect(secureDns).toHaveAttribute("aria-checked", "true");
  await secureDns.press("Space");
  await expect(secureDns).toHaveAttribute("aria-checked", "false");
  await search.fill("WebRTC");
  const protection = page.getByRole("switch", { name: "WebRTC 地址保护", exact: true });
  await expect(protection).toHaveAccessibleDescription(/重启 Rove 生效/);
  await expect(protection).toHaveAttribute("aria-checked", "false");
  await protection.press("Space");
  await expect(protection).toHaveAttribute("aria-checked", "true");
  await search.press("Escape");
  await expect(search).toHaveValue("");
  await expect(page.locator(".settings-page mark")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "通用", exact: true })).toBeVisible();
});

test("shortcut search highlights normalized key names and overlapping words", async ({ page }) => {
  const search = page.getByRole("searchbox", { name: "查找设置" });
  await search.fill("ＣＴＲＬ 标签");
  const group = page.getByRole("region", { name: "快捷键列表" });
  await expect(group.locator(".setting-row")).toHaveCount(6);
  await expect(group.locator("kbd mark")).toHaveText(Array(6).fill("Ctrl"));
  await expect(group.locator("strong mark")).toHaveText(Array(6).fill("标签"));
  await search.fill("自动 自动填充");
  await expect(page.locator(".setting-description label mark")).toHaveText("自动填充");
  await search.fill("[.*+?]");
  await expect(page.locator(".settings-empty")).toBeVisible();
  await expect(page.locator(".settings-page mark")).toHaveCount(0);
});

test("workspace search preserves Unicode and renders user text safely", async ({ page }) => {
  await page.getByRole("button", { name: "工作区", exact: true }).click();
  await page.getByRole("button", { name: "新建工作区", exact: true }).click();
  const name = "Café Ｒｏｖｅ <b>.*</b> 👩‍💻";
  const dialog = page.getByRole("dialog", { name: "新建工作区", exact: true });
  await dialog.getByRole("textbox", { name: "工作区名称", exact: true }).fill(name);
  await dialog.getByRole("button", { name: "保存", exact: true }).click();
  const search = page.getByRole("searchbox", { name: "查找设置" });
  const group = page.getByRole("region", { name: "你的工作区", exact: true });
  await search.fill("cafe rove 👩");
  await expect(group.locator("strong")).toHaveText(name);
  await expect(group.locator("strong mark")).toHaveText(["Café", "Ｒｏｖｅ", "👩‍💻"]);
  await search.fill("<b>.*</b>");
  await expect(group.locator("strong mark")).toHaveText("<b>.*</b>");
  await expect(group.locator("strong b")).toHaveCount(0);
  await expect(group.getByRole("button", { name: `编辑 ${name}`, exact: true })).toBeVisible();
  await page.getByRole("button", { name: "通用", exact: true }).click();
  await expect(search).toHaveValue("");
  await expect(page.locator(".settings-page mark")).toHaveCount(0);
});

test("search highlights adapt to light, dark and narrow settings panes", async ({ page }) => {
  const search = page.getByRole("searchbox", { name: "查找设置" });
  await page.getByRole("button", { name: "外观", exact: true }).click();
  for (const theme of ["light", "dark"]) {
    await search.fill("");
    await page.getByRole("combobox", { name: "外观", exact: true }).selectOption(theme);
    await search.fill("自动填充");
    for (const width of [1280, 700, 480]) {
      await page.setViewportSize({ width, height: 640 });
      await expect(page.locator(".setting-description label mark")).toHaveText("自动填充");
      await expect.poll(() => page.locator(".settings-scroll").evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
      await page.screenshot({ path: `test-results/settings-search-${theme}-${width}.png` });
    }
  }
});

test("space editor creates and deletes a space in place with confirmation", async ({
  page,
}) => {
  await page.getByRole("button", { name: "工作区", exact: true }).click();
  await page.getByRole("button", { name: "新建工作区", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "新建工作区", exact: true });
  const trigger = dialog.getByRole("button", { name: "选择图标", exact: true });
  await trigger.click();
  await expect(dialog.locator(".color-wheel")).toBeVisible();
  await page.getByRole("dialog", { name: "选择图标" }).getByRole("button", { name: "书", exact: true }).click();
  await expect(trigger.locator(".kubai-icon-book")).toBeVisible();
  await dialog.getByRole("button", { name: "效果", exact: true }).click();
  await expect(dialog.getByRole("slider", { name: "清透", exact: true })).toBeVisible();
  await expect(dialog.getByText("磨砂", { exact: true })).toHaveCount(0);
  await dialog
    .getByRole("textbox", { name: "工作区名称", exact: true })
    .fill("研究");
  await dialog.getByRole("button", { name: "薄荷", exact: true }).click();
  await dialog.getByRole("button", { name: "保存", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "编辑 研究", exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole("tab", { name: "设置", exact: true }),
  ).toHaveAttribute("aria-selected", "true");
  await page.getByRole("button", { name: "删除 研究", exact: true }).click();
  await expect(page.getByRole("alertdialog")).toBeVisible();
  await page.getByRole("button", { name: "取消", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "编辑 研究", exact: true }),
  ).toBeVisible();
  await page.getByRole("button", { name: "删除 研究", exact: true }).click();
  await page.getByRole("button", { name: "删除工作区", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "编辑 研究", exact: true }),
  ).toHaveCount(0);
});

test("sidebar Space editor uses the shared form and preserves the theme on rename", async ({ page }) => {
  await page.locator(".sidebar-header .space-name").click();
  const dialog = page.locator(".sidebar").getByRole("dialog", { name: "编辑空间", exact: true });
  await expect(dialog.getByRole("heading", { name: "编辑 Space", exact: true })).toBeVisible();
  await expect(page.locator(".page-area")).toHaveAttribute("inert", "");
  await expect(page.locator(".page-area > .page-pane").first()).toBeVisible();
  const field = dialog.getByRole("textbox", { name: "工作区名称", exact: true });
  await expect(field).toBeFocused();
  const themeButton = dialog.getByRole("button", { name: "主题…", exact: true });
  const theme = page.getByRole("region", { name: "Space 主题", exact: true });
  await themeButton.click();
  await theme.getByRole("button", { name: "薄荷", exact: true }).click();
  await theme.getByRole("button", { name: "效果", exact: true }).click();
  const clear = theme.getByRole("slider", { name: "清透", exact: true });
  await expect(clear).toBeVisible();
  await expect(theme.getByText("磨砂", { exact: true })).toHaveCount(0);
  await clear.fill("0.7");
  await page.keyboard.press("Escape");
  await expect(theme).toHaveCount(0);
  await expect(themeButton).toBeFocused();
  await dialog.getByRole("button", { name: "完成", exact: true }).click();
  await expect(page.locator(".page-area")).not.toHaveAttribute("inert");
  await chooseBrowserMenuItem(page, "工作区 Personal");
  await field.fill("研究空间");
  await themeButton.click();
  await expect(clear).toHaveValue("0.7");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(page.locator(".sidebar-header .space-name")).toHaveText("研究空间");
});

test("about is a separate, searchable settings pane with both update channels", async ({ page }) => {
  const channel = page.getByRole("combobox", { name: "更新通道", exact: true });
  await expect(channel).toHaveCount(0);
  await page.getByRole("searchbox", { name: "查找设置" }).fill("更新通道");
  await page.getByRole("button", { name: /^关于 Rove.*更新通道/ }).click();
  await expect(page.getByRole("heading", { name: "关于 Rove" })).toBeVisible();
  await expect(page.getByRole("tab", { name: "设置", exact: true })).toHaveAttribute("data-tooltip", "rove://settings/about");
  await expect(channel).toHaveValue("preview");
  await expect(page.locator(".settings-page")).toContainText("GitHub");
  await channel.selectOption("canary");
  await expect(page.locator(".settings-page")).toContainText("main 分支的最新构建");
  await expect(page.locator(".settings-page")).toContainText("GitLab");
  await expect(page.getByRole("combobox", { name: "更新来源" }).locator("option")).toHaveText(["Google Drive", "GitLab"]);
  await page.getByRole("button", { name: "检查更新", exact: true }).click();
  await expect(page.locator(".settings-page")).toContainText("请在 Rove 桌面版中检查更新");
  await page.setViewportSize({ width: 480, height: 640 });
  expect(await page.locator(".settings-scroll").evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
});

test("Preview and Canary each remember a download source", async ({ page }) => {
  await page.getByRole("button", { name: "关于 Rove", exact: true }).click();
  const channel = page.getByRole("combobox", { name: "更新通道" });
  const source = page.getByRole("combobox", { name: "更新来源" });
  await expect(source.locator("option")).toHaveText(["GitHub", "Google Drive", "GitLab"]);
  await expect(source).toHaveValue("github");
  await source.selectOption("googleDrive");
  await channel.selectOption("canary");
  await expect(source.locator("option")).toHaveText(["Google Drive", "GitLab"]);
  await expect(source).toHaveValue("gitlab");
  await source.selectOption("googleDrive");
  await channel.selectOption("preview");
  await expect(source).toHaveValue("googleDrive");
  await channel.selectOption("canary");
  await expect(source).toHaveValue("googleDrive");
  await source.selectOption("gitlab");
  await channel.selectOption("preview");
  await expect(source).toHaveValue("googleDrive");
  await channel.selectOption("canary");
  await expect(source).toHaveValue("gitlab");
});

test("automatic updates can be disabled while manual checks and cancellation still work", async ({ page }) => {
  type UpdateWindow = Window & { updateCommands: Command[] };
  await page.addInitScript((settings: Settings) => {
    const w = window as UpdateWindow;
    w.__ERA_NATIVE__ = true;
    w.__ERA_INITIAL_STATE__ = {
      spaces: [{ id: "personal", name: "Personal", color: "sky" }],
      activeSpace: "personal", activeTab: "settings", settings,
      tabs: [{ id: "settings", spaceId: "personal", title: "设置", url: "rove://settings/about", pinned: false }],
      favorites: [], pins: [], theme: "light", sidebarCollapsed: false, closed: [],
    };
    w.updateCommands = [];
    w.ipc = { postMessage(text) { w.updateCommands.push(JSON.parse(text)); } };
  }, settingsFor({ autoCheckUpdates: false }));
  await page.reload();
  const toggle = page.getByRole("switch", { name: "自动检查更新" });
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  const commands = () => page.evaluate(() => (window as UpdateWindow).updateCommands.filter(c => c.type.startsWith("update")));
  expect(await commands()).toEqual([]);
  await toggle.click();
  expect(await page.evaluate(() => (window as UpdateWindow).updateCommands.find(c => c.type === "settingsUpdate")))
    .toMatchObject({ settings: { autoCheckUpdates: true } });
  const notice = page.locator(".update-notice");
  const check = page.getByRole("button", { name: "检查更新", exact: true });
  for (const phase of ["checking", "downloading", "ready"]) {
    await check.click();
    await page.evaluate(phase => window.__ERA_RECEIVE__?.({
      type: "updateStatus", phase, channel: "preview", message: phase, offerId: "verified",
    }), phase);
    if (phase === "ready") await page.getByRole("alertdialog").getByRole("button", { name: "稍后" }).click();
    await notice.getByRole("button", { name: "取消" }).click();
    await expect(notice).toHaveCount(0);
    await expect(check).toBeEnabled();
  }
  expect(await commands()).toEqual(Array(3).fill([{ type: "updateCheck" }, { type: "updateCancel" }]).flat());
});

test("an updater restart skips the automatic check but allows a manual retry", async ({ page }) => {
  type UpdateWindow = Window & { updateCommands: Command[] };
  await page.addInitScript((settings: Settings) => {
    const w = window as UpdateWindow;
    window.__ERA_NATIVE__ = true;
    window.__ERA_UPDATE_RESTART__ = true;
    window.__ERA_INITIAL_STATE__ = {
      spaces: [{ id: "personal", name: "Personal", color: "sky" }],
      activeSpace: "personal", activeTab: "settings", settings,
      tabs: [{ id: "settings", spaceId: "personal", title: "设置", url: "rove://settings/about", pinned: false }],
      favorites: [], pins: [], theme: "light", sidebarCollapsed: false, closed: [],
    };
    w.updateCommands = [];
    w.ipc = { postMessage(text) { w.updateCommands.push(JSON.parse(text)); } };
  }, settingsFor({ autoCheckUpdates: true }));
  const checks = () => page.evaluate(() => (window as UpdateWindow).updateCommands.filter(c => c.type === "updateCheck"));
  await page.reload();
  await expect(page.getByRole("switch", { name: "自动检查更新" })).toHaveAttribute("aria-checked", "true");
  expect(await checks()).toEqual([]);
  await page.getByRole("button", { name: "检查更新", exact: true }).click();
  expect(await checks()).toEqual([{ type: "updateCheck" }]);
});

test("startup update stays in the sidebar until restart is requested", async ({ page }) => {
  type StartupWindow = Window & { updateCommands: Command[] };
  await page.addInitScript(() => {
    const w = window as StartupWindow;
    w.__ERA_NATIVE__ = true;
    w.__ERA_INITIAL_STATE__ = {
      spaces: [{ id: "personal", name: "Personal", color: "sky" }],
      activeSpace: "personal", activeTab: "home",
      tabs: [{ id: "home", spaceId: "personal", title: "Home", url: "rove://newtab", pinned: false }],
      favorites: [], pins: [], theme: "light", sidebarCollapsed: false, closed: [],
    };
    w.updateCommands = [];
    w.ipc = { postMessage(text) { w.updateCommands.push(JSON.parse(text)); } };
  });
  await page.reload();
  const commands = () => page.evaluate(() => (window as StartupWindow).updateCommands.filter(c => c.type.startsWith("update")));
  await expect.poll(commands).toEqual([{ type: "updateCheck" }]);
  await page.evaluate(() => window.__ERA_RECEIVE__?.({
    type: "updateStatus", phase: "ready", channel: "preview", message: "更新已下载", offerId: "verified",
  }));
  const notice = page.locator(".sidebar .update-notice");
  await expect(notice).toContainText("重启以应用更新");
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  expect(await commands()).toEqual([{ type: "updateCheck" }]);
  await notice.getByRole("button", { name: "重启" }).click();
  expect(await commands()).toEqual([{ type: "updateCheck" }, { type: "updateInstall", offerId: "verified" }]);
});

test("sidebar briefly confirms that no update is available", async ({ page }) => {
  const status = (phase: string) => page.evaluate(phase => window.__ERA_RECEIVE__?.({
    type: "updateStatus", phase, channel: "preview", message: phase,
  }), phase);
  const notice = page.locator(".update-notice");
  await status("checking");
  await expect(notice.locator(".indeterminate")).toHaveCSS("animation-duration", "1.2s");
  // Freeze both the spinner and its dash at a known point in their cycles.
  const incoming = await notice.locator(".update-ring").evaluate(svg => {
    for (const animation of svg.getAnimations({ subtree: true })) {
      animation.pause();
      animation.currentTime = 680;
    }
    const style = getComputedStyle(svg.querySelector(".indeterminate")!);
    const span = (parseFloat(style.strokeDasharray) - parseFloat(style.strokeDashoffset)) / 100;
    const angle = 2 * Math.PI * (680 / 650 + span);
    return { x: 10 + 9 * Math.cos(angle), y: 10 + 9 * Math.sin(angle) };
  });
  await status("current");
  await expect(notice).toHaveText("已是最新版本");
  const tick = notice.locator(".update-ring.complete path");
  const frames = await tick.evaluate((path: SVGPathElement) => {
    const [draw] = path.getAnimations();
    draw.pause();
    const effect = draw.effect as KeyframeEffect;
    const duration = Number(effect.getTiming().duration);
    const positions = effect.getKeyframes().map(({ computedOffset }) => {
      draw.currentTime = duration * computedOffset;
      const style = getComputedStyle(path);
      const tail = -parseFloat(style.strokeDashoffset);
      const tip = tail + parseFloat(style.strokeDasharray);
      const { x, y } = path.getPointAtLength(tip);
      return { x, y, tail, tip, shape: style.d };
    });
    draw.finish();
    return positions;
  });
  expect(new Set(frames.map(frame => frame.shape)).size).toBe(1);
  expect(frames).toHaveLength(4);
  expect(frames[0].x).toBeCloseTo(incoming.x, 1);
  expect(frames[0].y).toBeCloseTo(incoming.y, 1);
  for (const [i, [x, y]] of [[3, 9], [8, 14], [17, 5]].entries()) {
    expect(frames[i + 1].tip).toBeGreaterThan(frames[i].tip);
    expect(frames[i + 1].x).toBeCloseTo(x, 1);
    expect(frames[i + 1].y).toBeCloseTo(y, 1);
  }
  expect(frames[2].tail).toBeCloseTo(frames[3].tail);
  await expect(tick).toHaveAttribute("d", "M3 9 L8 14 L17 5");
  const finalShape = await tick.evaluate(path => getComputedStyle(path).d);
  await expect(notice).toHaveCount(0);
  await status("checking");
  await expect(notice.locator(".indeterminate")).toBeVisible();
  await status("current");
  const interrupted = await tick.evaluateHandle(path => {
    const [draw] = path.getAnimations();
    draw.pause();
    return draw;
  });
  await status("checking");
  await expect(notice.locator(".indeterminate")).toBeVisible();
  await expect(tick).toHaveCount(0);
  expect(await interrupted.evaluate(draw => draw.playState)).toBe("idle");
  await interrupted.dispose();
  await page.emulateMedia({ reducedMotion: "reduce" });
  await status("checking");
  await expect(notice.locator(".indeterminate")).toBeVisible();
  await status("ahead");
  await expect(tick).toHaveCSS("d", finalShape);
  expect(await tick.evaluate(path => path.getAnimations().length)).toBe(0);
});

test("updates download first, then prompt once and require explicit restart confirmation", async ({ page }) => {
  type UpdateTestWindow = Window & { updateCommands: Command[] };
  await page.addInitScript(() => {
    const w = window as UpdateTestWindow;
    w.__ERA_NATIVE__ = true;
    w.__ERA_INITIAL_STATE__ = {
      spaces: [{ id: "personal", name: "Personal", color: "sky" }],
      activeSpace: "personal", activeTab: "settings",
      tabs: [{ id: "settings", spaceId: "personal", title: "设置", url: "rove://settings/about", pinned: false }],
      favorites: [], pins: [], theme: "dark", sidebarCollapsed: false, closed: [],
    };
    w.updateCommands = [];
    w.ipc = { postMessage(text) { w.updateCommands.push(JSON.parse(text)); } };
  });
  await page.reload();
  const offerId = "6c5f6e5b-3602-4dd7-bf84-e06d2a887a6c";
  const commands = () => page.evaluate(() => (window as UpdateTestWindow).updateCommands.filter((c) => c.type.startsWith("update")));
  const status = (phase: string, message: string) => page.evaluate(
    (event) => window.__ERA_RECEIVE__?.(event),
    { type: "updateStatus", phase, channel: "preview", message, version: "1.2.3", offerId },
  );
  const check = page.getByRole("button", { name: "检查更新", exact: true });
  const channel = page.getByRole("combobox", { name: "更新通道" });
  const source = page.getByRole("combobox", { name: "更新来源" });
  await expect(check).toBeVisible();
  expect(await commands()).toEqual([{ type: "updateCheck" }]);
  await status("checking", "正在检查更新…");
  const notice = page.locator(".update-notice");
  await expect(notice).toHaveText("正在检查更新…");
  const ring = notice.locator(".update-ring");
  const rotation = await ring.evaluateHandle(el => el.getAnimations()[0]);
  await expect(check).toBeDisabled();
  await expect(channel).toBeDisabled();
  await expect(source).toBeDisabled();
  const update = page.getByRole("button", { name: "更新并重启…", exact: true });
  const dialog = page.getByRole("alertdialog", { name: "更新并重启 Rove？" });
  await status("downloading", "正在下载并校验更新包（42%）。");
  await expect(notice).toContainText("42%");
  await expect(notice.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "42");
  expect(await ring.evaluate((el, spin) => !!spin && el.getAnimations()[0] === spin, rotation)).toBe(true);
  await expect(ring.locator("circle").last()).toHaveCSS("stroke-dashoffset", "58px");
  await expect(page.getByRole("status")).toHaveText("正在下载并校验更新包（42%）。");
  await expect(dialog).toHaveCount(0);
  await expect(update).toHaveCount(0);
  await expect(check).toBeDisabled();
  expect(await commands()).toEqual([{ type: "updateCheck" }]);

  await status("error", "更新包校验失败，已取消安装。");
  await expect(notice).toHaveCount(0);
  await expect(page.getByRole("status")).toHaveText("更新包校验失败，已取消安装。");
  await expect(dialog).toHaveCount(0);
  await expect(check).toBeEnabled();
  await expect(channel).toBeEnabled();
  await check.click();
  await status("downloading", "正在下载并校验更新包。");
  const ready = "更新已下载并校验，确认后重启安装。";
  await status("ready", ready);
  await expect(dialog).toContainText("1.2.3");
  const later = dialog.getByRole("button", { name: "稍后" });
  await expect(later).toBeFocused();
  await later.click();
  await expect(dialog).toHaveCount(0);
  await status("ready", ready);
  await expect(dialog).toHaveCount(0);
  await expect(update).toBeVisible();
  expect(await commands()).toEqual([{ type: "updateCheck" }, { type: "updateCheck" }]);

  await update.click();
  await dialog.getByRole("button", { name: "确认更新并重启" }).click();
  expect(await commands()).toEqual([{ type: "updateCheck" }, { type: "updateCheck" }, { type: "updateInstall", offerId }]);
  await status("installing", "正在准备安装更新。");
  await expect(dialog).toHaveCount(0);
  await expect(update).toHaveCount(0);
});

test("Canary keeps the manual Google Drive fallback when automatic download fails", async ({ page }) => {
  type CanaryWindow = Window & { updateCommands: Command[] };
  await page.addInitScript((settings) => {
    const w = window as CanaryWindow;
    w.__ERA_NATIVE__ = true;
    w.__ERA_INITIAL_STATE__ = {
      spaces: [{ id: "personal", name: "Personal", color: "sky" }],
      activeSpace: "personal", activeTab: "settings",
      tabs: [{ id: "settings", spaceId: "personal", title: "设置", url: "rove://settings/about", pinned: false }],
      favorites: [], pins: [], theme: "dark", sidebarCollapsed: false, closed: [], settings,
    };
    w.updateCommands = [];
    w.ipc = { postMessage(text) { w.updateCommands.push(JSON.parse(text)); } };
  }, settingsFor({ updateChannel: "canary" }));
  await page.reload();

  const offerId = "f38cd673-9ebf-4f4b-b2fa-ef0f28eb4882";
  const report = (phase: string, hasDriveDownload: boolean) => page.evaluate((payload) => window.__ERA_RECEIVE__?.(payload), {
    type: "updateStatus", channel: "canary", phase, version: "f99534f3", message: "Canary",
    offerId, hasDriveDownload,
  });
  const drive = page.getByRole("button", { name: "从 Google Drive 下载 ↗", exact: true });
  const restart = page.getByRole("button", { name: "更新并重启…", exact: true });
  const dialog = page.getByRole("alertdialog", { name: "更新并重启 Rove？" });
  await report("downloading", true);
  await expect(restart).toHaveCount(0);
  await expect(drive).toHaveCount(0);
  await report("error", true);
  await expect(drive).toBeVisible();
  await expect(restart).toHaveCount(0);
  await drive.click();
  await expect(dialog).toHaveCount(0);
  const commands = () => page.evaluate(() => (window as CanaryWindow).updateCommands.filter((c) => c.type.startsWith("update")));
  expect(await commands()).toEqual([{ type: "updateCheck" }, { type: "updateOpenDrive", offerId }]);
});

test("settings keep search aligned and visible while the content scrolls", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const nav = page.getByRole("navigation", { name: "设置分类" });
  await expect(nav.getByRole("button", { name: "通用" })).toHaveAttribute("aria-current", "page");
  const field = page.getByRole("searchbox", { name: "查找设置" });
  const group = page.getByRole("region", { name: "搜索", exact: true });
  await expect(group).toBeVisible();
  await expect.poll(() => group.evaluate((group) => {
    const search = group.closest(".settings-main")!.querySelector(".settings-search")!;
    const searchBox = search.getBoundingClientRect();
    const groupBox = group.getBoundingClientRect();
    return Math.max(Math.abs(searchBox.x - groupBox.x), Math.abs(searchBox.width - groupBox.width));
  })).toBeLessThan(1);
  const scroll = page.locator(".settings-scroll");
  await scroll.evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await expect.poll(() => scroll.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  await expect(field).toBeInViewport();
  await field.fill("自动填充");
  await expect(page.getByRole("heading", { name: "搜索结果" })).toBeVisible();
  await expect(scroll).toHaveJSProperty("scrollTop", 0);
});

test("settings adapt to narrow panes without horizontal overflow", async ({
  page,
}) => {
  for (const width of [1280, 900, 700, 360, 480]) {
    await page.setViewportSize({ width, height: 640 });
    await page.getByRole("button", { name: "通用", exact: true }).click();
    await expect(
      page.getByRole("combobox", { name: "搜索引擎", exact: true }),
    ).toBeVisible();
    expect(
      await page
        .locator(".settings-page")
        .evaluate((e) => e.scrollWidth <= e.clientWidth),
    ).toBe(true);
    expect(
      await page
        .locator(".settings-scroll")
        .evaluate((e) => e.scrollWidth <= e.clientWidth),
    ).toBe(true);
  }
  await page.screenshot({ path: "test-results/settings-narrow.png" });
});
