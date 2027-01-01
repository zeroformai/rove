import { expect, test } from "@playwright/test";

test.beforeEach(async ({ page }) => {
  await page.route("**/favicon.ico", route => route.abort());
});

test("sidebar scrollbar stays hidden until the list scrolls", async ({
  page,
}) => {
  await page.goto("/");
  const list = page.locator(".space-list").first();
  await expect(list).not.toHaveClass(/scrolling/);
  // Let the mount-time scroll restoration pass before simulating a scroll.
  await page.waitForTimeout(120);
  await list.evaluate((element) => element.dispatchEvent(new Event("scroll")));
  await expect(list).toHaveClass(/scrolling/);
  // The bar fades out shortly after the last scroll event.
  await expect(list).not.toHaveClass(/scrolling/, { timeout: 2500 });
});

test("the tab list softens both edges with scroll depth while the ambient bar fades", async ({
  page,
}) => {
  await page.setViewportSize({ width: 480, height: 400 });
  await page.goto("/");
  for (let index = 0; index < 6; index++) {
    await page.keyboard.press("Control+t");
    await page.getByRole("combobox").fill(`https://example.com/${index}`);
    await page.keyboard.press("Enter");
  }
  const list = page.locator(".space-list").first();
  await expect
    .poll(async () =>
      list.evaluate((element) => element.scrollHeight > element.clientHeight),
    )
    .toBe(true);
  const topBlur = () =>
    list.evaluate((element) => Number(getComputedStyle(element, "::before").opacity));
  const bottomBlur = () =>
    list.evaluate((element) => Number(getComputedStyle(element, "::after").opacity));
  await expect.poll(topBlur).toBe(0);
  await expect.poll(bottomBlur).toBe(1);
  await expect(list).toHaveCSS("mask-position", "0% 100%, 0% 0%");
  await expect(list).toHaveCSS("mask-size", /, 100% 100%$/);
  await list.hover();
  await page.mouse.wheel(0, 120);
  await expect(list).toHaveClass(/scrolling/);
  await expect.poll(topBlur).toBe(1);
  await expect(list).toHaveCSS("mask-position", "0% 0%, 0% 0%");
  await expect(list).not.toHaveClass(/scrolling/, { timeout: 2500 });
  await expect.poll(topBlur).toBe(1);

  await list.evaluate((element) => { element.scrollTop = 20; });
  await expect.poll(topBlur).toBeCloseTo(0.5);
  await page.mouse.wheel(0, -120);
  await expect.poll(topBlur).toBe(0);
  await expect(list).toHaveCSS("mask-position", "0% 100%, 0% 0%");

  await list.evaluate((element) => { element.scrollTop = element.scrollHeight - element.clientHeight - 20; });
  await expect.poll(bottomBlur).toBeCloseTo(0.5);
  await list.evaluate((element) => { element.scrollTop = element.scrollHeight; });
  await expect.poll(bottomBlur).toBe(0);
  await expect.poll(topBlur).toBe(1);
  await expect(list).toHaveCSS("mask-size", /, 100% calc\(100% \+ 18px\)$/);
});

test("library scroll areas use the ambient sidebar scrollbar", async ({ page }) => {
  await page.setViewportSize({ width: 480, height: 400 });
  await page.goto("/");
  for (let index = 0; index < 6; index++) {
    await page.keyboard.press("Control+t");
    await page.getByRole("combobox").fill(`https://example.com/library/${index}`);
    await page.keyboard.press("Enter");
  }
  await page.getByRole("button", { name: "资料库" }).click();
  const panel = page.locator(".library-panel");
  await panel.locator("nav").getByRole("button", { name: "标签页" }).click();
  await expect(panel.locator(".library-category")).toHaveCount(1);
  const list = panel.locator(".library-category .library-list");
  await expect
    .poll(() => list.evaluate((element) => element.scrollHeight > element.clientHeight))
    .toBe(true);
  await expect(list).not.toHaveClass(/scrolling/);
  const scrollbar = () =>
    list.evaluate((element) => ({
      width: getComputedStyle(element).scrollbarWidth,
      bar: getComputedStyle(element, "::-webkit-scrollbar").width,
    }));
  expect(await scrollbar()).toEqual({ width: "auto", bar: "10px" });

  await page.waitForTimeout(120);
  await list.hover();
  await page.mouse.wheel(0, 80);
  await expect(list).toHaveClass(/scrolling/);
  await expect(list).not.toHaveClass(/scrolling/, { timeout: 2500 });

  const nav = panel.locator(".library-nav-scroll");
  expect(await nav.evaluate((element) => getComputedStyle(element, "::-webkit-scrollbar").width)).toBe("10px");
  await panel.locator("nav").getByRole("button", { name: "工作区" }).click();
  await expect(panel.locator(".library-category")).toHaveCount(1);
  const board = panel.locator(".space-board");
  await expect
    .poll(() => board.evaluate((element) => element.scrollWidth > element.clientWidth))
    .toBe(true);
  expect(await board.evaluate((element) => ({
    horizontal: getComputedStyle(element, "::-webkit-scrollbar").height,
    vertical: getComputedStyle(element.querySelector(".space-pages")!, "::-webkit-scrollbar").width,
  }))).toEqual({ horizontal: "10px", vertical: "10px" });

  await board.evaluate((element) => {
    element.scrollLeft = 80;
    element.querySelector<HTMLElement>(".space-pages")!.scrollTop = 80;
  });
  await expect(board).toHaveClass(/scrolling/);
  await expect(panel.locator(".space-pages.scrolling")).not.toHaveCount(0);
  await expect(board).not.toHaveClass(/scrolling/, { timeout: 2500 });
  await expect(panel.locator(".space-pages.scrolling")).toHaveCount(0);
});
