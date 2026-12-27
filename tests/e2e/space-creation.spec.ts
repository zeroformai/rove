import { expect, test, type Page } from "@playwright/test";
import { initialState } from "../../src/lib/preview";
import { browserMenuTrigger, chooseBrowserMenuItem, openBrowserMenu } from "./browser-menu";

async function openCreation(page: Page) {
  await openBrowserMenu(page);
  await page.getByRole("menuitem", { name: "新建 Space", exact: true }).click();
  await expect(page.getByRole("heading", { name: "创建 Space", exact: true })).toBeVisible();
}

test.beforeEach(async ({ page }) => {
  await page.route("**/favicon.ico", route => route.abort());
  await page.goto("/");
});

test("the footer keeps the Library separate and the browser menu supports keyboard and outside dismissal", async ({ page }) => {
  const trigger = browserMenuTrigger(page);
  const footer = page.locator(".workspace-switcher");
  await expect(footer.getByRole("button")).toHaveCount(2);
  await expect(footer.getByRole("button", { name: "资料库" })).toBeVisible();
  const name = trigger.locator(".app-name");
  await expect(name).toHaveText("Rove");
  const logo = trigger.locator(".app-logo");
  await expect(logo).toHaveCSS("mask-image", /rove\.svg|data:image\/svg\+xml/);
  await expect(logo).toHaveCSS("background-color", await name.evaluate(el => getComputedStyle(el).color));
  const menu = await openBrowserMenu(page);
  await expect(logo).toHaveCSS("background-color", await name.evaluate(el => getComputedStyle(el).color));
  await expect(menu.getByRole("group", { name: "新建" }).getByRole("menuitem")).toHaveCount(3);
  await expect(menu.getByRole("menuitem", { name: "下载", exact: true })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "设置", exact: true })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "新建分屏", exact: true })).toBeDisabled();
  await expect(trigger).toHaveAttribute("aria-expanded", "true");
  await expect(menu.getByRole("menuitem", { name: "新建标签页", exact: true })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("menuitem", { name: "新建 Space", exact: true })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("menuitem", { name: "历史记录", exact: true })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("menuitem", { name: "下载", exact: true })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(trigger).toBeFocused();
  await trigger.click();
  await page.mouse.click(450, 80);
  await expect(menu).toHaveCount(0);
  await trigger.click();
  const bounds = (await trigger.boundingBox())!;
  await page.mouse.click(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
  await expect(menu).toHaveCount(0);
});

test("the footer plus opens Space creation without resetting a draft", async ({ page }) => {
  const add = page.locator(".workspace-switcher").getByRole("button", { name: "新建 Space" });
  await add.click();
  await expect(page.getByRole("heading", { name: "创建 Space" })).toBeVisible();
  await expect(add).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(add).toBeEnabled();
});

test("the Rove menu opens below the title as a borderless rounded rectangle", async ({ page }) => {
  const trigger = browserMenuTrigger(page);
  const menu = await openBrowserMenu(page);
  const anchor = (await trigger.boundingBox())!;
  const box = (await menu.boundingBox())!;
  expect(box.y).toBeGreaterThanOrEqual(anchor.y + anchor.height);
  expect(box.x).toBeLessThan(anchor.x + anchor.width);
  await expect(menu).toHaveCSS("border-radius", "10px");
  await expect(menu).toHaveCSS("border-width", "0px");
  expect(await menu.evaluate(element => getComputedStyle(element, "::after").content)).toBe("none");
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await trigger.press("ArrowDown");
  await expect(menu).toHaveCSS("transform", "none");
});

test("creation owns a separate page, validates the name and cancels without changes", async ({ page }) => {
  await page.getByRole("tab", { name: "Wikipedia", exact: true }).click();
  const oldColor = await page.locator("html").getAttribute("data-color");
  const oldTabs = await page.getByRole("tab").count();
  await openCreation(page);
  await expect(page.locator(".space-form")).toHaveCount(1);
  await expect(page.getByRole("dialog", { name: "工作区与外观" })).toHaveCount(0);
  await expect(page.locator(".page-area")).toHaveAttribute("inert", "");
  await expect(page.locator(".preview-page")).toBeHidden();
  const field = page.getByRole("textbox", { name: "工作区名称", exact: true });
  const submit = page.getByRole("button", { name: "创建 Space", exact: true });
  await expect(field).toBeFocused();
  await expect(submit).toBeDisabled();
  await field.fill("   ");
  await expect(submit).toBeDisabled();
  await field.fill("未保存的空间");
  await page.getByRole("button", { name: "主题…", exact: true }).click();
  await page.getByRole("button", { name: "薄荷", exact: true }).click();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("region", { name: "Space 主题" })).toHaveCount(0);
  await expect(field).toHaveValue("未保存的空间");
  await page.getByRole("button", { name: "取消", exact: true }).click();
  await expect(page.locator(".space-form")).toHaveCount(0);
  await expect(page.locator(".sidebar-header .space-name")).toHaveText("Personal");
  await expect(page.locator("html")).toHaveAttribute("data-color", oldColor!);
  await expect(page.getByRole("tab", { name: "Wikipedia", exact: true })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("tab")).toHaveCount(oldTabs);
});

test("the icon bubble anchors to the trigger without shifting the form and uses the shared motion", async ({ page }) => {
  await openCreation(page);
  const trigger = page.locator(".space-icon-trigger");
  const theme = page.locator(".space-theme-button");
  const layer = page.locator(".space-icon-layer");
  const search = page.getByRole("textbox", { name: "搜索图标或输入表情" });
  await expect(trigger).toBeVisible();
  const motion = await trigger.evaluate(async button => {
    const theme = document.querySelector(".space-theme-button")!;
    const before = theme.getBoundingClientRect().y;
    (button as HTMLElement).click();
    await Promise.resolve();
    const style = getComputedStyle(document.querySelector(".space-icon-layer .bubble-surface")!);
    return [style.transitionDuration, style.transitionTimingFunction, theme.getBoundingClientRect().y - before];
  });
  expect(motion).toEqual(["0.26s", "cubic-bezier(0.16, 1.6, 0.3, 1)", 0]);
  await expect(search).toBeFocused();
  await expect(theme).toBeVisible();
  await search.fill("工作");
  await page.keyboard.press("Escape");
  await expect(search).toHaveValue("");
  await page.keyboard.press("Escape");
  await expect(trigger).toBeFocused();
  await expect(layer).toHaveCount(0);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await trigger.click();
  await expect(layer.locator(".bubble-surface")).toHaveCSS("transform", "none");
  await page.setViewportSize({ width: 480, height: 400 });
  await expect.poll(() => layer.evaluate(el => {
    const rect = el.getBoundingClientRect();
    const anchor = document.querySelector(".space-icon-trigger")!.getBoundingClientRect();
    const tip = parseFloat(getComputedStyle(el).getPropertyValue("--bubble-tip"));
    return rect.bottom <= innerHeight && rect.right <= innerWidth &&
      Math.abs(rect.left + tip - anchor.left - anchor.width / 2) < 1;
  })).toBe(true);
  await page.locator(".space-name-input input").click();
  await expect(layer).toHaveCount(0);
  await expect(trigger).toHaveAttribute("aria-expanded", "false");
});

test("creates and activates one Space with its name, icon and draft theme", async ({ page }) => {
  await openCreation(page);
  await page.getByRole("textbox", { name: "工作区名称", exact: true }).fill("  研究空间  ");
  await page.getByRole("button", { name: "选择图标", exact: true }).click();
  const grid = page.getByRole("dialog", { name: "选择图标" }).locator(".icon-grid");
  await expect(grid.locator("svg.kubai-icon")).toHaveCount(47);
  await expect(grid.locator(".space-emoji")).toHaveCount(0);
  const book = grid.getByRole("button", { name: "书", exact: true });
  const svg = book.locator("svg.kubai-icon-book");
  const rest = await svg.innerHTML();
  await book.hover();
  await expect.poll(() => svg.innerHTML()).not.toBe(rest);
  await book.click();
  await page.getByRole("button", { name: "主题…", exact: true }).click();
  await page.getByRole("button", { name: "薄荷", exact: true }).click();
  const previewFrame = await page.locator(".browser-shell").getAttribute("style");
  await page.getByRole("button", { name: "关闭主题", exact: true }).click();
  await page.getByRole("button", { name: "创建 Space", exact: true }).click();
  await expect(page.locator(".space-form")).toHaveCount(0);
  await expect(page.locator(".sidebar-header .space-name")).toHaveText("研究空间");
  await expect(page.locator(".sidebar-header .space-name .kubai-icon-book")).toBeVisible();
  await expect(page.locator(".browser-shell")).toHaveAttribute("style", previewFrame!);
  await expect(page.locator(".page-area")).not.toHaveAttribute("inert");
  await expect(page.getByRole("tab", { name: "New Tab", exact: true })).toBeVisible();
  const menu = await openBrowserMenu(page);
  await expect(menu.getByRole("group", { name: "工作区", exact: true }).getByRole("menuitem")).toHaveCount(4);
  await expect(menu.getByRole("menuitem", { name: "工作区 研究空间", exact: true })).toHaveAttribute("aria-current", "true");
  await expect(menu.locator(".kubai-icon-book")).toBeVisible();
  await menu.getByRole("menuitem", { name: "工作区 Personal", exact: true }).click();
  await expect(page.locator("html")).toHaveAttribute("data-color", "sky");
  await chooseBrowserMenuItem(page, "工作区 研究空间");
  await expect(page.locator(".browser-shell")).toHaveAttribute("style", previewFrame!);
});

test("edits a legacy emoji, searches presets and clears the selected icon", async ({ page }) => {
  const state = initialState();
  state.spaces[0]!.icon = "🚀";
  state.settings!.reduceMotion = true;
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
  const header = page.locator(".sidebar-header .space-name");
  await expect(header.locator(".space-emoji")).toHaveText("🚀");
  await header.click();
  const trigger = page.getByRole("button", { name: "选择图标", exact: true });
  await trigger.click();
  const search = page.getByRole("textbox", { name: "搜索图标或输入表情" });
  await search.fill("工作");
  await expect(page.locator(".icon-grid .kubai-icon-briefcase")).toBeVisible();
  await search.press("Enter");
  const selected = trigger.locator(".kubai-icon-briefcase");
  await expect(selected).toBeVisible();
  await trigger.click();
  await expect(search).toHaveValue("");
  const briefcase = page.getByRole("button", { name: "公文包", exact: true });
  await expect(briefcase).toHaveAttribute("aria-pressed", "true");
  const glyph = briefcase.locator("svg.kubai-icon-briefcase");
  const still = await glyph.innerHTML();
  await briefcase.hover();
  await page.evaluate(() => new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
  expect(await glyph.innerHTML()).toBe(still);
  await briefcase.click();
  await expect(trigger.locator(".space-glyph")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(header).toHaveText("Personal");
  await expect(header.locator(".space-glyph")).toHaveCount(0);
});

test("new tab and split menu actions use the existing browser flows", async ({ page }) => {
  await openBrowserMenu(page);
  await page.getByRole("menuitem", { name: "新建标签页", exact: true }).click();
  await expect(page.getByRole("combobox")).toBeFocused();
  await page.keyboard.press("Escape");
  await page.getByRole("tab", { name: "GitHub", exact: true }).click();
  await page.getByRole("tab", { name: "Wikipedia", exact: true }).click();
  await openBrowserMenu(page);
  await expect(page.getByRole("menuitem", { name: "新建分屏", exact: true })).toBeEnabled();
  await page.getByRole("menuitem", { name: "新建分屏", exact: true }).click();
  await expect(page.locator(".page-pane")).toHaveCount(2);
});

test("command action opens the creation page and Enter submits the name", async ({ page }) => {
  await page.keyboard.press("Control+t");
  await page.getByRole("combobox").fill("new space");
  await page.keyboard.press("Enter");
  await expect(page.locator(".space-form")).toBeVisible();
  await page.getByRole("textbox", { name: "工作区名称", exact: true }).fill("写作");
  await page.keyboard.press("Enter");
  await expect(page.locator(".sidebar-header .space-name")).toHaveText("写作");
});

test("creation and theme editor fit narrow, short and dark windows", async ({ page }) => {
  await chooseBrowserMenuItem(page, "设置");
  await page.getByRole("button", { name: "外观", exact: true }).click();
  await page.getByRole("combobox", { name: "外观", exact: true }).selectOption("dark");
  await page.keyboard.press("Control+w");
  await openCreation(page);
  await expect.poll(() => page.locator(".browser-shell").evaluate(e => e.getAnimations().length)).toBe(0);
  await page.screenshot({ path: "test-results/space-creation-dark.png" });
  for (const viewport of [{ width: 480, height: 400 }, { width: 900, height: 640 }]) {
    await page.setViewportSize(viewport);
    await expect(page.getByRole("button", { name: "取消", exact: true })).toBeInViewport();
    expect(await page.locator(".space-form").evaluate(e => e.scrollWidth <= e.clientWidth)).toBe(true);
    expect(await page.locator(".space-form-scroll").evaluate(e => e.scrollWidth <= e.clientWidth && e.scrollLeft === 0)).toBe(true);
    await page.getByRole("button", { name: "主题…", exact: true }).click();
    const panel = await page.getByRole("region", { name: "Space 主题" }).boundingBox();
    expect(panel!.x).toBeGreaterThanOrEqual(0);
    expect(panel!.x + panel!.width).toBeLessThanOrEqual(viewport.width);
    expect(panel!.y + panel!.height).toBeLessThanOrEqual(viewport.height);
    await page.keyboard.press("Escape");
  }
  await page.keyboard.press("Escape");
  await expect(page.locator(".space-form")).toHaveCount(0);
});

test("Space limit disables only the creation menu item", async ({ page }) => {
  const state = initialState();
  state.spaces = Array.from({ length: 16 }, (_, i) => ({ id: `space-${i}`, name: `Space ${i}`, color: "sky" }));
  state.activeSpace = "space-0";
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
  await openBrowserMenu(page);
  await expect(page.getByRole("menuitem", { name: "新建 Space", exact: true })).toBeDisabled();
  await expect(page.getByRole("menuitem", { name: "新建标签页", exact: true })).toBeEnabled();
});
