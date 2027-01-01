import { expect, test } from "@playwright/test";
import type { LayerRect } from "../../src/lib/popup-layer";

test("tab previews replace URL bubbles and stay off nested actions", async ({ page }) => {
  await page.route("**/favicon.ico", route => route.abort());
  await page.goto("/");
  const row = page.locator('.tab-row[data-tab-id="start"]');
  const bubble = page.locator(".app-tooltip");
  await expect(row).not.toHaveAttribute("data-tooltip");
  await page.locator(".address-field").click();
  await page.getByRole("combobox").fill("https://example.org/");
  await page.keyboard.press("Enter");
  await expect(row).toHaveAttribute("data-tooltip", "https://example.org/");
  const pin = page.locator('.pinned-tabs [data-bookmark-id="pin-wiki"]');
  await pin.click();
  await row.hover();
  // The first thing to appear should be the preview, even briefly.
  expect(await page.locator('[role="tooltip"]').first().getAttribute("id")).toBe("tab-hover-preview");
  await expect(page.locator("#tab-hover-preview")).toContainText("example.org");
  await expect(bubble).toHaveCount(0);
  await row.locator(".tab-close").hover();
  await page.waitForTimeout(750);
  await expect(page.getByRole("tooltip")).toHaveCount(0);

  await row.click();
  await page.mouse.move(800, 400);
  await row.hover();
  await expect(bubble).toHaveText("https://example.org/");
  await row.locator(".tab-close").hover();
  await expect(bubble).toHaveCount(0);
  await pin.hover();
  await pin.locator(".tab-close").hover();
  await expect(bubble).toHaveText("卸载网页（保留固定项）");
});

test("sidebar tooltips span the native page edge in the popup without taking focus", async ({ page, context }) => {
  const popup = await context.newPage();
  const layers: { abovePeek: LayerRect[]; focus: boolean; tooltipOnly: boolean }[] = [];
  await popup.exposeFunction("recordLayer", (raw: string) => {
    const command = JSON.parse(raw);
    if (command.type === "popupLayer") layers.push(command);
  });
  for (const target of [popup, page]) {
    await target.route("**/favicon.ico", route => route.abort());
    await target.addInitScript(isPopup => {
      window.__ERA_NATIVE__ = true;
      window.__ERA_POPUP__ = isPopup;
      window.__ERA_DRAG_CHANNEL__ = "test-tooltip";
      window.ipc = { postMessage(raw) {
        if (isPopup) void (window as unknown as { recordLayer(raw: string): Promise<void> }).recordLayer(raw);
      } };
    }, target === popup);
    await target.goto("/");
  }
  await page.bringToFront();
  const button = page.getByRole("button", { name: "新建 Space", exact: true });
  const edge = (await page.locator(".webview-slot").first().boundingBox())!.x;
  const anchor = (await button.boundingBox())!;
  await button.hover();
  const tooltip = popup.locator(".app-tooltip");
  await expect(tooltip).toHaveText("新建 Space");
  await expect(page.locator(".app-tooltip")).toHaveCount(0);
  await button.evaluate(el => el.setAttribute("data-tooltip", "新建一个工作区 (Ctrl+N)"));
  await expect(tooltip.locator("kbd")).toHaveText("Ctrl+N");
  await expect(tooltip).toHaveCSS("transform", "none");
  const box = (await tooltip.boundingBox())!;
  expect(box.x).toBeLessThan(edge);
  expect(box.x + box.width).toBeGreaterThan(edge);
  await expect.poll(() => {
    const region = layers.at(-1)?.abovePeek[0];
    return region && region.x < box.x && region.x + region.width > box.x + box.width &&
      region.y < box.y && region.y + region.height > box.y + box.height && region.y + region.height <= anchor.y;
  }).toBe(true);
  await page.mouse.move(500, 300);
  await expect(tooltip).toHaveCount(0);
  await expect.poll(() => layers.at(-1)?.abovePeek).toEqual([]);
  expect(layers.slice(1).every(layer => layer.tooltipOnly && !layer.focus)).toBe(true);
});

for (const side of ["left", "right"]) {
  test(`Linux wraps long tooltips inside the ${side} sidebar`, async ({ page }) => {
    await page.route("**/favicon.ico", route => route.abort());
    await page.addInitScript(() => {
      window.__ERA_NATIVE__ = true;
      window.__ERA_PLATFORM__ = "linux";
      window.ipc = { postMessage() {} };
    });
    await page.goto("/");
    if (side === "right") {
      await page.locator(".browser-shell").evaluate(el => el.classList.add("sidebar-right"));
    }
    const button = page.locator(".sidebar-resize-handle");
    await button.evaluate(el => el.setAttribute("data-tooltip", "很长的侧边栏提示内容".repeat(4)));
    await button.hover();
    const tip = page.locator(".app-tooltip");
    await expect(tip).toBeVisible();
    await expect(tip).toHaveCSS("transform", "none");
    const sidebar = (await page.locator(".sidebar-track").boundingBox())!;
    const box = (await tip.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(sidebar.x + 8);
    expect(box.x + box.width).toBeLessThanOrEqual(sidebar.x + sidebar.width - 8);
    expect(box.height).toBeGreaterThan(32);
  });
}

test("browser UI tooltips use the custom animated tooltip layer", async ({ page }) => {
  await page.route("**/favicon.ico", route => route.abort());
  await page.goto("/");
  await page.evaluate(() => {
    const classes: string[] = [];
    Object.assign(window, { __tooltipClasses: classes });
    new MutationObserver((records) => {
      for (const record of records) {
        const nodes = record.type === "childList" ? [...record.addedNodes] : [record.target];
        for (const node of nodes) {
          if (node instanceof HTMLElement && node.classList.contains("app-tooltip")) classes.push(node.className);
        }
      }
    }).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["class"] });
  });

  const button = page.getByRole("button", { name: "资料库" });
  await expect(button).toHaveAttribute("data-tooltip", "资料库");
  await expect(button).not.toHaveAttribute("title");
  await button.hover();
  const tooltip = page.locator(".app-tooltip");
  await expect(tooltip).toHaveCount(0);
  await expect(tooltip).toBeVisible({ timeout: 2000 });
  await expect(tooltip).toHaveText("资料库");
  await expect(tooltip).toHaveRole("tooltip");
  await expect(tooltip).toHaveCSS("border-top-width", "0px");
  await expect(tooltip).toHaveCSS("box-shadow", /rgba?\(/);
  await expect(tooltip).toHaveCSS("transform", "none");

  const box = (await tooltip.boundingBox())!;
  const anchor = (await button.boundingBox())!;
  expect(box.y + box.height).toBeLessThanOrEqual(anchor.y);
  expect(box.x).toBeGreaterThanOrEqual(8);
  expect(box.x + box.width).toBeLessThanOrEqual((await page.viewportSize())!.width - 8);

  await page.mouse.move(500, 300);
  await expect(tooltip).toHaveCount(0);
  const classes = await page.evaluate(() => (window as any).__tooltipClasses as string[]);
  expect(classes.some(name => name.includes("app-tooltip-enter-active"))).toBe(true);
  expect(classes.some(name => name.includes("app-tooltip-enter-from"))).toBe(true);
  expect(classes.some(name => name.includes("app-tooltip-leave-active"))).toBe(true);

  const back = page.getByRole("button", { name: "后退", exact: true });
  await back.hover();
  await expect(tooltip).toBeVisible({ timeout: 2000 });
  await expect(tooltip).toHaveText("后退 Alt + ←");
  await expect(tooltip.locator("kbd")).toHaveText("Alt + ←");
});
