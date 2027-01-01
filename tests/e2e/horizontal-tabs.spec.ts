import { expect, test, type Page } from "@playwright/test";
import type { BrowserState } from "../../src/lib/types";
import { chooseBrowserMenuItem } from "./browser-menu";

async function horizontal(page: Page, count = 2) {
  const state = await page.evaluate(async path => (await import(path)).initialState(), "/src/lib/preview.ts") as BrowserState;
  state.settings!.horizontalTabs = true;
  state.pinLayouts = { personal: { root: ["group"], folders: [{ id: "group", name: "Imported Tabs", collapsed: false, pins: ["pin-github", "pin-wiki"] }] } };
  for (let i = 0; i < count; i++) {
    state.tabs.push({ id: "item" + i, title: "Example " + i, url: "https://example.com/" + i, pinned: false, spaceId: "personal" });
  }
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
  await expect(page.locator(".horizontal-bar")).toBeVisible();
}

test.beforeEach(async ({ page }) => {
  await page.route("**/favicon.ico", route => route.abort());
  await page.goto("/");
});

test("layout motion follows the sidebar edge and can reverse before it settles", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.evaluate(() => localStorage.setItem("rove:sidebar-right", "true"));
  await page.reload();
  await chooseBrowserMenuItem(page, "设置");
  await page.getByRole("button", { name: "外观", exact: true }).click();
  const toggle = page.getByRole("switch", { name: "水平标签页", exact: true });
  const { forward, reverse, reads } = await toggle.evaluate(async button => {
    const icons = () => Promise.all(Array.from(document.querySelectorAll<HTMLImageElement>(".favorites img"),
      image => image.decode()));
    await icons();
    let reads = 0;
    const read = CanvasRenderingContext2D.prototype.getImageData;
    CanvasRenderingContext2D.prototype.getImageData = function (...args: Parameters<typeof read>) {
      if (args[2] === 16 && args[3] === 16) reads++;
      return read.apply(this, args);
    };
    const start = document.startViewTransition.bind(document);
    let transition: ViewTransition;
    document.startViewTransition = options => transition = start(options);
    async function switchTabs() {
      (button as HTMLElement).click();
      await transition.ready;
      return document.getAnimations().map(a => (a.effect as KeyframeEffect).pseudoElement);
    }
    const forward = await switchTabs();
    const reverse = await switchTabs();
    await transition!.finished;
    await icons();
    return { forward, reverse, reads };
  });
  expect(reads).toBe(0);
  expect(forward).toEqual(expect.arrayContaining([
    "::view-transition-old(tab-right)", "::view-transition-new(tab-top)", "::view-transition-group(tab-page)",
  ]));
  expect(reverse).toEqual(expect.arrayContaining([
    "::view-transition-old(tab-top)", "::view-transition-new(tab-right)", "::view-transition-group(tab-page)",
  ]));
  await expect(toggle).not.toBeChecked();
  await expect(page.locator(".sidebar-right .sidebar-track")).toBeVisible();
  await expect(page.locator(".tab-layout-motion")).toHaveCount(0);
});

test("layout switches immediately with reduced motion or the individual effect disabled", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await chooseBrowserMenuItem(page, "设置");
  await page.getByRole("button", { name: "外观", exact: true }).click();
  const toggle = page.getByRole("switch", { name: "水平标签页", exact: true });
  const immediate = () => toggle.evaluate(button => {
    (button as HTMLElement).click();
    return !document.documentElement.classList.contains("tab-layout-motion");
  });
  expect(await immediate()).toBe(true);
  await expect(toggle).toBeChecked();
  await page.emulateMedia({ reducedMotion: "no-preference" });
  const search = page.getByRole("searchbox", { name: "查找设置" });
  await search.fill("水平与垂直标签页切换");
  await page.getByRole("switch", { name: "水平与垂直标签页切换" }).click();
  await search.clear();
  expect(await immediate()).toBe(true);
  await expect(toggle).not.toBeChecked();
});

test("appearance switches layout in place, persists and restores the sidebar and Library", async ({ page }) => {
  await chooseBrowserMenuItem(page, "设置");
  await page.getByRole("button", { name: "外观", exact: true }).click();
  const toggle = page.getByRole("switch", { name: "水平标签页" });
  await expect(page.locator(".setting-row").filter({ has: toggle }).getByText("BETA", { exact: true })).toBeVisible();
  await toggle.click();
  await expect(toggle).toBeChecked();
  await expect(page.locator(".sidebar-track, .library-panel, .sidebar-focus-toggle, .reveal-sidebar")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "资料库" })).toHaveCount(0);
  await expect(page.getByRole("tab", { name: "设置", exact: true })).toHaveAttribute("aria-selected", "true");
  await page.reload();
  await expect(page.locator(".horizontal-bar")).toBeVisible();
  await page.keyboard.press("Control+b");
  await expect(page.locator(".sidebar-track")).toHaveCount(0);
  await chooseBrowserMenuItem(page, "设置");
  await page.getByRole("button", { name: "外观", exact: true }).click();
  await toggle.click();
  await expect(page.locator(".horizontal-bar")).toHaveCount(0);
  await page.getByRole("button", { name: "资料库" }).click();
  await expect(page.locator(".library-panel")).toBeVisible();
});

test("one strip above the address bar keeps groups, previews, ordering and tab actions", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 820 });
  await horizontal(page);
  const bar = page.locator(".horizontal-bar");
  const folder = bar.getByRole("button", { name: "Imported Tabs", exact: true });
  const wiki = bar.getByRole("tab", { name: "Wikipedia" });
  const first = bar.getByRole("tab", { name: "Example 0" });
  const second = bar.getByRole("tab", { name: "Example 1" });
  const top = (await bar.boundingBox())!;
  const address = (await page.locator(".address-bar").boundingBox())!;
  expect(top.y + top.height).toBeLessThanOrEqual(address.y);
  expect((await page.locator(".page-area").boundingBox())!.width).toBeGreaterThan(1580);
  await expect(bar.locator(".favorite-open")).toHaveCount(8);
  await folder.click();
  await expect(wiki).toHaveCount(0);
  await folder.click();
  await wiki.hover();
  await expect(page.locator("#tab-hover-preview")).toBeVisible();
  expect((await page.locator("#tab-hover-preview").boundingBox())!.y).toBeGreaterThan(top.y + top.height);
  await wiki.click();
  await expect(wiki).toHaveAttribute("aria-selected", "true");
  await first.click();
  await first.press("ArrowRight");
  await expect(second).toHaveAttribute("aria-selected", "true");
  await second.dragTo(first, { targetPosition: { x: 12, y: 12 } });
  await expect(bar.getByRole("tablist", { name: "标签页", exact: true }).getByRole("tab").last()).toHaveAttribute("data-tab-id", "item0");
  await first.click({ button: "middle" });
  await expect(first).toHaveCount(0);
  await bar.locator(".horizontal-new-tab").click();
  await page.locator(".command-panel input").fill("https://example.org");
  await page.keyboard.press("Enter");
  await expect(bar.locator(".tab-row.selected")).toContainText("example.org");
  await second.click({ button: "right" });
  await page.getByRole("menuitem", { name: "在当前网页旁分屏" }).click();
  await expect(page.locator(".pane-header")).toHaveCount(2);
  await expect(page.locator(".window-controls")).toHaveCount(1);
  await expect(bar.locator(".tab-row-split.selected")).toBeVisible();
  await page.getByRole("button", { name: "关闭分屏" }).first().click();
  await expect(page.locator(".browser-toolbar")).toBeVisible();
});

test("the menu creates a folder and the strip accepts drops into it", async ({ page }) => {
  await horizontal(page, 0);
  await chooseBrowserMenuItem(page, "新建文件夹");
  await page.getByRole("textbox", { name: "文件夹名称" }).fill("项目");
  await page.getByRole("button", { name: "创建文件夹" }).click();
  const folder = page.getByRole("button", { name: "项目", exact: true });
  await page.getByRole("tab", { name: "Wikipedia" }).dragTo(folder);
  const list = page.getByRole("tablist", { name: "项目内的固定标签" });
  await expect(list.getByRole("tab", { name: "Wikipedia" })).toBeVisible();
  await folder.click({ button: "right" });
  await page.getByRole("menuitem", { name: "解散文件夹" }).click();
  await expect(folder).toHaveCount(0);
  await expect(page.getByRole("tab", { name: "Wikipedia" })).toBeVisible();
});

test("overflow scrolls horizontally and retains the new tab and caption buttons", async ({ page }) => {
  await page.setViewportSize({ width: 540, height: 640 });
  await horizontal(page, 12);
  const strip = page.locator(".horizontal-scroll");
  const right = page.getByRole("button", { name: "向右滚动" });
  await expect(right).toBeVisible();
  await page.locator(".tab-row.selected").press("End");
  await expect(page.locator(".tab-row.selected")).toHaveAttribute("data-tab-id", "item11");
  await expect(right).toBeDisabled();
  await expect(page.locator(".tab-row.selected")).toBeInViewport({ ratio: .99 });
  await expect(page.locator(".horizontal-new-tab")).toBeInViewport({ ratio: 1 });
  await expect(page.locator(".window-close")).toBeInViewport({ ratio: 1 });
  await page.getByRole("button", { name: "向左滚动" }).click();
  await expect(right).toBeEnabled();
  await strip.hover();
  await page.mouse.wheel(0, -5000);
  await expect.poll(() => strip.evaluate(el => el.scrollLeft)).toBe(0);
  await page.locator(".favorite-open").first().click();
  await expect(page.locator(".favorite-open.chosen")).toHaveCount(1);
  await chooseBrowserMenuItem(page, "工作区 Work");
  await expect(page.locator(".horizontal-space-name")).toContainText("Work");
  await chooseBrowserMenuItem(page, "新建 Space");
  await expect(page.locator(".space-form")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator(".space-form")).toHaveCount(0);
});
