import { test, expect, type Page } from "@playwright/test";
import { initialState } from "../../src/lib/preview";

async function setup(page: Page, right = false, full = false) {
  await page.route("**/favicon.ico", route => route.abort());
  const state = initialState();
  state.settings!.sidebarRight = right;
  state.settings!.sidebarResizeAnimation = full ? "full" : "standard";
  state.pinLayouts = { work: { root: ["books"], folders: [{ id: "books", name: "Reading", pins: [], collapsed: false }] } };
  for (const id of ["Alpha", "Beta", "Gamma"]) {
    state.tabs.push({ id, title: id, url: "https://example.org/" + id, spaceId: "personal", pinned: false,
      splitWith: id === "Beta" ? "Gamma" : undefined });
  }
  await page.goto("/");
  await page.evaluate(state => window.__ERA_RECEIVE__?.({ type: "state", state }), state);
  if (right) await expect(page.locator(".browser-shell")).toHaveClass(/sidebar-right/);
  await expect(page.locator(".sidebar-track")).toHaveCSS("width", "240px");
  const width = (await page.locator(".page-area").boundingBox())!.width;
  await page.getByRole("button", { name: "资料库" }).click();
  await page.locator(".library-rail nav").getByRole("button", { name: "工作区" }).click();
  await expect(page.locator(".sidebar-track")).toHaveCSS("width", "1026px");
  await expect(page.locator(".library-category.category-enter-active")).toHaveCount(0);
  expect((await page.locator(".page-area").boundingBox())!.width).toBe(width);
  return (id: string) => page.locator('.space-column[data-space="' + id + '"]');
}

test("Library Spaces reorders tabs, moves a split row and accepts empty Space drops", async ({ page }) => {
  const card = await setup(page);
  const personal = card("personal"), work = card("work");
  const rows = personal.locator(".space-tabs .space-tab");
  await expect(rows).toHaveText(["New Tab", "Alpha", "BetaGamma"]);
  await rows.nth(1).dragTo(rows.first(), { targetPosition: { x: 50, y: 5 } });
  await expect(rows).toHaveText(["Alpha", "New Tab", "BetaGamma"]);
  await rows.last().dragTo(work);
  await expect(work.locator(".space-pane")).toHaveText(["Beta", "Gamma"]);
  await rows.first().dragTo(work.locator(".space-tab"), { targetPosition: { x: 30, y: 4 } });
  await expect(work.locator(".space-tab")).toHaveText(["Alpha", "BetaGamma"]);
  await work.locator(".space-tab").last().click();
  await expect(page.locator(".library-panel")).toHaveCount(0);
  await expect(page.locator(".page-pane .preview-page h2")).toHaveText(["Beta", "Gamma"]);
});

test("Library Spaces moves pins into folders, cancels a drag and reorders cards", async ({ page }) => {
  const card = await setup(page, true);
  const github = card("personal").getByRole("button", { name: "GitHub" });
  const work = card("work");
  await github.dragTo(work.locator(".space-folder"));
  await expect(page.locator(".space-ghost")).toHaveCount(0);
  await expect(work.locator(".space-tab[data-parent=books]")).toHaveText("GitHub");
  const box = (await work.locator(".space-tab").boundingBox())!;
  await page.mouse.move(box.x + 12, box.y + 10);
  await page.mouse.down();
  await page.mouse.move(box.x + 230, box.y + 60, { steps: 5 });
  await expect(page.locator(".space-ghost")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.locator(".space-ghost")).toHaveCount(0);
  await expect(work.locator(".space-tab")).toHaveText("GitHub");
  await work.locator(".space-tab").dragTo(card("studio").locator(".space-pins"));
  await expect(card("studio").locator(".space-pins .space-tab")).toHaveText("GitHub");
  await card("personal").locator(".space-grip").dragTo(card("studio"), { targetPosition: { x: 210, y: 66 } });
  await expect(page.locator(".space-title")).toHaveText(["Work", "Studio", "Personal"]);
  await card("studio").locator(".space-options > button").click();
  await card("studio").locator(".space-actions button").nth(1).click();
  await expect(page.locator(".space-title")).toHaveText(["Studio", "Work", "Personal"]);
  await page.getByRole("searchbox").fill("stud");
  await expect(page.locator(".space-title")).toHaveText(["Studio"]);
  await card("studio").locator("header button").last().click();
  await expect(page.locator(".sidebar-editor-page input").first()).toHaveValue("Studio");
});

test("Spaces crosses the divider both ways and preserves the insertion slot", async ({ page }) => {
  const card = await setup(page);
  const personal = card("personal");
  const pins = personal.locator(".space-pins button"), tabs = personal.locator(".space-tabs button");
  await tabs.nth(1).dragTo(pins.last(), { targetPosition: { x: 50, y: 4 } });
  await expect(page.locator(".space-ghost")).toHaveCount(0);
  await expect(pins).toHaveText(["GitHub", "Alpha", "Wikipedia"]);
  await expect(pins.nth(1)).not.toHaveAttribute("data-page", "Alpha");
  await pins.nth(1).dragTo(tabs.first(), { targetPosition: { x: 50, y: 4 } });
  await expect(page.locator(".space-ghost")).toHaveCount(0);
  await expect(tabs).toHaveText(["Alpha", "New Tab", "BetaGamma"]);
  await expect(tabs.first()).toHaveAttribute("data-page", "Alpha");
  await tabs.nth(1).dragTo(pins.first());
  await expect(page.locator(".space-ghost")).toHaveCount(0);
  await expect(pins).toHaveText(["GitHub", "Wikipedia"]);
});

test("Spaces pins a split in a folder and unpins it in another Space", async ({ page }) => {
  const card = await setup(page);
  const folder = card("work").locator(".space-folder");
  const split = card("personal").locator(".space-tabs button").last();
  await split.dragTo(folder);
  await expect(page.locator(".space-ghost")).toHaveCount(0);
  const pinned = card("work").locator(".space-tab[data-parent=books]");
  await expect(pinned.locator(".space-pane")).toHaveCount(2);
  await pinned.dragTo(card("studio"));
  await expect(page.locator(".space-ghost")).toHaveCount(0);
  await expect(card("studio").locator(".space-tabs button")).toHaveCount(1);
  await expect(card("studio").locator(".space-tabs .space-pane")).toHaveCount(2);
  await expect(pinned).toHaveCount(0);
  await card("personal").locator('[data-page="Alpha"]').dragTo(card("studio").locator(".space-pins"));
  await expect(page.locator(".space-ghost")).toHaveCount(0);
  await expect(card("studio").locator(".space-pins button")).toHaveText("Alpha");
});

test("Library Spaces returns to the compact layout after a fast category change", async ({ page }) => {
  await setup(page);
  const nav = page.locator(".library-rail nav");
  await nav.getByRole("button", { name: "下载" }).click();
  await nav.getByRole("button", { name: "工作区" }).click();
  await nav.getByRole("button", { name: "历史记录" }).click();
  await expect(page.locator(".sidebar-track")).toHaveCSS("width", "418px");
  await expect(page.locator(".space-board")).toHaveCount(0);
  await expect(page.getByRole("searchbox", { name: "搜索历史记录" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.locator(".sidebar-track")).toHaveCSS("width", "240px");
});

test("Library Spaces scrolls sideways on narrow windows and can create a Space", async ({ page }) => {
  await setup(page);
  await page.setViewportSize({ width: 630, height: 480 });
  const board = page.locator(".space-board");
  await board.hover();
  await page.mouse.wheel(0, 700);
  await expect.poll(() => board.evaluate(el => el.scrollLeft)).toBeGreaterThan(0);
  await board.locator(".space-add").click();
  await expect(page.locator(".sidebar-editor-page input").first()).toBeVisible();
});

for (const kind of ["tab", "Space"]) {
  test(`Library ${kind} tilts at the grip, moves neighbours and settles into the slot`, async ({ page }) => {
    await page.clock.install();
    const card = await setup(page, false, true);
    const personal = card("personal");
    const tab = kind === "tab";
    const source = tab ? personal.locator(".space-tabs button").first() : personal;
    const neighbour = tab ? personal.locator('[data-page="Alpha"]') : card("work");
    const a = (await source.boundingBox())!, z = (await neighbour.boundingBox())!;
    const grip = tab ? a : (await personal.locator(".space-grip").boundingBox())!;
    const x = grip.x + 16, y = grip.y + 12;
    await page.clock.pauseAt(await page.evaluate(() => Date.now() + 500));
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(tab ? x + 100 : z.x + 200, tab ? z.y + 35 : y - 40);
    const ghost = page.locator("body > .space-ghost");
    await page.clock.runFor(16);
    expect(await ghost.evaluate(el => new DOMMatrix(getComputedStyle(el).transform).b)).toBeGreaterThan(.01);
    const origin = await ghost.evaluate(el => getComputedStyle(el).transformOrigin.split(" ").map(parseFloat));
    expect(origin[0]).toBeCloseTo(x - a.x, 0);
    expect(origin[1]).toBeCloseTo(y - a.y, 0);
    const slot = page.locator(".space-board .space-source");
    await expect(slot).toHaveCSS("opacity", "0");
    expect(await neighbour.evaluate(el => el.getAnimations().some(a => a instanceof CSSTransition && a.transitionProperty === "transform"))).toBe(true);
    const destination = (await slot.boundingBox())!;
    expect(destination.x).toBeCloseTo(z.x);
    expect(destination.y).toBeCloseTo(z.y);
    await page.clock.runFor(800);
    const from = (await ghost.boundingBox())!;
    await page.mouse.up();
    await page.clock.runFor(64);
    const mid = (await ghost.boundingBox())!;
    const remaining = (mid.x - z.x) / (from.x - z.x);
    expect(remaining).toBeGreaterThan(0);
    expect(remaining).toBeLessThan(.5);
    await page.clock.runFor(160);
    await expect(ghost).toHaveCount(0);
    await expect(slot).toHaveCount(0);
    const landed = (await (tab ? personal.locator('[data-page="start"]') : personal).boundingBox())!;
    expect(landed.x).toBeCloseTo(z.x);
    expect(landed.y).toBeCloseTo(z.y);
  });
}

test("Library reduced motion keeps dragging functional without tilt or release travel", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  const card = await setup(page, false, true);
  const box = (await card("personal").locator(".space-grip").boundingBox())!;
  await page.mouse.move(box.x + 10, box.y + 10);
  await page.mouse.down();
  await page.mouse.move(box.x + 510, box.y + 10, { steps: 4 });
  await expect(page.locator(".space-ghost")).not.toHaveAttribute("style", /rotate/);
  await page.mouse.up();
  expect(await page.locator(".space-ghost").count()).toBe(0);
  await expect(page.locator(".space-title")).toHaveText(["Work", "Personal", "Studio"]);
});
