import { test, expect } from "@playwright/test";

test("Library searches history and switches between media and downloads", async ({ page }) => {
  await page.route("**/favicon.ico", route => route.abort());
  await page.goto("/");
  await page.keyboard.press("Control+t");
  await page.getByRole("combobox").fill("https://library.example/alpha");
  await page.getByRole("combobox").press("Enter");
  await page.evaluate(() => window.__ERA_RECEIVE__?.({
    type: "downloads", items: ["notes.pdf", "photo.png", "sample.mp4"].map(filename => ({
      id: filename, filename, path: filename, state: "finished", exists: true,
      url: "https://library.example/" + filename, started: 1000, total: 1024, received: 1024,
    })),
  }));
  const panel = page.locator(".library-panel");
  const button = (name: string) => panel.getByRole("button", { name, exact: true });
  await page.getByRole("button", { name: "资料库" }).click();
  await expect(panel.getByText("library.example/alpha")).toBeVisible();
  await panel.getByRole("searchbox").fill("beta");
  await expect(panel.getByText("没有匹配的历史记录")).toBeVisible();
  await button("媒体").click();
  await expect(panel.getByRole("searchbox")).toHaveValue("");
  await expect(panel.locator(".library-grid button")).toHaveCount(2);
  await button("筛选").click();
  await button("图片").click();
  await expect(panel.locator(".library-grid button")).toHaveAccessibleName("photo.png");
  await button("下载").click();
  await expect(panel.locator(".library-row")).toHaveCount(3);
  await panel.getByRole("searchbox").fill(".pdf");
  await expect(panel.locator(".library-row")).toContainText("notes.pdf");
  await button("返回").click();
  await expect(panel).toHaveCount(0);
  await expect(page.getByRole("button", { name: "资料库" })).toBeFocused();
});

test("Library combines download types, dates and search while keeping results visible", async ({ page }) => {
  await page.goto("/");
  await page.evaluate(() => window.__ERA_RECEIVE__?.({
    type: "downloads", items: ["report.PDF", "old.pdf", "photo.png", "media.mp4", "test.exe", "archive.zip", "song.mp3"].map(filename => ({
      id: filename, filename, path: filename, state: "finished", exists: true, url: "https://library.example/" + filename,
      started: 1000, finished: filename === "old.pdf" ? 1000 : Math.floor(Date.now() / 1000), total: 1024, received: 1024,
    })),
  }));
  await page.getByRole("button", { name: "资料库" }).click();
  const panel = page.locator(".library-panel");
  const rows = panel.locator(".library-row");
  const button = (name: string) => panel.getByRole("button", { name, exact: true });
  await button("下载").click();
  await button("筛选").click();
  await expect(panel.getByRole("group", { name: "文件类型" }).getByRole("button")).toHaveCount(6);
  await expect(rows.first()).toBeInViewport();
  await button("文档").click();
  await expect(rows).toHaveCount(2);
  await button("下载时间").click();
  await button("今天").click();
  await expect(rows).toContainText("report.PDF");
  await button("文件类型").click();
  await button("图片").click();
  await expect(rows).toHaveCount(2);
  await button("下载时间").click();
  await button("本周").click();
  await expect(button("今天")).toHaveAttribute("aria-pressed", "false");
  await button("完成").click();
  await panel.getByRole("searchbox").fill("photo");
  await expect(rows).toContainText("photo.png");
  await panel.locator(".library-filter").click();
  await button("清除筛选").click();
  await page.keyboard.press("Escape");
  await expect(panel.getByRole("searchbox")).toHaveValue("photo");
  await panel.getByRole("searchbox").fill("");
  await expect(rows).toHaveCount(7);
});

test("Library icons animate on activation, replay, and respect reduced motion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/");
  await page.getByRole("button", { name: "资料库" }).click();
  const nav = page.locator(".library-rail nav");
  const history = nav.getByRole("button", { name: "历史记录" });
  const lid = history.locator('[data-n="lid"]');
  const lift = () => lid.evaluate(el => new DOMMatrix(getComputedStyle(el).transform).m42);
  await history.hover();
  expect(await lift()).toBe(0);
  await history.click();
  await expect.poll(lift).toBeLessThan(-1);
  await expect.poll(lift).toBe(0);
  await history.press("Enter");
  await expect.poll(lift).toBeLessThan(-1);

  const download = nav.getByRole("button", { name: "下载" });
  const arrow = download.locator(".download-arrow");
  await download.click();
  await expect(arrow).not.toHaveCSS("transform", "none");
  await expect(arrow).toHaveCSS("transform", "none");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await download.click();
  await expect(arrow).not.toHaveClass(/playing/);
  await expect(download).toHaveAttribute("aria-pressed", "true");
});

test("Library selection slides without overshoot and retargets from its current position", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/");
  await page.getByRole("button", { name: "资料库" }).click();
  await expect(page.locator(".sidebar-track")).toHaveCSS("width", "418px");
  const nav = page.locator(".library-rail nav");
  const selection = nav.locator(".library-selection");
  const result = await nav.evaluate(async el => {
    const mark = el.querySelector(".library-selection")!;
    const items = el.querySelectorAll("button");
    const y = (element: Element) => element.getBoundingClientRect().top;
    const start = y(mark), end = y(items[0]);
    items[0].click();
    await Promise.resolve();
    const move = mark.getAnimations()[0];
    move.pause();
    const duration = Number(move.effect!.getTiming().duration);
    const progress = [0, .25, .5, .75, 1].map(fraction => {
      move.currentTime = duration * fraction;
      return (y(mark) - start) / (end - start);
    });
    move.currentTime = duration * .25;
    const mid = y(mark);
    items[4].click();
    await Promise.resolve();
    return { progress, jump: Math.abs(y(mark) - mid) };
  });
  expect(result.progress[1]).toBeGreaterThan(.25);
  expect(result.progress).toEqual([...result.progress].sort((a, b) => a - b));
  expect(result.progress[0]).toBeCloseTo(0);
  expect(result.progress.at(-1)).toBeCloseTo(1);
  expect(result.jump).toBeLessThan(1);
  const offset = () => selection.evaluate(mark => Math.abs(mark.getBoundingClientRect().top -
    mark.parentElement!.querySelector('[aria-pressed="true"]')!.getBoundingClientRect().top));
  await expect.poll(offset).toBeLessThan(.1);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 1000, height: 450 });
  await nav.getByRole("button", { name: "媒体" }).click();
  await expect.poll(offset).toBeLessThan(.1);
});

test("Library content follows the selected direction and fades without bouncing", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/");
  await page.getByRole("button", { name: "资料库" }).click();
  const panel = page.locator(".library-content");
  const nav = page.locator(".library-rail nav");
  for (const [name, direction] of [["媒体", -1], ["工作区", 1]] as const) {
    await nav.getByRole("button", { name }).click();
    const frames = await panel.evaluate(async pane => {
      const live = pane.querySelector(".library-category:not([inert])")!;
      const old = pane.querySelector(".library-category[inert]")!;
      for (let i = 0; i < 5 && !old.getAnimations().length; i++)
        await new Promise(requestAnimationFrame);
      return [live, old].map(layer => {
        const animations = layer.getAnimations();
        animations.forEach(animation => animation.pause());
        const samples = [0, .25, .5, .75, 1].map(fraction => {
          for (const animation of animations)
            animation.currentTime = Number(animation.effect!.getTiming().duration) * fraction;
          const style = getComputedStyle(layer);
          return { y: new DOMMatrix(style.transform).m42, opacity: Number(style.opacity) };
        });
        animations.forEach(animation => animation.finish());
        return samples;
      });
    });
    for (const [i, samples] of frames.entries()) {
      const y = samples.map(frame => frame.y * direction);
      expect(y).toEqual([...y].sort((a, b) => a - b));
      expect(y[0]).toBeCloseTo(i === 0 ? -28 : 0);
      expect(y.at(-1)).toBeCloseTo(i === 0 ? 0 : 28);
      expect(samples[0].opacity).toBeCloseTo(i);
      expect(samples[2].opacity).toBeGreaterThan(0);
      expect(samples[2].opacity).toBeLessThan(1);
      expect(samples.at(-1)!.opacity).toBeCloseTo(1 - i);
    }
    await expect(panel.locator(".library-category")).toHaveCount(1);
    await expect(panel.getByRole("searchbox")).toBeFocused();
  }
  await nav.evaluate(el => {
    const buttons = el.querySelectorAll("button");
    buttons[1].click();
    requestAnimationFrame(() => buttons[5].click());
  });
  await expect(panel.getByRole("searchbox", { name: "搜索历史记录" })).toBeFocused();
  await expect(panel.locator(".library-category")).toHaveCount(1);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await nav.getByRole("button", { name: "下载" }).click();
  expect(await panel.locator(".library-category").count()).toBe(1);
  expect(await panel.locator(".library-category").evaluate(el => el.getAnimations().length)).toBe(0);
});
