import { expect, test } from "@playwright/test";

test("the overview star and triangle tilt and return without moving the box or dot", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/");
  const button = page.getByRole("button", { name: "资料库", exact: true });
  const box = button.locator("svg > path");
  const group = button.locator("svg > g");
  const star = group.locator(".treasure-star");
  const dot = group.locator("circle");
  const dotStart = await dot.boundingBox();
  const start = await box.boundingBox();
  const resting = (await star.boundingBox())!;
  await expect(group).toHaveCSS("clip-path", /^url\(/);
  expect(resting.y + resting.height).toBeGreaterThan(start!.y);
  await button.hover();
  const tilts = await group.evaluate(el => Array.from(el.querySelectorAll("path"), piece => {
    const animation = piece.getAnimations()[0]!;
    animation.pause();
    const effect = animation.effect as KeyframeEffect;
    const { duration, delay, easing, direction, iterations } = effect.getTiming();
    animation.currentTime = delay + Number(duration);
    return { duration, delay, easing, direction, iterations, end: effect.getKeyframes().at(-1)?.transform, box: getComputedStyle(piece).transformBox };
  }));
  expect(tilts.map(tilt => tilt.delay)).toEqual([0, 60]);
  expect(tilts[0]!.end).toContain("42deg");
  expect(tilts[1]!.end).toBe("rotate(30deg)");
  for (const tilt of tilts) {
    expect(tilt.easing).toContain("cubic-bezier");
    expect(tilt).toMatchObject({ direction: "alternate", iterations: 2, duration: 380, box: "fill-box" });
  }
  expect(await dot.boundingBox()).toEqual(dotStart);
  await expect(group).toHaveCSS("transform", "none");
  const turning = (await star.boundingBox())!;
  expect(turning.y + turning.height / 2).toBeLessThan(resting.y + resting.height / 2);
  expect(await box.boundingBox()).toEqual(start);
  await page.mouse.move(400, 200);
  await button.hover();
  const count = () => group.evaluate(el => el.getAnimations({ subtree: true }).length);
  expect(await count()).toBe(2);
  await group.evaluate(el => el.getAnimations({ subtree: true }).forEach(animation => animation.finish()));
  await expect.poll(count).toBe(0);
  expect(await star.boundingBox()).toEqual(resting);
  await page.mouse.move(400, 200);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await button.hover();
  expect(await count()).toBe(0);
});

test("Space switcher buttons respond to pressing and respect reduced motion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/");
  const trigger = page.locator(".browser-menu-trigger");
  await trigger.hover();
  await page.mouse.down();
  await expect(trigger).toHaveCSS("scale", "0.97");
  await page.mouse.up();
  await expect(trigger).toHaveCSS("scale", "none");

  const work = page.getByRole("menuitem", { name: "工作区 Work", exact: true });
  await work.hover();
  await work.evaluate((button) => {
    button.addEventListener("transitionrun", (event) => {
      if (event.propertyName === "scale") button.dataset.scaleTransition = "true";
    });
  });
  await page.mouse.down();
  await expect(work).toHaveAttribute("data-scale-transition", "true");
  await expect(work).toHaveCSS("scale", "0.97");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(work).toHaveCSS("scale", "none");
  await page.mouse.up();
  await expect(page.locator(".sidebar-header .space-name")).toHaveText("Work");
});
