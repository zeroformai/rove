import { expect, test } from "@playwright/test";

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
