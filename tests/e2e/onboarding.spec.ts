import { chooseBrowserMenuItem } from "./browser-menu";
import { expect, test } from "@playwright/test";
import { ONBOARDING_PREVIEW_KEY } from "../../src/lib/onboarding";

async function expectTitleIcon(page: import("@playwright/test").Page, name: string) {
  const heading = page.getByRole("heading", { level: 1 });
  const icon = heading.locator(`svg.kubai-icon-${name}`);
  await expect(icon).toBeVisible();
  await expect(icon).toHaveAttribute("aria-hidden", "true");
  const iconBox = await icon.boundingBox();
  const titleBox = await heading.locator("span").boundingBox();
  expect(iconBox!.y + iconBox!.height).toBeLessThanOrEqual(titleBox!.y);
}

async function reachTabLayout(page: import("@playwright/test").Page) {
  await page.getByRole("button", { name: "开始设置", exact: true }).click();
  await page.getByRole("button", { name: "跳过", exact: true }).click();
  await expect(page.getByRole("region", { name: "编辑空间" })).toBeVisible();
  await page.getByRole("button", { name: "继续", exact: true }).click();
  await expect(page.getByRole("radiogroup", { name: "标签页布局" })).toBeVisible();
}

async function reachSites(page: import("@playwright/test").Page) {
  await reachTabLayout(page);
  await expect(page.getByRole("radio", { name: "垂直标签页" })).toBeInViewport({ ratio: 1 });
  await page.getByRole("button", { name: "继续", exact: true }).click();
  await expect(page.getByRole("radiogroup", { name: "默认搜索引擎" })).toBeVisible();
  await page.getByRole("button", { name: "继续", exact: true }).click();
}

test("tab layout follows keyboard selection, reload, back and completion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?onboarding");
  await reachTabLayout(page);
  const horizontal = page.getByRole("radio", { name: "水平标签页", exact: true });
  const vertical = page.getByRole("radio", { name: "垂直标签页", exact: true });
  const next = page.getByRole("button", { name: "继续", exact: true });
  await expectTitleIcon(page, "app-window");
  await expect(page.locator('.onboarding-progress [aria-current="step"]')).toHaveText("第 3 步，共 6 步");
  await expect(vertical).toBeChecked();
  await page.getByText("BETA", { exact: true }).click();
  await expect(horizontal).toBeChecked();
  await horizontal.press("ArrowRight");
  await expect(vertical).toBeChecked();
  await vertical.press("ArrowLeft");
  await page.reload();
  await expect(horizontal).toBeChecked();
  await next.click();
  await page.getByRole("button", { name: "返回", exact: true }).click();
  await expect(horizontal).toBeChecked();
  await next.click();
  await next.click();
  await expect(page.getByText(/把常用网站固定在顶部标签栏/)).toBeVisible();
  await page.getByRole("button", { name: "GitHub", exact: true }).click();
  await next.click();
  await next.click();
  await page.getByRole("button", { name: "开始使用", exact: true }).click();
  await expect(page.locator(".horizontal-bar .favorite-tile")).toHaveCount(1);
  await expect(page.locator(".sidebar-track, .library-panel")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "资料库" })).toHaveCount(0);
});

test("step icons play on entry and return while the previous page leaves focus", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  // Sample the short Kubai animation deterministically, even during a native build.
  const start = Date.now();
  await page.clock.install({ time: start });
  await page.clock.pauseAt(start + 1000);
  await page.goto("/?onboarding");
  const heading = page.getByRole("heading", { level: 1 });
  const icon = heading.locator(".kubai-icon-import");
  async function checkImportEntry() {
    await expect(heading).toBeFocused();
    const rest = await icon.innerHTML();
    await page.clock.runFor(350);
    expect(await icon.innerHTML()).not.toBe(rest);
    await page.clock.runFor(1000);
    expect(await icon.innerHTML()).toBe(rest);
  }
  await page.getByRole("button", { name: "开始设置" }).click();
  await checkImportEntry();
  await page.getByRole("button", { name: "跳过", exact: true }).click();
  await expect(heading.locator(".kubai-icon-palette")).toBeVisible();
  await page.keyboard.press("Escape");
  await checkImportEntry();
});

test("native import picker selects data, blocks busy navigation, and retries failures", async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as any;
    w.__ERA_NATIVE__ = true;
    w.__ERA_INITIAL_STATE__ = {
      spaces: [{ id: "personal", name: "Personal", color: "sky" }], activeSpace: "personal", activeTab: "start",
      tabs: [{ id: "start", spaceId: "personal", title: "New Tab", url: "era://newtab", pinned: false }],
      favorites: [], pins: [], theme: "light", sidebarCollapsed: false, borderless: true, closed: [],
      onboarding: { step: "bring", completed: false, imports: [] },
    };
    w.__importCommands = [];
    w.ipc = { postMessage(text: string) {
      const c = JSON.parse(text); w.__importCommands.push(c);
      if (c.type === "importScan") setTimeout(() => w.__ERA_RECEIVE__({ type: "importState", importBusy: false, importSources: [
        { id: "edge", browser: "Microsoft Edge", name: "Microsoft Edge · Work", bookmarks: true, history: true },
        { id: "firefox", browser: "Firefox", name: "Firefox · Personal", bookmarks: true, history: true },
      ] }), 0);
      if (c.type === "importRun" || c.type === "importPasswords") w.__ERA_RECEIVE__({ type: "importState", importBusy: true });
    } };
  });
  await page.goto("/");
  const openEdge = page.getByRole("button", { name: "打开 Edge 密码管理器" });
  await openEdge.click();
  expect(await page.evaluate(() => (window as any).__importCommands.filter((c: any) => c.type === "openEdgePasswords"))).toEqual([{ type: "openEdgePasswords" }]);
  await page.getByRole("checkbox", { name: /Firefox · Personal/ }).check();
  await page.getByRole("checkbox", { name: "历史记录", exact: true }).uncheck();
  await page.getByRole("button", { name: "导入所选数据", exact: true }).click();
  const importing = page.getByRole("button", { name: "正在导入，请稍候…", exact: true });
  await expect(importing).toBeDisabled();
  await expect(openEdge).toBeDisabled();
  await expect(importing.locator("svg")).toHaveCSS("animation-name", "reload-spin");
  await expect(page.getByRole("status").filter({ hasText: "正在导入，请稍候…" })).toBeAttached();
  await expect(page.getByRole("button", { name: "跳过", exact: true })).toBeDisabled();
  await expect(page.getByRole("button", { name: "返回", exact: true })).toBeDisabled();
  expect(await page.evaluate(() => (window as any).__importCommands.filter((c: any) => c.type === "importRun").at(-1).request)).toEqual({ sources: ["edge", "firefox"], bookmarks: true, history: false });
  await page.evaluate(() => {
    const w = window as any;
    const state = structuredClone(w.__ERA_INITIAL_STATE__);
    state.onboarding.imports = [{ id: "edge", name: "Edge", bookmarks: 3, history: 0, passwords: 0, skipped: 1, problems: ["历史数据库繁忙，请关闭原浏览器后重试"] }];
    w.__ERA_RECEIVE__({ type: "state", state });
    w.__ERA_RECEIVE__({ type: "importState", importBusy: false });
  });
  await expect(page.getByText(/已导入 3 个书签/)).toBeVisible();
  await expect(importing).toHaveCount(0);
  await expect(page.getByRole("button", { name: "继续", exact: true })).toBeEnabled();
  await page.setViewportSize({ width: 480, height: 400 });
  await expect(page.locator(".onboarding")).toHaveJSProperty("scrollWidth", 480);
  await page.getByRole("button", { name: "重试这个来源", exact: true }).click();
  expect(await page.evaluate(() => (window as any).__importCommands.filter((c: any) => c.type === "importRun").at(-1).request.sources)).toEqual(["edge"]);
  await page.evaluate(() => (window as any).__ERA_RECEIVE__({ type: "importState", importBusy: false }));
  const pageScroll = page.locator(".onboarding");
  const panel = page.locator(".onboarding-visual");
  await expect.poll(() => panel.evaluate(el => el.scrollTop)).toBeGreaterThan(0);
  await pageScroll.evaluate(el => { el.scrollTop = el.scrollHeight; });
  await expect(pageScroll).toHaveJSProperty("scrollTop", 0);
  await expect(page.getByRole("button", { name: "继续", exact: true })).toBeInViewport({ ratio: 1 });
  const footer = await page.locator(".onboarding-footer").boundingBox();
  const panelBox = await panel.boundingBox();
  expect(footer!.y).toBeGreaterThanOrEqual(panelBox!.y + panelBox!.height);
  await page.screenshot({ path: "test-results/import-small.png", animations: "disabled" });
});

test("handwritten hello opens setup, replays and keeps the start action available", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/?onboarding");
  const art = page.locator(".onboarding-greeting-art");
  const lastStroke = art.locator("path").last();
  const start = page.getByRole("button", { name: "开始设置", exact: true });
  await expect(start).toBeEnabled();
  await expect(lastStroke).toHaveCSS("visibility", "hidden");
  await expect(lastStroke).toHaveCSS("stroke-dashoffset", "0px");
  await expect(page.locator(".onboarding-flow")).toHaveCSS("background-image", /^radial-gradient\(/);
  const flow = page.locator(".onboarding-flow");
  await expect.poll(() => flow.evaluate(el => el.getAnimations({ subtree: true }).length)).toBeGreaterThan(0);
  const artBox = await art.boundingBox();
  const startBox = await start.boundingBox();
  expect(startBox!.y).toBeGreaterThan(artBox!.y + artBox!.height);
  await page.screenshot({ path: "test-results/onboarding-hello.png" });
  await page.getByRole("button", { name: "重播 hello 手写动画" }).click();
  await expect(lastStroke).toHaveCSS("visibility", "hidden");
  await start.click();
  await expectTitleIcon(page, "import");
  await page.getByRole("button", { name: "返回", exact: true }).click();
  await expect(start).toBeVisible();
});

test("completion reveals unique benefits in sequence and keeps the default choice on return", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/?onboarding");
  await reachSites(page);
  await page.getByRole("button", { name: "暂时跳过" }).click();
  const preference = page.getByRole("radio", { name: "设为默认" });
  await preference.check();
  await page.getByRole("button", { name: "继续" }).click();
  await page.mouse.move(0, 0);
  const complete = page.locator(".onboarding-complete");
  const title = complete.getByRole("heading", { name: "You're all set!" });
  await expect(title).toBeFocused();
  const benefits = complete.getByRole("listitem");
  await expect(benefits).toHaveCount(7);
  expect(new Set(await benefits.allTextContents()).size).toBe(7);
  const icons = benefits.locator("svg[aria-hidden=true]");
  expect(new Set(await icons.evaluateAll(nodes => nodes.map(node => node.getAttribute("class")))).size).toBe(7);
  const delays = await complete.locator("li, button").evaluateAll(nodes => nodes.map(node => {
    const style = getComputedStyle(node);
    return style.animationName === "onboarding-rise" ? parseFloat(style.animationDelay) : 0;
  }));
  expect(delays.every((delay, i) => delay > (delays[i - 1] ?? 0))).toBe(true);
  await expect(complete.getByRole("button", { name: "开始使用" })).toHaveCSS("opacity", "1");
  // Seek through a full cycle and into the next without waiting on wall-clock timers.
  const offsets = await title.locator("path").evaluate(path => {
    const [animation] = path.getAnimations();
    const { delay } = animation.effect!.getTiming();
    animation.pause();
    return [0, 270, 600, 1700, 2000, 2300, 2670, 3000].map(ms => {
      animation.currentTime = delay + ms;
      return parseFloat(getComputedStyle(path).strokeDashoffset);
    });
  });
  const [start, drawing, full, held, retracting, hidden, redrawing, restored] = offsets;
  expect([full, held, restored]).toEqual([0, 0, 0]);
  expect(start).toBeGreaterThanOrEqual(1);
  expect(hidden).toBeLessThanOrEqual(-1);
  // Negative offsets erase the left end first, leaving the upper-right tip visible.
  expect(retracting).toBeLessThan(0);
  expect(retracting).toBeGreaterThan(-1);
  for (const offset of [drawing, redrawing]) {
    expect(offset).toBeGreaterThan(0);
    expect(offset).toBeLessThan(1);
  }
  await page.screenshot({ path: "test-results/onboarding-complete.png" });
  await page.keyboard.press("Escape");
  await expect(preference).toBeChecked();
  await page.keyboard.press("Enter");
  await expect(title).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.locator(".sidebar")).toBeVisible();
});

test("the welcome surface shrinks as the browser enters, then releases native layout and settings", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.addInitScript(() => {
    const w = window as any;
    w.__ERA_NATIVE__ = true;
    w.__ERA_INITIAL_STATE__ = {
      spaces: [{ id: "personal", name: "Personal", color: "sky" }], activeSpace: "personal", activeTab: "start",
      tabs: [{ id: "start", spaceId: "personal", title: "New Tab", url: "era://newtab", pinned: false }],
      favorites: [], pins: [], theme: "light", sidebarCollapsed: false, borderless: true, closed: [],
      onboarding: { step: "ready", completed: false }, settings: { sidebarRight: true },
    };
    w.__handoff = [];
    w.ipc = { postMessage(text: string) {
      const { type } = JSON.parse(text);
      if (type === "onboardingAdvance") {
        const state = structuredClone(w.__ERA_INITIAL_STATE__);
        state.onboarding.completed = true;
        queueMicrotask(() => w.__ERA_RECEIVE__({ type: "state", state }));
      }
      if (type === "layout" || type === "systemSettings") w.__handoff.push(type);
    } };
  });
  await page.goto("/");
  await page.getByRole("radio", { name: "设为默认", exact: true }).check();
  await page.getByRole("button", { name: "继续" }).click();
  const finish = page.getByRole("button", { name: "开始使用", exact: true });
  await expect(finish).toHaveCSS("opacity", "1");
  const motion = await finish.evaluate(async button => {
    (button as HTMLButtonElement).click();
    await new Promise(requestAnimationFrame);
    const effects = (selector: string) => document.querySelector(selector)!.getAnimations()
      .map(animation => animation.effect as KeyframeEffect);
    const frames = (selector: string) => effects(selector).flatMap(effect => effect.getKeyframes());
    const delay = (el: Element) => el.getAnimations().find(a =>
      (a.effect as KeyframeEffect).getKeyframes().some(frame => frame.scale))?.effect?.getTiming().delay;
    return {
      inert: document.querySelector<HTMLElement>(".onboarding-stage")?.inert,
      shrinking: frames(".onboarding").some(frame => String(frame.transform).includes("scale(")),
      slide: frames(".sidebar").find(frame => frame.translate)?.translate,
      fade: frames(".browser-toolbar").map(frame => Number(frame.opacity)),
      delays: [...document.querySelectorAll(".browser-navigation button, .address-bar")].map(delay),
      commands: [...(window as any).__handoff],
    };
  });
  expect(motion.inert && motion.shrinking).toBe(true);
  expect(motion.slide).toMatch(/^100%/);
  expect(motion.fade).toEqual([0, 1]);
  expect(motion.delays.length).toBeGreaterThan(1);
  expect(motion.delays.every((delay, i) => delay! > (motion.delays[i - 1] ?? 0))).toBe(true);
  expect(motion.commands).toEqual([]);
  await expect(page.locator(".onboarding-stage")).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => (window as any).__handoff)).toContain("systemSettings");
  const commands: string[] = await page.evaluate(() => (window as any).__handoff);
  expect(commands[0]).toBe("layout");
  expect(commands.filter(type => type === "systemSettings")).toHaveLength(1);
  await expect(page.locator(".sidebar")).toHaveCSS("translate", "none");
});

test("sidebar and home items spring in, resizing settles the browser without expanding a collapsed sidebar", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/?onboarding");
  await page.getByRole("button", { name: "开始设置" }).click();
  await expect(page.getByRole("button", { name: "跳过", exact: true })).toBeVisible();
  const state = await page.evaluate(key => JSON.parse(localStorage.getItem(key)!), ONBOARDING_PREVIEW_KEY);
  state.onboarding.step = "ready";
  state.favorites = ["github", "google", "youtube"].map(id => ({ id, title: id, url: `https://${id}.com` }));
  for (const collapsed of [false, true]) {
    state.sidebarCollapsed = collapsed;
    await page.evaluate(([key, value]) => localStorage.setItem(key, value), [ONBOARDING_PREVIEW_KEY, JSON.stringify(state)]);
    await page.reload();
    await page.getByRole("button", { name: "继续", exact: true }).click();
    const finish = page.getByRole("button", { name: "开始使用", exact: true });
    await expect(finish).toHaveCSS("opacity", "1");
    const entry = await finish.evaluate(async button => {
      (button as HTMLButtonElement).click();
      await new Promise(requestAnimationFrame);
      const animations = (selector: string) => document.querySelector(selector)!.getAnimations();
      const slide = animations(".sidebar").flatMap(a => (a.effect as KeyframeEffect).getKeyframes()).find(k => k.translate);
      const springDelay = (el: Element) => el.getAnimations().find(a =>
        (a.effect as KeyframeEffect).getKeyframes().some(k => k.scale))?.effect?.getTiming().delay;
      const items = document.querySelectorAll(
        ".sidebar .browser-menu-trigger, .sidebar .space-name, .sidebar .favorite-tile, " +
        ".space-list:not([inert]) :is(.section-label, .new-tab, .tab-row), .workspace-switcher :is(.sidebar-action, .space-switch)",
      );
      return { from: slide?.translate, delays: [...items].map(springDelay),
        tiles: [...document.querySelectorAll(".sidebar .favorite-tile")].filter(el => springDelay(el) !== undefined).length,
        widgets: [...document.querySelectorAll(".nt-home .nt-widget")].filter(el => springDelay(el) !== undefined).length };
    });
    if (collapsed) expect(entry.from).toBeUndefined();
    else {
      expect(entry.from).toMatch(/^-100%/);
      expect(entry.delays[0]).toBeGreaterThanOrEqual(200);
      for (let i = 1; i < entry.delays.length; i++) {
        expect(entry.delays[i]! - entry.delays[i - 1]!).toBeGreaterThanOrEqual(80);
      }
    }
    expect(entry.tiles).toBe(collapsed ? 0 : 3);
    expect(entry.widgets).toBeGreaterThan(0);
    await page.setViewportSize({ width: collapsed ? 1100 : 1200, height: 800 });
    await expect(page.locator(".onboarding-stage")).toHaveCount(0);
    await expect(page.locator(".sidebar-track")).toHaveJSProperty("inert", collapsed);
    await expect(page.locator(".browser-toolbar")).toHaveCSS("opacity", "1");
    await expect(page.locator(".address-bar")).toHaveCSS("scale", "none");
  }
});

test("space editor and search choices persist through reload and completion", async ({ page }) => {
  await page.goto("/?onboarding");
  await expect(page.getByRole("heading", { name: "欢迎使用 Rove", exact: true })).toBeFocused();
  const shell = page.locator(".browser-shell");
  const flow = page.locator(".onboarding-flow");
  const initialFlow = await flow.evaluate(el => getComputedStyle(el).backgroundImage);
  const defaultColor = "rgb(212, 228, 251)";
  await expect(shell).toHaveCSS("background-color", defaultColor);
  await expect(page.locator(".sidebar")).toHaveCount(0);
  await page.keyboard.press("Control+t");
  await expect(page.getByRole("combobox")).toHaveCount(0);
  await page.keyboard.press("Enter");
  await expect(page.getByText("浏览器预览无法读取本机数据。请在 Rove 桌面版中导入。")).toBeVisible();
  await expectTitleIcon(page, "import");
  await page.locator(".import-options summary").click();
  await expect(page.getByRole("button", { name: "导入密码文件…" })).toBeDisabled();
  await page.screenshot({ path: "test-results/onboarding-bring.png", animations: "disabled" });
  await page.getByRole("button", { name: "跳过", exact: true }).click();
  const editor = page.getByRole("region", { name: "编辑空间" });
  await expectTitleIcon(page, "palette");
  await editor.getByRole("textbox", { name: "工作区名称" }).fill("我的空间");
  await editor.getByRole("button", { name: "选择图标", exact: true }).click();
  await page.getByRole("dialog", { name: "选择图标" }).getByRole("button", { name: "无图标", exact: true }).click();
  await editor.getByRole("slider", { name: "明暗", exact: true }).evaluate((input: HTMLInputElement) => {
    input.value = "0.6";
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await expect(shell).not.toHaveCSS("background-color", defaultColor);
  await editor.getByRole("button", { name: "烟雾", exact: true }).click();
  await expect(shell).toHaveCSS("background-color", "rgb(59, 59, 59)");
  const swatch = editor.getByRole("button", { name: "深红", exact: true });
  await swatch.click();
  await expect(swatch).toHaveAttribute("aria-pressed", "true");
  await expect(flow).not.toHaveCSS("background-image", initialFlow);
  await expect(shell).toHaveCSS("background-image", /^linear-gradient\(/);
  await page.screenshot({ path: "test-results/onboarding-spaces.png", animations: "disabled" });
  const background = await shell.evaluate(el => getComputedStyle(el).backgroundImage);
  await expect(page.locator(".onboarding-visual-spaces")).toHaveCSS("background-image", background);
  await page.reload();
  await expect(editor.getByRole("textbox", { name: "工作区名称" })).toHaveValue("我的空间");
  await expect(swatch).toHaveAttribute("aria-pressed", "true");
  await expect(shell).toHaveCSS("background-image", background);
  await page.getByRole("button", { name: "继续", exact: true }).click();
  await expect(page.getByRole("radio", { name: "垂直标签页" })).toBeChecked();
  await page.getByRole("button", { name: "继续", exact: true }).click();
  await page.getByRole("radio", { name: "Bing", exact: true }).check();
  await page.reload();
  await expect(page.getByRole("radio", { name: "Bing", exact: true })).toBeChecked();
  await expectTitleIcon(page, "search");
  await page.screenshot({ path: "test-results/onboarding-search.png", animations: "disabled" });
  await page.getByRole("button", { name: "继续", exact: true }).click();
  const sites = page.getByRole("group", { name: "选择常用网站" });
  await expectTitleIcon(page, "pin");
  for (const name of ["Gmail", "Calendar", "YouTube", "Drive", "Notion", "ChatGPT", "Claude", "Spotify", "GitHub"])
    await sites.getByRole("button", { name, exact: true }).click();
  await expect(page.getByText("最多置顶 8 个网站，请先取消一个已选网站。")).toBeVisible();
  await expect(sites.getByRole("button", { pressed: true })).toHaveCount(8);
  await sites.getByRole("button", { name: "Calendar", exact: true }).click();
  await sites.getByRole("button", { name: "GitHub", exact: true }).click();
  await page.screenshot({ path: "test-results/onboarding-sites.png", animations: "disabled" });
  await page.getByRole("button", { name: "继续", exact: true }).click();
  await expect(page.getByRole("radiogroup", { name: "默认浏览器偏好" })).toBeVisible();
  await page.reload();
  await expect(page.getByRole("radiogroup", { name: "默认浏览器偏好" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(sites.getByRole("button", { pressed: true })).toHaveCount(8);
  await expect(sites.getByRole("button", { name: "GitHub", exact: true })).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: "继续", exact: true }).click();
  await expect(page.getByRole("button", { name: "暂时跳过", exact: true })).toHaveCount(0);
  await page.getByRole("radio", { name: "暂时不用", exact: true }).check();
  await expectTitleIcon(page, "globe-check");
  await page.screenshot({ path: "test-results/onboarding-ready.png", animations: "disabled" });
  await page.getByRole("button", { name: "继续", exact: true }).click();
  await page.getByRole("button", { name: "开始使用", exact: true }).click();
  await expect(shell).toHaveCSS("background-image", background);
  await expect(page.locator(".onboarding")).toHaveCount(0);
  await expect(page.locator(".sidebar")).toBeVisible();
  await expect(page.locator(".favorites .favorite-tile")).toHaveCount(8);
  await page.reload();
  await expect(page.locator(".onboarding")).toHaveCount(0);
  await chooseBrowserMenuItem(page, "设置");
  await expect(page.getByRole("combobox", { name: "搜索引擎", exact: true })).toHaveValue("bing");
  // Embedded behavior must not change the same editor's normal popover mode.
  await page.locator(".sidebar-header .space-name").click();
  await expect(page.getByRole("dialog", { name: "编辑空间" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "编辑空间" })).toHaveCount(0);
});

test("skip discards uncommitted picks and small windows keep actions reachable", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 480, height: 400 });
  await page.goto("/?onboarding");
  const art = page.locator(".onboarding-greeting-art");
  await expect(art).toBeInViewport({ ratio: 1 });
  await expect(art.locator("path").last()).toHaveCSS("stroke-dashoffset", "0px");
  await expect(page.getByRole("button", { name: "开始设置" })).toBeInViewport({ ratio: 1 });
  expect(await page.locator(".onboarding-flow").evaluate(el => el.getAnimations({ subtree: true }).length)).toBe(0);
  await page.getByRole("button", { name: "重播 hello 手写动画" }).click();
  await expect(art.locator("path").last()).toHaveCSS("stroke-dashoffset", "0px");
  await reachSites(page);
  await page.getByRole("button", { name: "GitHub", exact: true }).click();
  await page.getByRole("button", { name: "暂时跳过", exact: true }).click();
  await page.getByRole("button", { name: "返回", exact: true }).click();
  await expect(page.getByRole("button", { name: "GitHub", exact: true })).toHaveAttribute("aria-pressed", "false");
  await page.screenshot({ path: "test-results/onboarding-small.png", animations: "disabled" });
  await expect(page.locator(".onboarding")).toHaveJSProperty("scrollWidth", 480);
  await page.getByRole("button", { name: "继续", exact: true }).click();
  await page.getByRole("radio", { name: "暂时不用", exact: true }).check();
  await page.getByRole("button", { name: "继续", exact: true }).click();
  const finish = page.getByRole("button", { name: "开始使用", exact: true });
  await expect(finish).toBeInViewport({ ratio: 1 });
  expect(await page.locator(".onboarding-complete").evaluate(el => el.getAnimations({ subtree: true }).length)).toBe(0);
  await page.screenshot({ path: "test-results/onboarding-complete-small.png" });
  await finish.click();
  expect(await page.locator(".onboarding-stage").count()).toBe(0);
  expect(await page.locator(".sidebar").evaluate(el => el.getAnimations().length)).toBe(0);
  await expect(page.locator(".sidebar")).toBeVisible();
  await expect(page.locator(".favorites .favorite-tile")).toHaveCount(0);
});

test("existing sessions reopen the welcome without losing tabs or custom search", async ({ page }) => {
  await page.goto("/");
  await chooseBrowserMenuItem(page, "设置");
  await page.getByRole("button", { name: "外观", exact: true }).click();
  await page.getByRole("combobox", { name: "外观", exact: true }).selectOption("dark");
  await page.getByRole("button", { name: "通用", exact: true }).click();
  await page.getByRole("combobox", { name: "搜索引擎", exact: true }).selectOption("baidu");
  const originalTabs = await page.getByRole("tab").count();
  await page.getByRole("button", { name: "打开欢迎引导", exact: true }).click();
  await page.getByRole("button", { name: "开始设置", exact: true }).click();
  await page.screenshot({ path: "test-results/onboarding-dark.png", animations: "disabled" });
  await page.getByRole("button", { name: "跳过", exact: true }).click();
  await page.getByRole("button", { name: "继续", exact: true }).click();
  await expect(page.getByRole("radio", { name: "垂直标签页" })).toBeChecked();
  await page.getByRole("button", { name: "继续", exact: true }).click();
  await expect(page.getByText("已保留你在设置中选择的搜索引擎。")).toBeVisible();
  await page.getByRole("button", { name: "继续", exact: true }).click();
  await page.getByRole("button", { name: "暂时跳过", exact: true }).click();
  await page.getByRole("radio", { name: "暂时不用", exact: true }).check();
  await page.getByRole("button", { name: "继续", exact: true }).click();
  await page.mouse.move(0, 0);
  await expect(page.locator(".onboarding-finish")).toHaveCSS("opacity", "1");
  await page.screenshot({ path: "test-results/onboarding-complete-dark.png", animations: "disabled" });
  await page.getByRole("button", { name: "开始使用", exact: true }).click();
  await expect(page.getByRole("tab")).toHaveCount(originalTabs);
  await expect(page.locator(".favorites .favorite-tile")).toHaveCount(8);
  await chooseBrowserMenuItem(page, "设置");
  await page.getByRole("button", { name: "通用", exact: true }).click();
  await expect(page.getByRole("combobox", { name: "搜索引擎", exact: true })).toHaveValue("baidu");
});
