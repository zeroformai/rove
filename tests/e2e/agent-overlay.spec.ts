import { expect, test } from "@playwright/test";
import { readFileSync } from "node:fs";

const overlay = readFileSync("native/src/agent-overlay.js", "utf8");
const agentPage = readFileSync("native/src/agent-page.js", "utf8");

test.beforeEach(async ({ page }) => {
  // Capture the closed shadow root inside this isolated test fixture only.
  await page.evaluate(() => {
    const attach = Element.prototype.attachShadow;
    Element.prototype.attachShadow = function(init) {
      return (window as any).root = attach.call(this, init);
    };
  });
});

test("only Agent presses animate the MCP cursor", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.setContent('<button onclick="this.nextElementSibling.value++">Count</button><output>0</output>');
  await page.evaluate(`(${overlay})({scope:"test", activity:{agent:"Agent", action:"Click"}})`);
  // Inspect the animation in the same task so a slow test runner can't miss it.
  const run = (params: object) => page.evaluate(`(async () => {
    const response = await (${agentPage})({
      scope:"test", snapshot:"snapshot", url:location.href, expires:Date.now()+10000, ...${JSON.stringify(params)}
    });
    if (response.error) throw new Error(response.error);
    return root.querySelector("svg").getAnimations().map(a => a.effect.getTiming().iterations);
  })()`);
  await run({ op: "snapshot", offset: 0 });
  expect(await run({ op: "click", element: 1, prepare: true })).toEqual([]);
  const idle = () => page.evaluate(() => {
    const arrow = (window as any).root.querySelector("svg");
    return getComputedStyle(arrow).transform === "none" && !arrow.getAnimations().length;
  });
  // Click at the Agent's exact position, between preparation and commit.
  await page.locator("button").hover();
  await page.mouse.down();
  expect(await idle()).toBe(true);
  await page.mouse.up();
  await expect(page.locator("output")).toHaveText("1");
  expect(await idle()).toBe(true);

  expect(await run({ op: "click", element: 1 })).toEqual([1]);
  await expect(page.locator("output")).toHaveText("2");
  await expect.poll(idle).toBe(true);
  expect(await run({ op: "pointer", points: [[10, 10]], pressCount: 0 })).toEqual([]);
  expect(await run({ op: "pointer", points: [[10, 10]], pressCount: 2 })).toEqual([2]);
  await expect.poll(idle).toBe(true);
  await page.emulateMedia({ reducedMotion: "reduce" });
  expect(await run({ op: "click", element: 1 })).toEqual([]);
  await expect(page.locator("output")).toHaveText("3");
});

test("MCP cursor follows an eased arc without intercepting page input", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.setContent(`<style>button {position:fixed;inset:0;width:100%;height:100%}
    input {position:fixed;top:80%;left:80%}</style>
    <button onclick="this.textContent='clicked'">Page</button><input>`);
  const show = (action: string) => page.evaluate(`(${overlay})({
    scope:"test", activity:{agent:"ChatGPT", action:${JSON.stringify(action)}}, language:"zh-CN"
  })`);
  await show("Planning next step");
  await page.mouse.click(640, 42);
  await expect(page.locator("button")).toHaveText("clicked");
  await show("填写搜索框");
  const result = await page.evaluate(async () => {
    const { root, __roveActivity } = window as any;
    const input = document.querySelector("input")!;
    const motion = __roveActivity.move(input);
    const cursor = root.querySelector("main");
    const arrow = cursor.querySelector("svg");
    const lean = arrow.getAnimations()[0].effect.getKeyframes().map((frame: Keyframe) => parseFloat(String(frame.rotate)));
    const frames = cursor.getAnimations()[0].effect.getKeyframes();
    const path = frames.map((frame: Keyframe) => new DOMMatrix(String(frame.transform)));
    const a = path[0], b = path[path.length - 1];
    // An S curve can cross the straight line at its midpoint.
    const bend = Math.max(...path.map((point: DOMMatrix, i: number) => {
      const t = i / (path.length - 1);
      return Math.hypot(point.m41 - a.m41 - t * (b.m41 - a.m41), point.m42 - a.m42 - t * (b.m42 - a.m42));
    }));
    await motion;
    const rect = input.getBoundingClientRect();
    return {
      lean,
      resting: getComputedStyle(arrow).rotate,
      bend,
      target: [rect.x + rect.width / 2, rect.y + rect.height / 2],
      end: [b.m41, b.m42],
      hit: document.elementFromPoint(b.m41, b.m42) === input,
      hosts: document.querySelectorAll("html > div").length,
    };
  });
  expect(result.hosts).toBe(1);
  expect(result.lean[1]).toBeGreaterThan(0);
  expect(result.lean[2]).toBeLessThan(0);
  expect(result.resting).toBe("none");
  expect(result.bend).toBeGreaterThan(5);
  expect(result.bend).toBeLessThanOrEqual(60.01);
  expect(result.end).toEqual(result.target);
  const labels = () => page.evaluate(() => {
    const section = (window as any).root.querySelector("section");
    return [section.textContent, section.getAnimations({ subtree: true }).length];
  });
  await expect.poll(labels).toEqual(["ChatGPT填写搜索框", 0]);
  await show("正在搜索");
  await show("查看结果");
  await expect.poll(labels).toEqual(["ChatGPT查看结果", 0]);
  const longStep = "正在检查页面中的按钮和输入框，确认它们在不同窗口宽度下都能正常显示";
  const sizes = await page.evaluate(async action => {
    const { root, __roveActivity } = window as any;
    const background = root.querySelector(".backdrop");
    const measure = () => [background.offsetWidth, background.offsetHeight];
    const start = measure();
    __roveActivity.update("test", { agent: "ChatGPT", action });
    const exit = root.querySelector(".step").getAnimations()[0];
    await new Promise(resolve => exit.addEventListener("finish", resolve, { once: true }));
    const resize = background.getAnimations()[0];
    resize.pause();
    resize.currentTime = resize.effect.getTiming().duration / 4;
    const middle = measure();
    resize.finish();
    return [start, middle, measure()];
  }, longStep);
  for (const axis of [0, 1]) {
    expect(sizes[1][axis]).toBeGreaterThan(sizes[0][axis]);
    expect(sizes[1][axis]).toBeLessThan(sizes[2][axis]);
  }
  await expect.poll(labels).toEqual(["ChatGPT" + longStep, 0]);
  expect(result.hit).toBe(true);
  await page.mouse.click(result.end[0], result.end[1]);
  await page.keyboard.type("user input");
  await expect(page.locator("input")).toHaveValue("user input");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await show("完成");
  const reduced = await page.evaluate(async () => {
    const { root, __roveActivity } = window as any;
    await __roveActivity.move(document.querySelector("button"));
    const cursor = root.querySelector("main");
    const rect = cursor.getBoundingClientRect();
    return [cursor.getAnimations({ subtree: true }).length, rect.x, rect.y, cursor.querySelector(".activity").textContent];
  });
  expect(reduced).toEqual([0, 640, 410, "完成"]);
  await page.evaluate(() => (window as any).__roveActivity.close("test"));
  await expect(page.locator("html > div")).toHaveCount(0);
});
