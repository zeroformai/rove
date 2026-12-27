import { chooseBrowserMenuItem, openBrowserMenu } from "./browser-menu";
import { expect, test, type Page } from "@playwright/test";
import { initialState } from "../../src/lib/preview";

const currentName = (page: Page) => page.locator('.sidebar-header .space-name');
async function wheel(page: Page, dx: number, dy = 0, mode = 0, selector = ".sidebar") {
  return page.locator(selector).evaluate((target, { dx, dy, mode }) => {
    const event = new WheelEvent("wheel", { deltaX: dx, deltaY: dy, deltaMode: mode, bubbles: true, cancelable: true });
    target.dispatchEvent(event);
    return event.defaultPrevented;
  }, { dx, dy, mode });
}
async function offset(page: Page) {
  return page.locator(".space-track").evaluate((e) => new DOMMatrixReadOnly(getComputedStyle(e).transform).m41);
}
async function settled(page: Page) {
  await expect(page.locator(".space-tracking, .space-settling")).toHaveCount(0);
  await expect(page.locator(".space-list")).toHaveCount(1);
}
async function packets(page: Page, deltas: number[]) {
  await page.locator(".sidebar").evaluate(async (target, deltas) => {
    for (const dx of deltas) {
      target.dispatchEvent(new WheelEvent("wheel", { deltaX: dx, bubbles: true, cancelable: true }));
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
  }, deltas);
}

test.beforeEach(async ({ page }) => {
  // Space interactions do not depend on live favicons or external network timing.
  await page.route("**/favicon.ico", (route) => route.abort());
  await page.goto("/");
});

test("the Space editor pushes the tab list left and slides back to the right", async ({ page }) => {
  const track = page.locator(".sidebar-page-track");
  const editor = page.getByRole("dialog", { name: "编辑空间", exact: true });
  await currentName(page).click();
  const sample = () => track.evaluate((element) => {
    const animation = element.getAnimations()[0]!;
    const frames = (animation.effect as KeyframeEffect).getKeyframes();
    animation.currentTime = 55;
    const left = new DOMMatrixReadOnly(getComputedStyle(element).transform).m41;
    animation.finish();
    return { from: frames[0]!.transform, to: frames[1]!.transform, left, width: element.clientWidth };
  });
  const opening = await sample();
  expect(opening.from).toBe("translateX(0px)");
  expect(opening.to).toBe(`translateX(${-opening.width}px)`);
  expect(opening.left).toBeLessThan(0);
  expect(opening.left).toBeGreaterThan(-opening.width);
  await expect(editor.getByRole("textbox", { name: "工作区名称" })).toBeFocused();
  await expect(page.locator(".sidebar-tabs-page")).toHaveAttribute("inert", "");

  await page.keyboard.press("Escape");
  const closing = await sample();
  expect(closing.from).toBe(opening.to);
  expect(closing.to).toBe(opening.from);
  expect(closing.left).toBeGreaterThan(-closing.width);
  expect(closing.left).toBeLessThan(0);
  await expect(editor).toHaveCount(0);
  await expect(currentName(page)).toBeFocused();
});

test("the color wheel repaints for depth changes but keeps its dots when moving a knob", async ({ page }) => {
  await currentName(page).click();
  await page.getByRole("button", { name: "主题…", exact: true }).click();
  const canvas = page.locator(".color-wheel canvas");
  await expect(canvas).toBeVisible();
  await expect.poll(() => canvas.getAttribute("width")).not.toBeNull();
  const draws = await canvas.evaluate(async element => {
    const context = (element as HTMLCanvasElement).getContext("2d")!;
    const fill = context.fill.bind(context);
    let dots = 0;
    context.fill = () => { dots++; fill(); };
    const knob = element.parentElement!.querySelector<HTMLButtonElement>(".wheel-knob")!;
    const oldStyle = knob.style.cssText;
    knob.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    await Promise.resolve();
    const moved = knob.style.cssText !== oldStyle;
    const hueDots = dots;
    const shade = document.querySelector<HTMLInputElement>('.space-look input[type="range"]')!;
    shade.value = Number(shade.value) > 0.5 ? "0.2" : "0.8";
    shade.dispatchEvent(new Event("input", { bubbles: true }));
    await Promise.resolve();
    return { moved, hueDots, depthDots: dots - hueDots };
  });
  expect(draws.moved).toBe(true);
  expect(draws.hueDots).toBe(0);
  expect(draws.depthDots).toBeGreaterThan(0);
});

test("Space effects animate the whole theme card and keep slider thumbs inset", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await currentName(page).click();
  await page.getByRole("button", { name: "主题…", exact: true }).click();
  const panel = page.getByRole("region", { name: "Space 主题" });
  const toggle = panel.getByRole("button", { name: "效果" });
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  const sample = () => toggle.evaluate(async (button) => {
    const fold = document.getElementById(button.getAttribute("aria-controls")!)!;
    const card = button.closest<HTMLElement>(".space-form-theme")!;
    const start = card.offsetHeight;
    button.click();
    await Promise.resolve();
    getComputedStyle(fold).gridTemplateRows;
    const transitions = fold.getAnimations();
    const height = transitions.find((animation) =>
      animation instanceof CSSTransition && animation.transitionProperty === "grid-template-rows",
    );
    if (!height) throw Error("Expected a row-height transition");
    for (const transition of transitions) transition.currentTime = 60;
    const middle = card.offsetHeight;
    for (const transition of transitions) transition.finish();
    return { start, middle, end: card.offsetHeight };
  });
  const opened = await sample();
  expect(opened.middle).toBeGreaterThan(opened.start);
  expect(opened.middle).toBeLessThan(opened.end);
  for (const name of ["明暗", "清透", "颗粒"]) {
    const slider = panel.getByRole("slider", { name, exact: true });
    await expect(slider).toHaveCSS("padding-left", "4px");
    await expect(slider).toHaveCSS("padding-right", "4px");
    await slider.focus();
    await slider.press("End");
    await expect(slider).toHaveValue("1");
    await slider.press("Home");
    await expect(slider).toHaveValue("0");
  }
  const closed = await sample();
  expect(closed.middle).toBeLessThan(closed.start);
  expect(closed.middle).toBeGreaterThan(closed.end);
  expect(closed.end).toBe(opened.start);
  await expect(panel.getByRole("slider", { name: "清透" })).toHaveCount(0);
});

test("Space theme buttons smoothly enter and leave hover", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await currentName(page).click();
  await page.getByRole("button", { name: "主题…", exact: true }).click();
  const panel = page.getByRole("region", { name: "Space 主题" });
  const swatch = panel.locator(".look-swatch").first();
  const disclosure = panel.getByRole("button", { name: "效果" });
  for (const { button, property } of [{ button: swatch, property: "transform" },
    { button: disclosure, property: "background-color" }]) {
    await button.evaluate((element, property) => {
      const button = element as HTMLElement;
      button.dataset.hoverTransitions = "0";
      button.addEventListener("transitionend", (event) => {
        if (event.target === button && event.propertyName === property)
          button.dataset.hoverTransitions = String(Number(button.dataset.hoverTransitions) + 1);
      });
    }, property);
    await button.hover();
    await expect(button).toHaveAttribute("data-hover-transitions", "1");
    await page.mouse.move(2, 2);
    await expect(button).toHaveAttribute("data-hover-transitions", "2");
  }
  await page.emulateMedia({ reducedMotion: "reduce" });
  await swatch.hover();
  await expect(swatch).toHaveCSS("transform", "none");
});

test("Space effects open and close immediately when motion is reduced", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await currentName(page).click();
  await page.getByRole("button", { name: "主题…", exact: true }).click();
  const panel = page.getByRole("region", { name: "Space 主题" });
  const toggle = panel.getByRole("button", { name: "效果" });
  const fold = panel.locator(".look-effects-fold");
  await expect(fold).toHaveCSS("grid-template-rows", "0px");
  await toggle.click();
  await expect(panel.getByRole("slider", { name: "清透" })).toBeVisible();
  expect(await fold.evaluate(el => parseFloat(getComputedStyle(el).transitionDuration))).toBeLessThan(0.001);
  await toggle.click();
  await expect(fold).toHaveCSS("grid-template-rows", "0px");
  await expect(fold).toHaveAttribute("inert", "");
});

test("a right swipe drags the editor and exits without switching Spaces", async ({ page }) => {
  await chooseBrowserMenuItem(page, "工作区 Work");
  await settled(page);
  await currentName(page).click();
  const track = page.locator(".sidebar-page-track");
  const editor = page.getByRole("dialog", { name: "编辑空间", exact: true });
  const remaining = () => track.evaluate(e => new DOMMatrixReadOnly(getComputedStyle(e).transform).m41 + e.clientWidth);
  await expect.poll(remaining).toBe(0);
  const shortSwipe = await editor.locator(".space-form-scroll").evaluate(async (form) => {
    const event = new WheelEvent("wheel", { deltaX: -28, bubbles: true, cancelable: true });
    form.dispatchEvent(event);
    await Promise.resolve();
    const track = form.closest(".sidebar-page-track")!;
    return { prevented: event.defaultPrevented, remaining: new DOMMatrixReadOnly(getComputedStyle(track).transform).m41 + track.clientWidth };
  });
  expect(shortSwipe).toEqual({ prevented: true, remaining: 28 });
  await expect.poll(remaining).toBe(0);
  await expect(editor).toBeVisible();
  expect(await wheel(page, 0, 80, 0, ".space-form-scroll")).toBe(false);
  await page.locator(".sidebar").evaluate(async (target) => {
    // End the vertical wheel sequence before starting a separate swipe.
    await new Promise((resolve) => setTimeout(resolve, 270));
    for (const dx of [-18, -40, -52, -32, -17, -11, -7, -3]) {
      target.dispatchEvent(new WheelEvent("wheel", { deltaX: dx, bubbles: true, cancelable: true }));
      await new Promise((resolve) => setTimeout(resolve, 18));
    }
  });
  await expect(editor).toHaveCount(0);
  await expect(page.locator(".sidebar-editor-page")).toHaveCount(0);
  await expect(currentName(page)).toHaveText("Work");
  await expect(currentName(page)).toBeFocused();
});

test("creation follows a held right swipe, keeps a cancelled draft and consumes return inertia", async ({ page }) => {
  await chooseBrowserMenuItem(page, "工作区 Studio");
  await settled(page);
  const contact = (down: boolean) => page.evaluate(down => window.__ERA_RECEIVE__?.({ type: "touchpadContact", down }), down);
  await contact(true);
  await wheel(page, 300);
  await contact(false);
  const field = page.getByRole("textbox", { name: "工作区名称" });
  await field.fill("临时草稿");
  const track = page.locator(".sidebar-page-track");
  const pull = () => track.evaluate(el => el.clientWidth + new DOMMatrixReadOnly(getComputedStyle(el).transform).m41);
  await expect.poll(pull).toBe(0);
  await contact(true);
  await wheel(page, -28, 0, 0, ".space-form-scroll");
  await page.waitForTimeout(300);
  expect(await pull()).toBe(28);
  await wheel(page, -12);
  expect(await pull()).toBe(40);
  await contact(false);
  await expect.poll(pull).toBe(0);
  await expect(field).toHaveValue("临时草稿");
  await contact(true);
  await wheel(page, -140);
  await page.waitForTimeout(300);
  expect(await pull()).toBe(140);
  await contact(false);
  await wheel(page, -120);
  await expect(field).toHaveCount(0);
  await settled(page);
  await expect(currentName(page)).toHaveText("Studio");
  await expect(currentName(page)).toBeFocused();
});

test("a real horizontal wheel gesture tracks the neighboring list and lands once", async ({ page }) => {
  const bounds = await page.locator(".sidebar-header").boundingBox();
  await page.mouse.move(bounds!.x + 50, bounds!.y + 15);
  await page.mouse.wheel(100, 0);
  // Capture the drag in one frame; sequential round trips can outlast release.
  const shown = await page.locator(".space-track").evaluate((track) => {
    const incoming = document.querySelector('[data-space-id="work"]')!;
    return { offset: new DOMMatrixReadOnly(getComputedStyle(track).transform).m41,
      name: document.querySelector('.sidebar-header .space-name')!.textContent,
      inert: incoming.hasAttribute("inert"), hidden: incoming.getAttribute("aria-hidden"),
      x: incoming.getBoundingClientRect().x };
  });
  expect(shown).toEqual({ offset: -100, name: "Personal", inert: true, hidden: "true", x: 146 });
  await expect(currentName(page)).toHaveText("Work");
  await expect(page.locator("html")).toHaveAttribute("data-color", "sage");
  // Descending packets in one turn are consumed even after the switch.
  await packets(page, [50, 30, 15, 5]);
  await settled(page);
  await expect(currentName(page)).toHaveText("Work");
});

test("a decaying touchpad stream commits before its inertia tail ends", async ({ page }) => {
  const result = await page.locator(".sidebar").evaluate(async (target) => {
    const names: string[] = [];
    let handoff: number | undefined, expectedHandoff: number | undefined, travel = 0;
    for (const dx of [12, 28, 42, 38, 30, 22, 16, 11, 7, 4, 2, 1, 0.5, 0.25]) {
      travel += dx;
      target.dispatchEvent(new WheelEvent("wheel", { deltaX: dx, bubbles: true, cancelable: true }));
      await new Promise((resolve) => setTimeout(resolve, 20));
      names.push(document.querySelector(".sidebar-header .space-name")!.textContent!);
      const animation = document.querySelector(".space-track")!.getAnimations()[0];
      if (handoff === undefined && animation) {
        const first = (animation.effect as KeyframeEffect).getKeyframes()[0]!;
        handoff = new DOMMatrixReadOnly(String(first.transform)).m41;
        expectedHandoff = 240 - travel;
      }
    }
    return { names, handoff, expectedHandoff };
  });
  expect(result.names.slice(0, 3)).toEqual(["Personal", "Personal", "Personal"]);
  expect(result.names.slice(6)).toEqual(Array(8).fill("Work"));
  // The spring must include the triggering packet, even before Vue paints it.
  expect(result.handoff).toBeCloseTo(result.expectedHandoff!, 0);
  await settled(page);
  await expect(currentName(page)).toHaveText("Work");
});

for (const gesture of [
  { name: "edge", deltas: [-12, -28, -42, -38, -30, -22, -16, -11, -7, -4, -2, -1, -0.5, -0.25] },
  { name: "small drag", deltas: [2, 4, 6, 5.5, 4, 3, 2, 1.5, 1, 0.7, 0.4, 0.2, 0.1, 0.05] },
  { name: "noisy edge", deltas: [-8, -18, -30, -28, -22, -24, -18, -14, -15, -11, -8, -9, -6, -4] },
]) {
  test(`${gesture.name} springs home while inertia packets are still arriving`, async ({ page }) => {
    const result = await page.locator(".sidebar").evaluate(async (target, deltas) => {
      const frames: { tracking: boolean; settling: boolean; offset: number }[] = [];
      for (const dx of deltas) {
        target.dispatchEvent(new WheelEvent("wheel", { deltaX: dx, bubbles: true, cancelable: true }));
        await new Promise((resolve) => setTimeout(resolve, 20));
        frames.push({ tracking: Boolean(document.querySelector(".space-tracking")),
          settling: Boolean(document.querySelector(".space-settling")),
          offset: new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".space-track")!).transform).m41 });
      }
      return frames;
    }, gesture.deltas);
    expect(result.slice(7).every((frame) => !frame.tracking)).toBe(true);
    expect(result[7]!.settling).toBe(true);
    expect(Math.abs(result.at(-1)!.offset)).toBeLessThan(Math.abs(result[6]!.offset) / 2);
    await settled(page);
    await expect(currentName(page)).toHaveText("Personal");
  });
}

test("a stopped drag starts returning within three frames without a momentum tail", async ({ page }) => {
  const result = await page.locator(".sidebar").evaluate(async (target) => {
    target.dispatchEvent(new WheelEvent("wheel", { deltaX: 40, bubbles: true, cancelable: true }));
    await new Promise((resolve) => setTimeout(resolve, 55));
    return { tracking: Boolean(document.querySelector(".space-tracking")),
      offset: new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".space-track")!).transform).m41 };
  });
  expect(result.tracking).toBe(false);
  expect(Math.abs(result.offset)).toBeLessThan(40);
  await settled(page);
  await expect(currentName(page)).toHaveText("Personal");
});

test("a new same-speed drag takes over a returning list after a brief pause", async ({ page }) => {
  const delta = await page.locator(".sidebar").evaluate(async (target) => {
    target.dispatchEvent(new WheelEvent("wheel", { deltaX: 40, bubbles: true, cancelable: true }));
    await new Promise((resolve) => setTimeout(resolve, 70));
    const track = document.querySelector(".space-track")!;
    const animation = track.getAnimations()[0]!;
    animation.pause(); await animation.ready;
    const before = new DOMMatrixReadOnly(getComputedStyle(track).transform).m41;
    target.dispatchEvent(new WheelEvent("wheel", { deltaX: 40, bubbles: true, cancelable: true }));
    await new Promise(requestAnimationFrame);
    return { moved: new DOMMatrixReadOnly(getComputedStyle(track).transform).m41 - before,
      tracking: Boolean(document.querySelector(".space-tracking")) };
  });
  expect(delta.tracking).toBe(true);
  expect(delta.moved).toBeCloseTo(-40, 0);
  await settled(page);
});

test("a fresh same-direction impulse can interrupt the previous tail", async ({ page }) => {
  const names = await page.locator(".sidebar").evaluate(async (target) => {
    const names: string[] = [];
    // A little jitter stays in the old tail; the 14px push starts another swipe.
    for (const dx of [12, 28, 42, 38, 30, 22, 16, 7, 2, 1, 3, 2, 1, 14, 28, 42, 30, 18, 8, 3, 1]) {
      target.dispatchEvent(new WheelEvent("wheel", { deltaX: dx, bubbles: true, cancelable: true }));
      await new Promise((resolve) => setTimeout(resolve, 20));
      names.push(document.querySelector(".sidebar-header .space-name")!.textContent!);
    }
    return names;
  });
  expect(names.slice(6, 13)).toEqual(Array(7).fill("Work"));
  expect(names.at(-1)).toBe("Studio");
  await settled(page);
});

test("exposing a whole neighbor commits immediately and consumes the remaining drag", async ({ page }) => {
  const result = await page.locator(".sidebar").evaluate(async (target) => {
    target.dispatchEvent(new WheelEvent("wheel", { deltaX: 250, bubbles: true, cancelable: true }));
    await new Promise(requestAnimationFrame);
    return { name: document.querySelector(".sidebar-header .space-name")!.textContent,
      tracking: Boolean(document.querySelector(".space-tracking")) };
  });
  expect(result).toEqual({ name: "Work", tracking: false });
  await packets(page, [100, 100, 50, 20, 5]);
  await settled(page);
  await expect(currentName(page)).toHaveText("Work");
});

test("small drags spring home; an easy flick lands and a reversed flick cancels", async ({ page }) => {
  const pulled = await page.locator(".sidebar").evaluate(async sidebar => {
    sidebar.dispatchEvent(new WheelEvent("wheel", { deltaX: 30, bubbles: true, cancelable: true }));
    await Promise.resolve();
    return new DOMMatrixReadOnly(getComputedStyle(sidebar.querySelector(".space-track")!).transform).m41;
  });
  expect(pulled).toBe(-30);
  await settled(page);
  await expect(currentName(page)).toHaveText("Personal");
  await page.waitForTimeout(260);
  await packets(page, [10, 15]);
  await expect(currentName(page)).toHaveText("Work");
  await settled(page);
  await page.waitForTimeout(260);
  await packets(page, [110, -12]);
  await settled(page);
  await expect(currentName(page)).toHaveText("Work");
});

test("vertical intent locks for the gesture and Ctrl wheel keeps its default", async ({ page }) => {
  expect(await wheel(page, 1, 12)).toBe(false);
  expect(await wheel(page, 120, 0)).toBe(false);
  await expect(page.locator(".space-tracking")).toHaveCount(0);
  await expect(currentName(page)).toHaveText("Personal");
  const prevented = await page.locator(".sidebar").evaluate((e) => {
    const event = new WheelEvent("wheel", { deltaX: 200, ctrlKey: true, bubbles: true, cancelable: true });
    e.dispatchEvent(event); return event.defaultPrevented;
  });
  expect(prevented).toBe(false);
});

test("one Space per swipe persists and locks both directions until the next contact", async ({ page }) => {
  const toggle = page.getByRole("switch", { name: "每次滑动只切换一个工作区", exact: true });
  const open = async () => {
    await chooseBrowserMenuItem(page, "设置");
    await page.getByRole("button", { name: "工作区", exact: true }).click();
  };
  const contact = (down: boolean) => page.evaluate(down => window.__ERA_RECEIVE__?.({ type: "touchpadContact", down }), down);
  await open();
  await expect(toggle).not.toBeChecked();
  await toggle.click();
  await expect(toggle).toBeChecked();
  await page.reload();
  await expect(currentName(page)).toHaveText("Personal");
  for (const [dx, name] of [[300, "Work"], [300, "Studio"], [-300, "Work"], [-300, "Personal"]] as const) {
    await contact(true);
    await wheel(page, dx);
    await expect(currentName(page)).toHaveText(name);
    await page.waitForTimeout(300);
    await wheel(page, dx);
    await wheel(page, -dx);
    await contact(false);
    await wheel(page, dx);
    await settled(page);
    await expect(currentName(page)).toHaveText(name);
    await expect(page.locator(".space-form")).toHaveCount(0);
  }
  await open();
  await expect(toggle).toBeChecked();
  await toggle.click();
  await expect(toggle).not.toBeChecked();
  await page.reload();
  await contact(true);
  await wheel(page, 300);
  await expect(currentName(page)).toHaveText("Work");
  await page.waitForTimeout(300);
  await wheel(page, 300);
  await expect(currentName(page)).toHaveText("Studio");
  await contact(false);
});

test("landing on the last Space requires a fresh contact before pulling to create", async ({ page }) => {
  await chooseBrowserMenuItem(page, "工作区 Work");
  await settled(page);
  const contact = (down: boolean) => page.evaluate(down => window.__ERA_RECEIVE__?.({ type: "touchpadContact", down }), down);
  await contact(true);
  await wheel(page, 300);
  await expect(currentName(page)).toHaveText("Studio");
  await wheel(page, 5);
  await wheel(page, 300);
  await expect(page.locator(".space-create-pull")).toHaveCount(0);
  await page.waitForTimeout(350);
  await wheel(page, 300);
  await expect(page.locator(".space-create-pull")).toHaveCount(0);
  await contact(false);
  await wheel(page, 240);
  await settled(page);
  await expect(page.locator(".space-form")).toHaveCount(0);
  await expect(currentName(page)).toHaveText("Studio");
  await contact(true);
  await wheel(page, 300);
  await expect(page.locator(".space-create-pull.ready")).toBeVisible();
  await contact(false);
  await expect(page.getByRole("heading", { name: "创建 Space" })).toBeVisible();
});

test("pulling past the last Space previews creation, allows reversal and opens a blank draft on release", async ({ page }) => {
  await chooseBrowserMenuItem(page, "工作区 Studio");
  await settled(page);
  const preview = await page.locator(".sidebar").evaluate(async (target) => {
    const pull = async (deltaX: number) => {
      target.dispatchEvent(new WheelEvent("wheel", { deltaX, bubbles: true, cancelable: true }));
      await Promise.resolve();
      const badge = target.querySelector(".space-create-pull")!;
      return badge.classList.contains("ready") ? "ready" : Number(badge.querySelector("[stroke-dashoffset]")!.getAttribute("stroke-dashoffset"));
    };
    return [await pull(50), await pull(50), await pull(200), await pull(-200)];
  });
  expect(preview[0]).toBeGreaterThan(preview[1] as number);
  expect(preview[2]).toBe("ready");
  expect(preview[3]).toBe(preview[1]);
  await settled(page);
  await expect(currentName(page)).toHaveText("Studio");
  await wheel(page, 300);
  await expect(page.getByRole("heading", { name: "创建 Space" })).toBeVisible();
  await expect(page.getByRole("textbox", { name: "工作区名称" })).toHaveValue("");
  await page.keyboard.press("Escape");
  await expect(currentName(page)).toHaveText("Studio");
});

test("the creation ring retracts in place and both stages use the Space accent", async ({ page }) => {
  await chooseBrowserMenuItem(page, "工作区 Studio");
  await settled(page);
  const contact = (down: boolean) => page.evaluate(down => window.__ERA_RECEIVE__?.({ type: "touchpadContact", down }), down);
  await contact(true);
  await wheel(page, 120);
  const badge = page.locator(".space-create-pull");
  const accent = await badge.evaluate(el => {
    const sample = document.createElement("span");
    sample.style.color = "var(--accent)";
    el.append(sample);
    const color = getComputedStyle(sample).color;
    sample.remove();
    return color;
  });
  await expect(badge.locator("[stroke-dashoffset]")).toHaveCSS("stroke", accent);
  const frames = await badge.evaluate(async el => {
    const arc = el.querySelector("[stroke-dashoffset]")!;
    const offset = () => parseFloat(getComputedStyle(arc).strokeDashoffset);
    const start = offset(), left = el.getBoundingClientRect().left;
    window.__ERA_RECEIVE__?.({ type: "touchpadContact", down: false });
    await new Promise(requestAnimationFrame);
    const animation = arc.getAnimations()[0]!;
    animation.pause();
    animation.currentTime = Number(animation.effect!.getTiming().duration) / 2;
    const middle = offset(), movement = el.getBoundingClientRect().left - left;
    animation.finish();
    return { start, middle, end: offset(), movement };
  });
  expect(frames.middle).toBeGreaterThan(frames.start);
  expect(frames.middle).toBeLessThan(1);
  expect(frames.end).toBe(1);
  expect(frames.movement).toBe(0);
  await expect(badge).toHaveCount(0);
  await contact(true);
  await wheel(page, 300);
  await expect(badge.locator("circle")).toHaveCSS("fill", accent);
});

test("touchpad contact keeps the same pull through deceleration, pauses and threshold jitter", async ({ page }) => {
  await chooseBrowserMenuItem(page, "工作区 Studio");
  await settled(page);
  const contact = (down: boolean) => page.evaluate(down => window.__ERA_RECEIVE__?.({ type: "touchpadContact", down }), down);
  await contact(true);
  await packets(page, [10, 35, 30, 15, 8, 3]);
  const badge = page.locator(".space-create-pull");
  const feather = page.locator(".space-feather");
  await expect(feather).toHaveCSS("transition-duration", "0.09s");
  await page.waitForTimeout(350);
  await expect(feather).toHaveCSS("mask-position", "100% 0px");
  await expect(badge).toBeVisible();
  const width = await page.locator(".sidebar").evaluate(el => el.getBoundingClientRect().width);
  await wheel(page, width * 0.85 - 100);
  await expect(badge).toHaveClass(/ready/);
  await page.waitForTimeout(500);
  await wheel(page, -4);
  await expect(badge).toHaveClass(/ready/);
  await expect(currentName(page)).toHaveText("Studio");
  await contact(false);
  await expect(page.getByRole("heading", { name: "创建 Space" })).toBeVisible();
  const slide = () => page.locator(".sidebar-page-track").evaluate(el => {
    const animation = el.getAnimations()[0]!;
    const frames = (animation.effect as KeyframeEffect).getKeyframes();
    animation.finish();
    return frames.map(frame => frame.transform);
  });
  const opening = await slide();
  expect(opening).toEqual(["translateX(0px)", `translateX(${-await page.locator(".sidebar-page-track").evaluate(el => el.clientWidth)}px)`]);
  await page.keyboard.press("Escape");
  expect(await slide()).toEqual(opening.reverse());
  await expect(page.locator(".space-form")).toHaveCount(0);
  await wheel(page, 300);
  await expect(badge).toHaveCount(0);
});

test("first and last spaces rubber band without wrapping; notched wheels switch once", async ({ page }) => {
  await wheel(page, -300);
  expect(await offset(page)).toBeGreaterThan(0);
  expect(await offset(page)).toBeLessThan(120);
  await settled(page);
  await expect(currentName(page)).toHaveText("Personal");
  await chooseBrowserMenuItem(page, "工作区 Studio");
  await settled(page);
  await page.waitForTimeout(260);
  await wheel(page, 100);
  expect(await offset(page)).toBeLessThan(0);
  expect(await offset(page)).toBeGreaterThan(-120);
  await settled(page);
  await expect(currentName(page)).toHaveText("Studio");
  await page.waitForTimeout(260);
  await wheel(page, -1, 0, 1);
  await wheel(page, -2, 0, 1);
  await expect(currentName(page)).toHaveText("Work");
  await settled(page);
});

test("new input picks up a settling list from its presentation position", async ({ page }) => {
  await wheel(page, 40);
  await expect(page.locator(".space-settling")).toHaveCount(1);
  await page.locator(".space-track").evaluate(async (e) => {
    const animation = e.getAnimations()[0]!;
    animation.pause(); await animation.ready; animation.currentTime = 50;
  });
  const before = await offset(page);
  expect(before).toBeLessThan(0);
  // A reversal begins another gesture while the previous spring is still displayed.
  await wheel(page, -5);
  const after = await offset(page);
  expect(after).toBeCloseTo(before + 5, 0);
  await settled(page);
  await expect(currentName(page)).toHaveText("Personal");
});

test("click/keyboard switches slide by a sidebar width and background colors retarget continuously", async ({ page }) => {
  await chooseBrowserMenuItem(page, "工作区 Work");
  await page.locator(".space-track").evaluate(async (e) => {
    const animation = e.getAnimations()[0]!;
    animation.pause(); await animation.ready; animation.currentTime = 80;
  });
  const before = await offset(page);
  expect(before).toBeGreaterThan(0);
  await page.locator(".browser-shell").evaluate(async (e) => {
    const a = e.getAnimations().find((a) => (a.effect as KeyframeEffect).getKeyframes().some((k) => "backgroundColor" in k))!;
    a.pause(); await a.ready; a.currentTime = 70;
  });
  const color = await page.locator(".browser-shell").evaluate((e) => getComputedStyle(e).backgroundColor);
  await page.keyboard.press("Control+3");
  await expect(currentName(page)).toHaveText("Studio");
  const keyframes = await page.locator(".browser-shell").evaluate((e) => (e.getAnimations()[0]!.effect as KeyframeEffect).getKeyframes());
  expect(keyframes[0]?.backgroundColor).toBe(color);
  const start = await page.locator(".space-track").evaluate((e) => {
    const frames = (e.getAnimations()[0]!.effect as KeyframeEffect).getKeyframes();
    return new DOMMatrixReadOnly(String(frames[0]?.transform)).m41;
  });
  expect(start).toBeCloseTo(before + 240, 0);
  await settled(page);
  await expect(page.locator(".browser-shell")).toHaveCSS("background-color", "rgb(232, 221, 253)");
});

test("space scroll positions survive switches and the browser menu scrolls through long workspace lists", async ({ page }) => {
  const state = initialState();
  for (let i = 0; i < 40; i++) state.tabs.push({ id: `extra-${i}`, spaceId: "personal", title: `Extra ${i}`, url: "https://example.com", pinned: false });
  for (let i = 0; i < 15; i++) state.spaces.push({ id: `space-${i}`, name: `Space ${i}`, color: "sky" });
  await page.evaluate((state) => window.__ERA_RECEIVE__?.({ type: "state", state }), state);
  await page.locator('[data-space-id="personal"]').evaluate((e) => { e.scrollTop = 350; });
  await page.keyboard.press("Control+2");
  await settled(page);
  await page.keyboard.press("Control+1");
  await settled(page);
  expect(await page.locator('[data-space-id="personal"]').evaluate((e) => e.scrollTop)).toBe(350);
  await page.setViewportSize({ width: 800, height: 420 });
  const menu = await openBrowserMenu(page);
  const bounds = (await menu.boundingBox())!;
  expect(bounds.y).toBeGreaterThanOrEqual(0);
  await page.keyboard.press("End");
  const last = menu.getByRole("menuitem", { name: "工作区 Space 14", exact: true });
  await expect(last).toBeFocused();
  await expect(last).toBeInViewport();
  await expect(menu.getByRole("menuitem", { name: "工作区 Personal", exact: true })).toHaveAttribute("aria-current", "true");
  expect(await wheel(page, 120, 0, 0, ".browser-menu-scroll")).toBe(false);
  await expect(currentName(page)).toHaveText("Personal");
});

test("reduced motion keeps lists still and switches with a same-place cross-fade", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await wheel(page, 100);
  expect(await offset(page)).toBe(0);
  await expect(currentName(page)).toHaveText("Personal");
  await expect(page.locator('[data-space-id="work"]')).toHaveCSS("opacity", "0");
  await expect(currentName(page)).toHaveText("Work");
  await expect(page.locator(".space-settling")).toHaveCount(1);
  const transforms = await page.locator(".space-list").evaluateAll((lists) => lists.map((e) => getComputedStyle(e).transform));
  expect(transforms.every((t) => t === "none")).toBe(true);
  await settled(page);
  expect(await page.locator(".browser-shell").evaluate((e) => e.getAnimations().length)).toBe(0);
});

test("switching back restores the tab each space was showing", async ({ page }) => {
  // Personal opens on its New Tab page, not on its first tab.
  await expect(page.locator('[data-space-id="personal"] .tab-row.selected')).toHaveAttribute("data-tab-id", "start");
  await page.keyboard.press("Control+2");
  await settled(page);
  await expect(currentName(page)).toHaveText("Work");
  await page.keyboard.press("Control+1");
  await settled(page);
  await expect(currentName(page)).toHaveText("Personal");
  await expect(page.locator('[data-space-id="personal"] .tab-row.selected')).toHaveAttribute("data-tab-id", "start");
});

test("opening an overlay cancels an unfinished swipe without changing space", async ({ page }) => {
  await wheel(page, 110);
  await page.keyboard.press("Control+t");
  await expect(page.getByRole("combobox")).toBeVisible();
  await settled(page);
  await expect(currentName(page)).toHaveText("Personal");
  await page.keyboard.press("Escape");
});

test("a cancelled reduced-motion gesture leaves the current list fully visible", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  const result = await page.locator(".sidebar").evaluate(async (target) => {
    target.dispatchEvent(new WheelEvent("wheel", { deltaX: 30, bubbles: true, cancelable: true }));
    await new Promise((resolve) => setTimeout(resolve, 170));
    const panes = Array.from(document.querySelectorAll(".space-list"));
    return panes.map((pane) => ({
      name: pane.getAttribute("aria-label"),
      opacity: getComputedStyle(pane).opacity,
      timeBasedAnimations: pane.getAnimations().filter((animation) => animation.timeline === document.timeline).length,
    }));
  });
  expect(result).toEqual([{ name: "Personal", opacity: "1", timeBasedAnimations: 0 }]);
});

test("same-color native state broadcasts leave the background animation alone", async ({ page }) => {
  const state = initialState();
  state.tabs.find((t) => t.id === "start")!.title = "Updated page title";
  await page.evaluate(async (state) => {
    window.__ERA_RECEIVE__?.({ type: "state", state });
    await new Promise(requestAnimationFrame);
  }, state);
  expect(await page.locator(".browser-shell").evaluate((e) => e.getAnimations().length)).toBe(0);
  await chooseBrowserMenuItem(page, "工作区 Work");
  await page.locator(".browser-shell").evaluate(async (e) => {
    const animation = e.getAnimations()[0]!;
    animation.pause(); await animation.ready; animation.currentTime = 70;
    (window as any).__spaceColorAnimation = animation;
  });
  state.activeSpace = "work";
  await page.evaluate(async (state) => {
    window.__ERA_RECEIVE__?.({ type: "state", state });
    await new Promise(requestAnimationFrame);
  }, state);
  expect(await page.locator(".browser-shell").evaluate((e) => e.getAnimations()[0] === (window as any).__spaceColorAnimation)).toBe(true);
});

test("footer dots follow Space clicks, keyboard shortcuts and swipes", async ({ page }) => {
  const dots = page.locator(".space-indicators").getByRole("radio");
  await expect(dots).toHaveCount(3);
  const first = (await dots.first().boundingBox())!;
  const second = (await dots.nth(1).boundingBox())!;
  expect(second.x - first.x).toBe(33);
  for (const dot of [dots.first(), dots.nth(1)]) {
    expect(await dot.evaluate(el => getComputedStyle(el, "::before").width)).toBe("8px");
  }
  await expect(dots.first()).toBeChecked();
  await dots.nth(1).click();
  await expect(currentName(page)).toHaveText("Work");
  await page.keyboard.press("Control+1");
  await expect(dots.first()).toBeChecked();
  await settled(page);
  await wheel(page, 300);
  await expect(dots.nth(1)).toBeChecked();
  await currentName(page).click();
  await expect(dots.last()).toBeDisabled();
});

test("Space dots stay centered clear of the Library button at minimum width and hide for one Space", async ({ page }) => {
  const state = initialState();
  state.sidebarWidth = 192;
  state.spaces = Array.from({ length: 16 }, (_, i) => ({ id: `space-${i}`, name: `Space ${i}`, color: "sky" }));
  state.activeSpace = state.spaces[0]!.id;
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
  const dots = page.locator(".space-dot");
  await expect(dots).toHaveCount(16);
  await expect(page.locator(".sidebar")).toHaveCSS("width", "192px");
  const first = (await dots.first().boundingBox())!;
  const last = (await dots.last().boundingBox())!;
  const footer = page.locator(".workspace-switcher");
  const library = (await footer.getByRole("button", { name: "资料库" }).boundingBox())!;
  const add = footer.getByRole("button", { name: "新建 Space" });
  await expect(add).toBeDisabled();
  expect(last.x + last.width).toBeLessThanOrEqual((await add.boundingBox())!.x);
  expect(first.x).toBeGreaterThanOrEqual(library.x + library.width);
  expect(Math.abs((first.x + last.x + last.width) / 2 - 96)).toBeLessThanOrEqual(1);
  await dots.last().click();
  await expect(currentName(page)).toHaveText("Space 15");
  state.spaces = state.spaces.slice(0, 1);
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
  await expect(dots).toHaveCount(0);
});

test("workspace number hints are off by default without disabling Ctrl shortcuts", async ({ page }) => {
  const hints = page.locator(".workspace-hint");
  await page.keyboard.down("Control");
  await expect(hints).toHaveCount(0);
  await page.keyboard.press("2");
  await expect(currentName(page)).toHaveText("Work");
  await expect(hints).toHaveCount(0);
  await page.keyboard.up("Control");

  await chooseBrowserMenuItem(page, "设置");
  const toggle = page.getByRole("switch", { name: "工作区数字提示" });
  await expect(toggle).toHaveCount(0);
  await page.getByRole("button", { name: "实验性", exact: true }).click();
  await expect(toggle).not.toBeChecked();
});

test("Ctrl shows workspace numbers when enabled without changing the layout or shortcuts", async ({ page }) => {
  const openToggle = async () => {
    await chooseBrowserMenuItem(page, "设置");
    await page.getByRole("button", { name: "实验性", exact: true }).click();
    return page.getByRole("switch", { name: "工作区数字提示" });
  };
  await (await openToggle()).click();
  await page.reload(); // The opt-in should survive a restart in the standalone preview.
  await expect(currentName(page)).toHaveText("Personal");
  const footer = page.locator(".workspace-switcher");
  const hints = footer.locator(".workspace-hint");
  await expect(hints).toHaveCount(0);
  const before = await footer.boundingBox();

  await page.keyboard.down("Control");
  await expect(hints.locator("kbd")).toHaveText(["1", "2", "3"]);
  await expect(hints.locator("kbd").first()).toBeVisible();
  expect(await footer.boundingBox()).toEqual(before);

  await page.keyboard.down("Shift");
  await expect(hints).toHaveCount(0);
  await page.keyboard.up("Shift");
  await expect(hints.locator("kbd")).toHaveText(["1", "2", "3"]);

  await page.keyboard.press("2");
  await expect(currentName(page)).toHaveText("Work");
  await expect(hints.filter({ has: page.locator("kbd", { hasText: "2" }) })).toHaveClass(/is-current/);
  await page.keyboard.up("Control");
  await expect(hints).toHaveCount(0);

  await page.keyboard.down("Control");
  await expect(hints).toHaveCount(3);
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await expect(hints).toHaveCount(0);
  await page.keyboard.up("Control");

  const toggle = await openToggle();
  await expect(toggle).toBeChecked();
  await toggle.click();
  await expect(toggle).not.toBeChecked();
  await page.keyboard.down("Control");
  await expect(hints).toHaveCount(0);
  await page.keyboard.up("Control");
});
