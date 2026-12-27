import { expect, test, type Page } from "@playwright/test";
import { browserMenuTrigger } from "./browser-menu";

const rows = (page: Page) => page.locator('[aria-label="标签页"] .tab-row');
const row = (page: Page, id: string) => page.locator(`.tab-list [data-tab-id="${id}"]`);
const order = (page: Page) => rows(page).evaluateAll((elements) => elements.map((element) => element.getAttribute("data-tab-id")));

async function setup(page: Page, extraTabs = 0, animation: "standard" | "full" = "standard") {
  await page.route("**/favicon.ico", (route) => route.abort());
  await page.goto("/");
  const state = await page.evaluate(async (path: string) =>
    (await import(path)).initialState(), "/src/lib/preview.ts") as import("../../src/lib/types").BrowserState;
  state.settings!.sidebarResizeAnimation = animation;
  for (const id of ["alpha", "beta", "gamma", ...Array.from({ length: extraTabs }, (_, i) => `extra-${i}`)]) {
    state.tabs.push({ id, title: id, url: `https://${id}.example`, spaceId: "personal", pinned: false });
  }
  await page.evaluate((state) => window.__ERA_RECEIVE__!({ type: "state", state }), state);
  await expect(page.locator(".tab-enter-active")).toHaveCount(0);
  return state;
}

async function start(page: Page, id: string) {
  const rect = (await row(page, id).boundingBox())!;
  await page.mouse.move(rect.x + 40, rect.y + 12);
  await page.mouse.down();
  await page.mouse.move(rect.x + 46, rect.y + 12);
}

test("empty sections only reveal drop targets during a drag without shifting tabs", async ({ page }) => {
  const state = await setup(page);
  state.favorites = [];
  state.pins = [];
  state.tabs = state.tabs.filter(t => !t.pinned);
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
  await expect(page.locator(".favorites, .pinned-area")).toHaveCount(0);
  const before = await row(page, "alpha").boundingBox();
  await start(page, "alpha");
  await expect(page.locator(".favorite-drop-target")).toBeVisible();
  await expect(page.locator(".pin-drop-target")).toBeVisible();
  expect(await row(page, "alpha").boundingBox()).toEqual(before);
  await page.locator(".pin-drop-target").hover();
  await page.mouse.up();
  await expect(page.locator('.pinned-tabs [data-tab-id="alpha"]')).toBeVisible();
  await expect(page.locator(".pin-section-heading")).toBeVisible();
  await expect(page.locator(".favorites")).toHaveCount(0);
  await start(page, "beta");
  await page.locator(".favorite-drop-target").hover();
  await page.mouse.up();
  await expect(page.locator(".favorite-open")).toHaveAttribute("aria-label", "beta");
});

test("one popup row follows the pointer across the native page edge and clears on Escape", async ({ page, context }) => {
  const popup = await context.newPage();
  await popup.addInitScript(() => {
    window.__ERA_POPUP__ = true;
    window.__ERA_DRAG_CHANNEL__ = "test-drag";
  });
  await page.addInitScript(() => { window.__ERA_DRAG_CHANNEL__ = "test-drag"; });
  await popup.goto("/");
  await popup.locator("html[data-popup]").waitFor();
  await page.bringToFront();
  await setup(page);
  const edge = (await page.locator(".page-area").boundingBox())!.x;
  await start(page, "gamma");
  const card = popup.locator("body > .tab-drag-item");
  await expect(card).toContainText("gamma");
  await expect(page.locator(".tab-drag-item")).toHaveCount(0);
  for (const dx of [-60, 20, -35, 10]) {
    await page.mouse.move(edge + dx, 320 + dx);
    await expect.poll(async () => {
      const box = await card.boundingBox();
      return box && box.x < edge && box.x + box.width > edge && Math.abs(box.y - (320 + dx - 12)) < 1;
    }).toBe(true);
  }
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(card).toHaveCount(0);
  await expect(page.locator(".tab-drag-source")).toHaveCount(0);
});

async function over(page: Page, id: string, fraction = 0.25) {
  const point = await row(page, id).evaluate((element, fraction) => {
    const list = element.parentElement!;
    return { clientX: list.getBoundingClientRect().left + 40, clientY: list.getBoundingClientRect().top + (element as HTMLElement).offsetTop + element.clientHeight * fraction };
  }, fraction);
  await page.mouse.move(point.clientX, point.clientY);
  return point;
}

test("the full row stays opaque under the pointer while neighbours make room; cancellation restores order", async ({ page }) => {
  await setup(page);
  const original = await order(page);
  await page.evaluate(() => document.documentElement.style.setProperty("--motion-slide", "2000ms"));
  const bounds = (await row(page, "gamma").boundingBox())!;
  await start(page, "gamma");
  const image = page.locator("body > .tab-drag-item");
  await expect(image).toBeVisible();
  await expect(image).toHaveCSS("opacity", "1");
  await expect(image).toHaveCSS("background-color", "rgb(255, 255, 255)");
  await expect(image).toHaveCSS("width", `${bounds.width}px`);
  await expect(image).toHaveCSS("height", `${bounds.height}px`);
  await expect(image.locator(".tab-title")).toHaveText("gamma");
  await expect(image.locator(".tab-picture")).toHaveCount(1);
  await expect(image.locator(".tab-close")).toHaveCSS("visibility", "visible");
  await expect(row(page, "gamma")).toHaveCSS("opacity", "0");
  const point = await over(page, "alpha");
  await expect.poll(async () => (await image.boundingBox())!.y).toBeCloseTo(point.clientY - 12);
  await expect(image.locator(".tab-title")).toHaveCSS("opacity", "1");
  expect(await order(page)).toEqual(["start", "gamma", "alpha", "beta"]);
  await expect(row(page, "alpha")).toHaveClass(/tab-move/);
  expect(await row(page, "alpha").evaluate((element) => getComputedStyle(element).transform)).not.toBe("none");
  // A stationary pointer over the empty slot must not alternate the order.
  for (let i = 0; i < 4; i++) {
    await page.mouse.move(bounds.x + 40, bounds.y - 64 + 12);
  }
  expect(await order(page)).toEqual(["start", "gamma", "alpha", "beta"]);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.locator(".tab-drag-item, .tab-drag-source, .tab-drag-gap")).toHaveCount(0);
  expect(await order(page)).toEqual(original);
});

test("neighbours slide back when the dragged row leaves the first slot", async ({ page }) => {
  await setup(page);
  const last = (await row(page, "gamma").boundingBox())!;
  await start(page, "gamma");
  await over(page, "start");
  await expect(rows(page).first()).toHaveAttribute("data-tab-id", "gamma");
  const first = row(page, "start");
  await expect(first).not.toHaveClass(/tab-move/);
  await page.evaluate(() => document.documentElement.style.setProperty("--motion-slide", "2000ms"));
  await page.mouse.move(last.x + 40, last.y + 24);
  expect(await order(page)).toEqual(["start", "alpha", "beta", "gamma"]);
  await expect(first).toHaveClass(/tab-move/);
  expect(await first.evaluate(el => new DOMMatrix(getComputedStyle(el).transform).m42)).toBeGreaterThan(0);
  await page.mouse.up();
});

test("real mouse drags keep a solid row under the pointer and insert after the last regular or pinned tab", async ({ page }) => {
  await setup(page);
  const from = (await row(page, "alpha").boundingBox())!;
  const to = (await row(page, "gamma").boundingBox())!;
  await page.mouse.move(from.x + 60, from.y + 12);
  await page.mouse.down();
  await page.mouse.move(to.x + 80, to.y + 27, { steps: 6 });
  await page.mouse.move(to.x + 80, to.y + 27);
  const item = page.locator("body > .tab-drag-item");
  await expect(item).toBeVisible();
  await expect(item).toHaveCSS("opacity", "1");
  await expect.poll(async () => (await item.boundingBox())!.x).toBeCloseTo(to.x + 20);
  await expect.poll(async () => (await item.boundingBox())!.y).toBeCloseTo(to.y + 15);
  await page.mouse.up();
  expect(await order(page)).toEqual(["start", "beta", "gamma", "alpha"]);
  await row(page, "github").dragTo(row(page, "wiki"), { targetPosition: { x: 60, y: 27 } });
  await expect(page.locator(".pinned-tabs .tab-row").last()).toHaveAttribute("data-tab-id", "github");
  await expect(page.locator(".tab-drag-item, .tab-drag-source, .tab-drag-gap")).toHaveCount(0);
});

for (const tabMove of [true, false]) test(`saved full motion keeps the drop in place across native updates (tabMove=${tabMove})`, async ({ page }) => {
  const state = await setup(page, 0, "full");
  state.settings!.animationOverrides = { tabMove, tabDrop: true, tabTilt: true, tabShape: true };
  await page.addInitScript(state => {
    window.__ERA_NATIVE__ = true;
    window.__ERA_INITIAL_STATE__ = state;
    window.ipc = { postMessage(message) {
      if (JSON.parse(message).type === "reorder") document.body.dataset.reordered = "true";
    } };
  }, state);
  await page.reload();
  await expect(row(page, "gamma")).toBeVisible();
  await expect(page.locator(".tab-enter-active")).toHaveCount(0);
  await start(page, "gamma");
  await over(page, "alpha");
  await page.mouse.up();
  await expect(page.locator("body")).toHaveAttribute("data-reordered", "true");
  const update = () => page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
  state.tabs.find(tab => tab.id === "beta")!.title = "Updated";
  await update();
  const expected = ["start", "gamma", "alpha", "beta"];
  await page.evaluate(() => new Promise<void>(resolve => requestAnimationFrame(() => resolve())));
  expect(await order(page)).toEqual(expected);
  state.tabs.splice(state.tabs.findIndex(tab => tab.id === "alpha"), 0, state.tabs.pop()!);
  await update();
  expect(await order(page)).toEqual(expected);
  await expect(page.locator(".tab-list .tab-move")).toHaveCount(0);
});

test("a quick release finishes neighbouring moves before the preview settles", async ({ page }) => {
  await setup(page);
  await page.addStyleTag({ content: ".tab-move { transition-duration: 5s !important; }" });
  const destination = (await row(page, "alpha").boundingBox())!;
  const moving = () => rows(page).evaluateAll(elements => elements.some(el =>
    el.getAnimations().some(animation => animation instanceof CSSTransition &&
      animation.transitionProperty === "transform" && animation.playState === "running")));
  await start(page, "gamma");
  await page.mouse.move(destination.x + 120, destination.y + 8);
  await expect.poll(moving).toBe(true);
  await page.mouse.up();
  expect(await moving()).toBe(false);
  await expect(page.locator("body > .tab-drag-item")).toHaveCount(0);
  expect(await moving()).toBe(false);
  expect(await order(page)).toEqual(["start", "gamma", "alpha", "beta"]);
});

test("release slides the preview into the reordered slot before revealing the row", async ({ page }) => {
  await page.clock.install();
  await setup(page);
  const destination = (await row(page, "alpha").boundingBox())!;
  await start(page, "gamma");
  await page.mouse.move(destination.x + 120, destination.y + 8);
  const preview = page.locator("body > .tab-drag-item");
  await expect.poll(async () => (await preview.boundingBox())!.x).toBeCloseTo(destination.x + 80);
  await page.clock.pauseAt(await page.evaluate(() => Date.now() + 1000));
  await page.mouse.up();
  await page.clock.runFor(64);
  const middle = (await preview.boundingBox())!;
  expect(middle.x).toBeGreaterThan(destination.x);
  expect(middle.x).toBeLessThan(destination.x + 80);
  await expect(row(page, "gamma")).toHaveCSS("opacity", "0");
  await page.clock.runFor(160);
  await expect(preview).toHaveCount(0);
  await expect(row(page, "gamma")).toHaveCSS("opacity", "1");
  expect(await row(page, "gamma").evaluate(el => el.getAnimations().length)).toBe(0);
  expect((await row(page, "gamma").boundingBox())!.y).toBeCloseTo(destination.y);
});

test("full animation tilts around the grip, reverses direction and settles at rest", async ({ page }) => {
  await setup(page, 0, "full");
  const bounds = (await row(page, "alpha").boundingBox())!;
  await start(page, "alpha");
  const preview = page.locator("body > .tab-drag-item");
  const angle = () => preview.evaluate(el => new DOMMatrix(getComputedStyle(el).transform).b);
  const y = bounds.y + 12;
  await page.mouse.move(bounds.x + 150, y, { steps: 4 });
  await expect.poll(angle, { intervals: [10, 16, 32] }).toBeGreaterThan(0.01);
  await page.mouse.move(bounds.x + 40, y, { steps: 4 });
  await expect.poll(angle, { intervals: [10, 16, 32] }).toBeLessThan(-0.01);
  await expect.poll(angle).toBe(0);
  await expect(preview).toHaveCSS("transform-origin", "40px 12px");
  await page.keyboard.press("Escape");
  await page.mouse.up();
});

test("dragging between rows and favorites morphs the preview in both directions", async ({ page }) => {
  await setup(page);
  const tile = (await page.locator(".favorite-tile").first().boundingBox())!;
  const bounds = (await row(page, "alpha").boundingBox())!;
  const preview = page.locator("body > .tab-drag-item");
  const title = preview.locator(".tab-title");
  const x = tile.x + tile.width / 2;
  const y = tile.y + tile.height / 2;
  await start(page, "alpha");
  await page.mouse.move(x, y);
  await expect(preview).toHaveCSS("width", `${tile.width}px`);
  await expect(preview).toHaveCSS("height", `${tile.height}px`);
  await expect(title).toHaveCSS("opacity", "0");
  await expect.poll(async () => {
    const icon = (await preview.locator(".tab-picture").boundingBox())!;
    return Math.abs(icon.x + icon.width / 2 - x);
  }).toBeLessThan(1);
  await over(page, "beta");
  await expect(preview).toHaveCSS("width", `${bounds.width}px`);
  await expect(title).toHaveCSS("opacity", "1");
  await page.keyboard.press("Escape");
  await page.mouse.up();

  await page.mouse.move(x, y);
  await page.mouse.down();
  await over(page, "alpha");
  await expect(title).toHaveText("GitHub");
  await expect(preview).toHaveCSS("width", `${bounds.width}px`);
  await expect(preview).toHaveCSS("height", `${bounds.height}px`);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.locator(".favorite-drag-source, .tab-drag-item")).toHaveCount(0);
});

test("crossing the fixed area opens one gap, leaving removes it and dropping converts the tab", async ({ page }) => {
  await setup(page);
  await start(page, "alpha");
  await over(page, "wiki");
  await expect(page.locator(".pinned-tabs .tab-drag-gap")).toHaveCount(1);
  await expect(row(page, "alpha")).toHaveClass(/tab-drag-away/);
  const header = (await page.locator(".sidebar-header").boundingBox())!;
  await page.mouse.move(header.x + 40, header.y + header.height / 2);
  await expect(page.locator(".tab-drag-gap, .tab-drag-away")).toHaveCount(0);
  await over(page, "wiki");
  await page.evaluate(() => document.documentElement.style.setProperty("--motion-slide", "2000ms"));
  await page.mouse.up();
  await expect(page.locator('.pinned-tabs [data-tab-id="alpha"]')).toBeVisible();
  expect(await row(page, "alpha").evaluate(el => el.getAnimations().length)).toBe(0);
  await expect(rows(page)).toHaveCount(3);
  await expect(page.locator(".tab-drag-item, .tab-drag-source, .tab-drag-gap")).toHaveCount(0);
});

test("only a clear move into the page shows the split guide while the row can cross the sidebar first", async ({ page }) => {
  await setup(page);
  await row(page, "alpha").click();
  const from = (await row(page, "beta").boundingBox())!;
  const sidebar = (await page.locator(".sidebar").boundingBox())!;
  const area = (await page.locator(".page-area").boundingBox())!;
  const fromX = from.x + from.width - 38;
  const edge = sidebar.x + sidebar.width;
  const y = from.y + 12;
  const guide = page.locator(".split-drop-target");
  const preview = page.locator(".tab-drag-item");
  await page.mouse.move(fromX, y);
  await page.mouse.down();
  await page.mouse.move(fromX, y + 70);
  await expect(preview).toBeVisible();
  await expect(guide).toHaveCount(0);
  await page.mouse.move(area.x + 5, y + 70);
  await expect.poll(async () => {
    const rect = (await preview.boundingBox())!;
    return rect.x + rect.width;
  }).toBeGreaterThan(edge);
  await expect(guide).toHaveCount(0);
  await page.mouse.move(edge + 80, y + 70);
  await expect(guide).toBeVisible();
  await page.mouse.move(fromX, y + 70);
  await expect(guide).toHaveCount(0);
  await page.mouse.up();
  await expect(preview).toHaveCount(0);
  await expect(page.locator(".split-divider")).toHaveCount(0);
});

test("the wheel and the list edge scroll during a drag and dropping uses the scrolled row positions", async ({ page }) => {
  await setup(page, 42);
  await start(page, "alpha");
  const scroller = page.locator('.space-list[data-space-id="personal"]');
  const bounds = (await scroller.boundingBox())!;
  const x = bounds.x + 46;
  const y = bounds.y + bounds.height / 2;
  const scrollTop = () => scroller.evaluate((list) => list.scrollTop);
  await page.mouse.move(x, y);
  await page.mouse.wheel(0, 500);
  await expect.poll(scrollTop).toBeGreaterThan(400);
  await expect.poll(async () => (await page.locator(".tab-drag-item").boundingBox())!.y).toBeCloseTo(y - 12);
  await page.mouse.move(x, bounds.y + bounds.height - 5);
  await expect.poll(scrollTop).toBeGreaterThan(520);
  await page.mouse.move(x, y);
  const previewOrder = await order(page);
  expect(previewOrder.indexOf("alpha")).toBeGreaterThan(10);
  await page.mouse.up();
  await expect(page.locator(".tab-drag-item, .tab-drag-source, .tab-drag-gap")).toHaveCount(0);
  expect(await order(page)).toEqual(previewOrder);
});

test("the glass guide follows the pointer across the midpoint and drops the tab on the left", async ({ page }) => {
  await setup(page);
  await row(page, "alpha").click();
  const area = page.locator(".page-area");
  const bounds = (await area.boundingBox())!;
  const guide = area.locator(".split-drop-target");
  await start(page, "beta");
  for (const side of ["right", "left"] as const) {
    const fraction = side === "left" ? 0.25 : 0.75;
    await page.mouse.move(bounds.x + bounds.width * fraction, bounds.y + bounds.height / 2);
    await expect(guide).toHaveAttribute("data-side", side);
    const glass = await guide.evaluate(el => {
      const style = getComputedStyle(el, "::before");
      return { filter: style.backdropFilter, inset: style.inset, radius: style.borderRadius, shadow: style.boxShadow };
    });
    expect(glass.filter).toContain("blur(");
    expect(glass.inset).toBe("12px");
    expect(glass.radius).toBe("14px");
    expect(glass.shadow).not.toBe("none");
    await expect(guide).toHaveCSS("width", await area.evaluate(el => el.clientWidth / 2 + "px"));
    const rect = (await guide.boundingBox())!;
    expect(Math.abs(rect.x + rect.width / 2 - (bounds.x + bounds.width * fraction))).toBeLessThan(1);
  }
  await page.mouse.up();
  await expect(page.getByRole("region", { name: "左侧窗格" }).locator(".address-field")).toHaveText("beta.example / beta");
  await expect(page.getByRole("region", { name: "右侧窗格" }).locator(".address-field")).toHaveText("alpha.example / alpha");
  await expect(page.locator(".split-drop-target, .tab-drag-item")).toHaveCount(0);
});

test("dragging a tab to the page creates a split and removes the drag affordances", async ({ page }) => {
  await setup(page);
  await row(page, "alpha").click();
  const area = page.locator(".page-area");
  const { width, height } = (await area.boundingBox())!;
  await row(page, "beta").dragTo(area, { targetPosition: { x: width * 0.75, y: height / 2 } });
  await expect(page.getByRole("region", { name: "左侧窗格" }).locator(".address-field")).toHaveText("alpha.example / alpha");
  await expect(page.getByRole("region", { name: "右侧窗格" }).locator(".address-field")).toHaveText("beta.example / beta");
  await expect(page.locator(".split-drop-target, .tab-drag-item")).toHaveCount(0);
});

test("holding a dragged tab over the browser menu reveals workspace drop targets", async ({ page }) => {
  await setup(page);
  const from = (await row(page, "alpha").boundingBox())!;
  const trigger = browserMenuTrigger(page);
  const to = (await trigger.boundingBox())!;
  await page.mouse.move(from.x + 40, from.y + 12);
  await page.mouse.down();
  await page.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 12 });
  await page.mouse.move(to.x + to.width / 2, to.y + to.height / 2);
  const work = page.getByRole("menuitem", { name: "工作区 Work", exact: true });
  await expect(work).toBeVisible();
  const target = (await work.boundingBox())!;
  await page.mouse.move(target.x + 40, target.y + target.height / 2, { steps: 8 });
  await page.mouse.move(target.x + 40, target.y + target.height / 2);
  await page.mouse.up();
  await expect(trigger).toHaveAttribute("aria-expanded", "false");
  await expect(row(page, "alpha")).toHaveCount(0);
  await page.keyboard.press("Control+2");
  await expect(row(page, "alpha")).toBeVisible();
});

test("reduced motion keeps the insertion preview without moving neighbouring rows", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await setup(page, 0, "full");
  await start(page, "gamma");
  await over(page, "alpha");
  await expect(page.locator(".tab-drag-item")).not.toHaveAttribute("style", /rotate\(/);
  expect(await order(page)).toEqual(["start", "gamma", "alpha", "beta"]);
  await expect(page.locator(".tab-move")).toHaveCount(0);
  await page.mouse.up();
  await expect(page.locator(".tab-drag-source, .tab-drag-gap, .tab-drag-item")).toHaveCount(0);
  expect(await order(page)).toEqual(["start", "gamma", "alpha", "beta"]);
});
