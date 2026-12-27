import { test, expect } from "@playwright/test";
import { initialState } from "../../src/lib/preview";
import type { BrowserState, Layout, Rect } from "../../src/lib/types";

declare global {
  interface Window {
    __windowTest: {
      layout?: Layout;
      chrome?: { maximize: Rect; webCaption?: boolean; viewportWidth: number; anchorLeft: boolean; background: number[]; hover: number[]; foreground: number[]; dragRegions: Rect[]; captionPresentation?: { scale: number; opacity: number } };
      glass: boolean[];
      presented?: { theme?: string; width: number; fonts: string };
      samples: { expected: number; reported: number }[];
      overlays: boolean[];
      layoutCount: number;
      splitCommits: { id: string; other: string; ratio: number }[];
      popupUpdates: number;
      observer?: ResizeObserver;
      paletteReads?: number;
      reduceMotion?: boolean;
      copy?: { requestId: string; text: string };
    };
  }
}

async function nativeShell(page: import("@playwright/test").Page, state: BrowserState) {
  await page.route("**/favicon.ico", route => route.abort());
  await page.addInitScript((state) => {
    window.__ERA_NATIVE__ = true;
    window.__ERA_INITIAL_STATE__ = state;
    window.__windowTest = { samples: [], overlays: [], glass: [], layoutCount: 0, popupUpdates: 0, splitCommits: [] };
    window.ipc = {
      postMessage(message) {
        const command = JSON.parse(message);
        if (command.type === "layout") {
          window.__windowTest.layout = command;
          window.__windowTest.layoutCount++;
        }
        if (command.type === "splitRatio") window.__windowTest.splitCommits.push(command);
        if (command.type === "popupState" && command.popup?.popupArea) window.__windowTest.popupUpdates++;
        if (command.type === "overlay") window.__windowTest.overlays.push(command.visible);
        if (command.type === "windowChrome") window.__windowTest.chrome = command;
        if (command.type === "copyText") window.__windowTest.copy = command;
        if (command.type === "resizeAppearance") window.__windowTest.reduceMotion = command.reduceMotion;
        if (command.type === "glass") {
          window.__windowTest.glass.push(command.enabled);
        }
        if (command.type === "presented") {
          window.__windowTest.presented = {
            theme: document.documentElement.dataset.theme,
            width: document.querySelector(".sidebar-track")!.getBoundingClientRect().width,
            fonts: document.fonts.status,
          };
        }
      },
    };
  }, state);
  await page.goto("/");
  await expect.poll(() => page.evaluate(() => !!window.__windowTest.presented)).toBe(true);
}

test("first render restores the native theme and collapsed sidebar before showing", async ({ page }) => {
  const state = initialState();
  state.theme = "dark";
  state.sidebarCollapsed = true;
  await nativeShell(page, state);
  expect(await page.evaluate(() => window.__windowTest.presented)).toEqual({
    theme: "dark", width: 0, fonts: "loaded",
  });
  expect(await page.evaluate(() => window.__windowTest.layout?.primary.x))
    .toBe((await page.locator(".page-pane > .webview-slot").first().boundingBox())!.x);
  await expect(page.getByRole("navigation", { name: "网页导航" })).toBeVisible();
  await expect(page.getByRole("button", { name: "搜索或输入地址", exact: true })).toBeVisible();
});

test("tab state updates reuse caption colors while theme changes refresh them", async ({ page }) => {
  const state = initialState();
  await page.addInitScript(() => {
    const read = CanvasRenderingContext2D.prototype.getImageData;
    CanvasRenderingContext2D.prototype.getImageData = function (...args: Parameters<typeof read>) {
      window.__windowTest.paletteReads = (window.__windowTest.paletteReads || 0) + 1;
      return read.apply(this, args);
    };
  });
  await nativeShell(page, state);
  const reads = await page.evaluate(() => window.__windowTest.paletteReads);
  expect(reads).toBeGreaterThan(0);
  for (const id of ["github", "wiki", "start", "github"]) {
    state.activeTab = id;
    state.spaces[0]!.activeTab = id;
    await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
    await expect(page.locator('.tab-row.selected')).toHaveAttribute('data-tab-id', id);
  }
  expect(await page.evaluate(() => window.__windowTest.paletteReads)).toBe(reads);
  state.theme = "dark";
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
  await expect.poll(() => page.evaluate(() => window.__windowTest.paletteReads)).toBeGreaterThan(reads!);
});

test("legacy frosted spaces use the single clear appearance and caption alpha", async ({ page }) => {
  const state = initialState();
  const space = state.spaces[0]!;
  Object.assign(space, { translucency: 1, clearGlass: false });
  await nativeShell(page, state);
  const alpha = () => page.evaluate(() => window.__windowTest.chrome?.background[3]);
  await expect(page.locator('.browser-shell')).toHaveClass(/glass/);
  await expect.poll(alpha).toBe(64);
  expect(await page.evaluate(() => window.__windowTest.glass.at(-1))).toBe(true);
  state.activeSpace = 'work';
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: 'state', state }), state);
  await expect.poll(alpha).toBe(255);
  await expect.poll(() => page.evaluate(() => window.__windowTest.glass.at(-1))).toBe(false);
  state.activeSpace = 'personal';
  state.theme = 'dark';
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: 'state', state }), state);
  await expect.poll(alpha).toBe(64);
  space.translucency = 0;
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: 'state', state }), state);
  await expect(page.locator('.browser-shell')).not.toHaveClass(/glass/);
  await expect.poll(alpha).toBe(255);
});

async function pauseFrame(page: import("@playwright/test").Page, state: BrowserState, time = 100) {
  return page.evaluate(async ({ state, time }) => {
    window.__ERA_RECEIVE__!({ type: "state", state });
    await new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
    const shell = document.querySelector<HTMLElement>(".browser-shell")!;
    const animation = shell.getAnimations()[0]!;
    animation.pause();
    await animation.ready;
    animation.currentTime = time;
    const style = getComputedStyle(shell);
    const context = document.createElement("canvas").getContext("2d")!;
    const rgba = (color: string) => {
      context.clearRect(0, 0, 1, 1);
      context.fillStyle = color;
      context.fillRect(0, 0, 1, 1);
      return [...context.getImageData(0, 0, 1, 1).data];
    };
    return {
      color: rgba(style.backgroundColor),
      image: style.backgroundImage,
      start: rgba(style.getPropertyValue("--frame-gradient-start")),
      end: rgba(style.getPropertyValue("--frame-gradient-end")),
      grain: Number(getComputedStyle(shell, "::before").opacity),
      stops: (animation.effect as KeyframeEffect).getKeyframes().map(frame => ({
        start: rgba(String(frame["--frame-gradient-start"])),
        end: rgba(String(frame["--frame-gradient-end"])),
      })),
      glass: window.__windowTest.glass.at(-1),
    };
  }, { state, time });
}

async function finishFrame(page: import("@playwright/test").Page) {
  await page.locator(".browser-shell").evaluate(shell => shell.getAnimations().forEach(animation => animation.finish()));
  await expect.poll(() => page.locator(".browser-shell").evaluate(shell => shell.getAnimations().length)).toBe(0);
}

for (const custom of [false, true]) {
  test(`${custom ? "custom" : "named"} glass spaces interpolate alpha and retain the native blur until opaque`, async ({ page }) => {
    const state = initialState();
    state.spaces[0]!.translucency = 1;
    state.spaces[1]!.translucency = 0.45;
    if (custom) {
      Object.assign(state.spaces[0]!, { hue: 0.6, brightness: 0.2 });
      Object.assign(state.spaces[1]!, { hue: 0.3, brightness: 0.4 });
    }
    await nativeShell(page, state);
    state.activeSpace = "work";
    const betweenGlass = await pauseFrame(page, state);
    expect(betweenGlass.color[3]).toBeGreaterThan(64);
    expect(betweenGlass.color[3]).toBeLessThan(169);
    expect(betweenGlass.glass).toBe(true);
    await finishFrame(page);

    state.activeSpace = "studio";
    const toOpaque = await pauseFrame(page, state);
    expect(toOpaque.color[3]).toBeGreaterThan(169);
    expect(toOpaque.color[3]).toBeLessThan(255);
    expect(toOpaque.glass).toBe(true);
    await finishFrame(page);
    expect(await page.evaluate(() => window.__windowTest.glass.at(-1))).toBe(false);

    state.activeSpace = "personal";
    const toGlass = await pauseFrame(page, state);
    expect(toGlass.color[3]).toBeGreaterThan(64);
    expect(toGlass.color[3]).toBeLessThan(255);
    expect(toGlass.glass).toBe(true);
    await finishFrame(page);
  });
}

test("the shell renders fresh grain on startup and prepares fresh grain when the native window deactivates", async ({ page }) => {
  const state = initialState();
  Object.assign(state.spaces[0]!, { hue: 0.6, brightness: 0.12, grain: 0.8 });
  await nativeShell(page, state);
  const readGrain = () => page.locator(".browser-shell").evaluate(async (shell) => {
    const style = getComputedStyle(shell, "::before");
    const opacity = Number(style.opacity);
    const image = new Image();
    image.src = style.backgroundImage.slice(5, -2);
    await image.decode();
    const sample = document.createElement("canvas");
    sample.width = sample.height = 8;
    sample.getContext("2d")!.drawImage(image, 0, 0);
    return { opacity, pixels: sample.toDataURL() };
  });
  const startup = await readGrain();
  expect(startup.opacity).toBeCloseTo(0.144);

  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  expect(await readGrain()).toEqual(startup);

  await page.evaluate(() => window.__ERA_RECEIVE__!({ type: "windowDeactivated" }));
  const background = await readGrain();
  expect(background.pixels).not.toBe(startup.pixels);
  expect(background.opacity).toBe(startup.opacity);

  await page.reload();
  const reopened = await readGrain();
  expect(reopened.pixels).not.toBe(background.pixels);
  expect(reopened.opacity).toBe(startup.opacity);
});

test("glass gradients and grain retarget from the visible frame, including switches to and from solid colors", async ({ page }) => {
  const state = initialState();
  Object.assign(state.spaces[0]!, { hue: 0.6, brightness: 0.12, hue2: 0.9, brightness2: 0.6, angle: 90, translucency: 0.8, grain: 0.8 });
  Object.assign(state.spaces[1]!, { hue: 0.1, brightness: 0.3, hue2: 0.4, brightness2: 0.5, angle: 30, translucency: 0.2, grain: 0.2 });
  await nativeShell(page, state);
  state.activeSpace = "work";
  const between = await pauseFrame(page, state, 80);
  expect(between.image).toContain("linear-gradient");
  expect(between.start[3]).toBeGreaterThan(102);
  expect(between.start[3]).toBeLessThan(217);
  expect(between.end[3]).toBe(between.start[3]);
  for (const stop of between.stops) {
    expect(between.start).not.toEqual(stop.start);
    expect(between.end).not.toEqual(stop.end);
  }
  expect(between.grain).toBeGreaterThan(0.036);
  expect(between.grain).toBeLessThan(0.144);

  state.activeSpace = "studio";
  const interrupted = await pauseFrame(page, state, 0);
  expect(interrupted.image).toBe(between.image);
  expect(interrupted.grain).toBeCloseTo(between.grain, 5);
  await finishFrame(page);
  await expect(page.locator(".browser-shell")).toHaveCSS("background-image", "none");
  expect(await page.locator(".browser-shell").evaluate(shell => getComputedStyle(shell, "::before").opacity)).toBe("0");
  expect(await page.evaluate(() => window.__windowTest.glass.at(-1))).toBe(false);

  state.activeSpace = "personal";
  const toGradient = await pauseFrame(page, state);
  expect(toGradient.image).toContain("linear-gradient");
  expect(toGradient.start[3]).toBeGreaterThan(102);
  expect(toGradient.start[3]).toBeLessThan(255);
  expect(toGradient.grain).toBeGreaterThan(0);
  expect(toGradient.grain).toBeLessThan(0.144);
  await finishFrame(page);
  expect(await page.locator(".browser-shell").evaluate(shell => Number(getComputedStyle(shell, "::before").opacity))).toBeCloseTo(0.144);
});

test("a quick return to glass cancels the outgoing backdrop shutdown", async ({ page }) => {
  const state = initialState();
  state.spaces[0]!.translucency = 1;
  await nativeShell(page, state);
  state.activeSpace = "work";
  const outgoing = await pauseFrame(page, state, 70);
  state.activeSpace = "personal";
  const returning = await pauseFrame(page, state, 0);
  expect(returning.color).toEqual(outgoing.color);
  await finishFrame(page);
  expect(await page.evaluate(() => window.__windowTest.glass)).toEqual([true]);
});

for (const preference of ["system", "app"] as const) {
  test(`${preference} reduced motion settles an in-progress glass transition and its native backdrop`, async ({ page }) => {
    const state = initialState();
    state.spaces[0]!.translucency = 1;
    await nativeShell(page, state);
    state.activeSpace = "work";
    await pauseFrame(page, state);
    if (preference === "system") await page.emulateMedia({ reducedMotion: "reduce" });
    else {
      state.settings!.reduceMotion = true;
      await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
    }
    await expect.poll(() => page.locator(".browser-shell").evaluate(shell => shell.getAnimations().length)).toBe(0);
    expect(await page.evaluate(() => window.__windowTest.glass.at(-1))).toBe(false);
    state.activeSpace = "personal";
    await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
    await expect(page.locator(".browser-shell")).toHaveClass(/glass/);
    expect(await page.locator(".browser-shell").evaluate(shell => shell.getAnimations().length)).toBe(0);
    expect(await page.evaluate(() => window.__windowTest.glass.at(-1))).toBe(true);
  });
}

test("reduced transparency keeps custom glass gradients opaque", async ({ page }) => {
  const session = await page.context().newCDPSession(page);
  await session.send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-reduced-transparency", value: "reduce" }],
  });
  const state = initialState();
  Object.assign(state.spaces[0]!, { hue: 0.6, brightness: 0.12, hue2: 0.9, brightness2: 0.6, translucency: 1 });
  await nativeShell(page, state);
  await expect(page.locator(".browser-shell")).not.toHaveClass(/glass/);
  expect(await page.evaluate(() => window.__windowTest.glass.at(-1))).toBe(false);
  const alpha = await page.locator(".browser-shell").evaluate(shell => {
    const context = document.createElement("canvas").getContext("2d")!;
    context.fillStyle = getComputedStyle(shell).getPropertyValue("--frame-gradient-start");
    context.fillRect(0, 0, 1, 1);
    return context.getImageData(0, 0, 1, 1).data[3];
  });
  expect(alpha).toBe(255);
});

test("native caption buttons stay inside the page frame alongside the navigation controls", async ({ page }) => {
  await nativeShell(page, initialState());
  for (const width of [1280, 480, 960]) {
    await page.setViewportSize({ width, height: 820 });
    await expect(page.locator(".sidebar-track")).toHaveCSS("width", width === 480 ? "216px" : "240px");
    await expect.poll(() => page.evaluate(() => window.__windowTest.chrome?.viewportWidth)).toBe(width);
    const buttons = await page.locator('.window-controls button').evaluateAll(buttons =>
      buttons.map(button => {
        const { x, y, width, height } = button.getBoundingClientRect();
        return { x, y, width, height };
      }),
    );
    const captionWidth = width === 480 ? 24 : 40;
    expect(buttons).toEqual([0, 1, 2].map(index => ({
      x: width - 5 - (3 - index) * captionWidth, y: 5, width: captionWidth, height: 44,
    })));
    expect(await page.evaluate(() => window.__windowTest.chrome?.maximize)).toEqual(buttons[1]);
    const navigation = (await page.locator('.browser-navigation').boundingBox())!;
    const address = (await page.locator('.address-field').boundingBox())!;
    expect(navigation.y).toBe(9);
    expect(address.y).toBe(9);
    expect(address.height).toBe(36);
    expect(navigation.height).toBe(36);
    expect(address.width).toBeGreaterThan(width === 480 ? 70 : 350);
    expect(navigation.x + navigation.width).toBeLessThan(address.x);
    expect(address.x + address.width).toBeLessThan(buttons[0]!.x);
  }
});

test("native titlebar dragging avoids WebView2 app-region windows and toolbar controls", async ({ page }) => {
  await nativeShell(page, initialState());
  for (const width of [1280, 480, 960]) {
    await page.setViewportSize({ width, height: 820 });
    await expect(page.locator(".sidebar-track")).toHaveCSS("width", width === 480 ? "216px" : "240px");
    await expect.poll(() => page.evaluate(() => window.__windowTest.chrome?.viewportWidth)).toBe(width);
    const regions = await page.evaluate(() => window.__windowTest.chrome!.dragRegions);
    expect(regions.length).toBeGreaterThan(0);
    expect(await page.locator('.titlebar').evaluate(el => getComputedStyle(el).getPropertyValue('app-region'))).not.toBe('drag');
    const controls = await page.locator('.titlebar [data-window-control], .window-controls').evaluateAll(elements => elements.map(el => {
      const { x, y, width, height } = el.getBoundingClientRect();
      return { x, y, width, height };
    }));
    for (const region of regions) {
      for (const control of controls) {
        expect(region.x >= control.x + control.width || region.x + region.width <= control.x
          || region.y >= control.y + control.height || region.y + region.height <= control.y).toBe(true);
      }
    }
  }
});

test("the idle address shows the domain and muted page title, with details on hover or keyboard focus", async ({ page }) => {
  const state = initialState();
  state.activeTab = "github";
  const tab = state.tabs.find(t => t.id === state.activeTab)!;
  Object.assign(tab, { url: "https://zeroformai.com/114514", title: "zeroformai 114514" });
  await nativeShell(page, state);
  const bar = page.locator(".address-bar");
  const label = bar.locator(".address-label");
  const idle = async () => {
    await expect(label).toHaveText("zeroformai.com / zeroformai 114514", { useInnerText: true });
    await expect(bar.locator(".address-title")).toHaveCSS("color", "rgba(0, 0, 0, 0.54)");
    await expect(bar).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
    await expect(bar.locator(".address-tools")).toBeHidden();
    await expect(bar.locator(".address-path")).toBeHidden();
  };
  await idle();
  await bar.hover();
  await expect(label).toHaveText("zeroformai.com/114514", { useInnerText: true });
  await expect(bar.locator(".address-tools")).toBeVisible();
  const icons = await page.locator(".browser-toolbar .icon-button > svg").evaluateAll(nodes =>
    nodes.map(svg => {
      const { x, y, width, height } = svg.getBoundingClientRect();
      const style = getComputedStyle(svg);
      return { x, y, width, height, stroke: style.strokeWidth, cap: style.strokeLinecap };
    }));
  const [sidebar, back, forward, pin, link, more, extension] = icons;
  const { x, ...appearance } = sidebar!;
  for (const { x: _, ...icon } of [pin!, link!, more!, extension!]) expect(icon).toEqual(appearance);
  expect(link!.x - pin!.x).toBe(back!.x - x);
  expect(more!.x - link!.x).toBe(forward!.x - back!.x);
  await expect(bar).not.toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  await page.mouse.move(0, 0);
  await idle();
  await page.locator(".browser-navigation button").last().focus();
  await page.keyboard.press("Tab");
  await expect(bar.locator(".address-field")).toBeFocused();
  await expect(bar.locator(".address-tools")).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(bar.locator(".address-tools button").first()).toBeFocused();
});

test("the address bar keeps web actions separate from address editing", async ({ page }) => {
  await page.goto("/");
  const url = "https://www.example.org:8443/docs/start?q=hello#chapter";
  await page.keyboard.press("Control+l");
  await page.getByRole("combobox").fill(url);
  await page.keyboard.press("Enter");
  const toolbar = page.locator(".page-pane > .titlebar");
  await toolbar.locator(".address-bar").hover();
  await expect(toolbar.locator(".address-label")).toHaveText("example.org:8443/docs/start?q=hello#chapter", { useInnerText: true });
  await expect(toolbar.locator(".address-path")).toHaveText("/docs/start?q=hello#chapter");
  await page.evaluate(() => {
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText: async (text: string) => { document.body.dataset.copied = text; } },
    });
  });
  await toolbar.getByRole("button", { name: "复制链接" }).click();
  await expect(page.locator("body")).toHaveAttribute("data-copied", url);
  const confirmation = toolbar.locator(".address-copy");
  await expect(confirmation).toHaveText("已复制到剪贴板");
  await expect(confirmation.locator("svg")).toBeVisible();
  await expect(toolbar.locator(".address-value")).toHaveCount(0);
  await expect(page.locator(".action-toast")).toHaveCount(0);
  await expect(confirmation).toHaveCount(0);
  await expect(toolbar.locator(".address-label")).toHaveText("example.org:8443/docs/start?q=hello#chapter", { useInnerText: true });
  await toolbar.getByRole("button", { name: "固定标签页" }).click();
  await expect(toolbar.getByRole("button", { name: "取消固定" })).toHaveAttribute("aria-pressed", "true");
  await toolbar.getByRole("button", { name: "标签页菜单" }).click();
  await expect(page.getByRole("menuitem", { name: "复制链接" })).toBeVisible();
  await page.keyboard.press("Escape");
  await toolbar.locator(".address-field").click();
  await expect(page.getByRole("combobox")).toHaveValue(url);
});

test("caption hover fades a rounded inset without changing the button bounds", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/");
  const buttons = page.locator(".window-controls button");
  await expect(buttons).toHaveCount(3);
  const navigation = page.locator(".browser-navigation button").first();
  await navigation.hover();
  const navFill = await navigation.evaluate(el => getComputedStyle(el).backgroundColor);
  for (const [index, button] of (await buttons.all()).entries()) {
    const before = await button.boundingBox();
    const opacity = () => button.evaluate(el => getComputedStyle(el, "::before").opacity);
    await button.hover();
    await expect.poll(opacity).toBe("1");
    const fill = await button.evaluate(el => {
      const style = getComputedStyle(el, "::before");
      return [style.width, style.height, style.borderRadius, style.transitionDuration, style.backgroundColor];
    });
    expect(fill).toEqual(["36px", "36px", "6px", "0.15s", index === 2 ? "rgb(196, 43, 28)" : navFill]);
    if (index === 2) await expect(button.locator("svg")).toHaveCSS("color", "rgb(255, 255, 255)");
    expect(await button.boundingBox()).toEqual(before);
    await page.mouse.move(20, 240);
    await expect.poll(opacity).toBe("0");
  }
});

test("caption buttons press in place and the restore outline follows window state", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/");
  const buttons = page.locator(".window-controls button");
  await expect(buttons).toHaveCount(3);
  for (const button of await buttons.all()) {
    await button.hover();
    const before = await button.boundingBox();
    await page.mouse.down();
    await expect(button.locator("svg")).toHaveCSS("transform", "matrix(0.72, 0, 0, 0.72, 0, 0)");
    expect(await button.boundingBox()).toEqual(before);
    await page.mouse.move(50, 200);
    await page.mouse.up();
    await expect(button.locator("svg")).toHaveCSS("transform", "none");
  }
  const rear = buttons.nth(1).locator(".caption-back");
  await expect(rear).toHaveCSS("opacity", "0");
  await buttons.nth(1).click();
  await expect(rear).toHaveCSS("opacity", "1");
  await expect(rear).toHaveCSS("transition-duration", "0.2s, 0.16s, 0.2s");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.evaluate(() => window.__ERA_RECEIVE__!({ type: "windowState", maximized: false }));
  await expect(rear).toHaveCSS("opacity", "0");
  await expect(page.locator(".window-controls")).not.toHaveClass(/caption-motion/);
  expect(await rear.evaluate(el => el.getAnimations().length)).toBe(0);
});

test("right toolbar actions share the reload press and respect reduced motion", async ({ page }) => {
  const state = initialState();
  state.activeTab = "github";
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await nativeShell(page, state);
  await page.locator(".address-bar").hover();
  const actions = page.locator(".address-tools button, .toolbar-actions .extension-menu-trigger");
  await expect(actions).toHaveCount(4);
  const scales = await actions.evaluateAll(buttons => buttons.map(button => {
    const icon = button.firstElementChild!;
    button.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    icon.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    const animations = icon.getAnimations();
    const press = animations[0]!;
    press.pause();
    press.currentTime = 55;
    const scale = new DOMMatrix(getComputedStyle(icon).transform).a;
    press.finish();
    return { count: animations.length, scale, duration: press.effect!.getTiming().duration };
  }));
  for (const motion of scales) {
    expect(motion.count).toBe(1);
    expect(motion.scale).toBeCloseTo(.72, 1);
    expect(motion.duration).toBe(240);
  }
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect.poll(() => page.evaluate(() => window.__windowTest.reduceMotion)).toBe(true);
  expect(await actions.evaluateAll(buttons => buttons.map(button => {
    (button as HTMLButtonElement).click();
    return button.firstElementChild!.getAnimations().length;
  }))).toEqual([0, 0, 0, 0]);
});

test("copy feedback waits for the latest clipboard receipt and never follows a tab change", async ({ page }) => {
  const state = initialState();
  state.activeTab = "github";
  await page.emulateMedia({ reducedMotion: "reduce" });
  await nativeShell(page, state);
  const bar = page.locator(".address-bar");
  const notice = bar.locator(".address-copy");
  const copy = async () => {
    await bar.hover();
    await bar.getByRole("button", { name: "复制链接" }).click();
    return page.evaluate(() => window.__windowTest.copy!.requestId);
  };
  const reply = (requestId: string, ok: boolean) => page.evaluate(({ requestId, ok }) =>
    window.__ERA_RECEIVE__!({ type: "copyResult", requestId, ok }), { requestId, ok });
  const first = await copy();
  const second = await copy();
  await reply(first, true);
  await expect(notice).toHaveCount(0);
  await reply(second, false);
  await expect(notice).toHaveCount(0);
  await reply(await copy(), true);
  await expect(notice).toHaveText("已复制到剪贴板");
  expect(await notice.evaluate(el => el.getAnimations({ subtree: true }).length)).toBe(0);
  const pending = await copy();
  state.activeTab = "wiki";
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
  await reply(pending, true);
  await expect(notice).toHaveCount(0);
  await expect(bar.locator(".address-host")).toHaveText("en.wikipedia.org");
});

test("narrow split panes keep navigation, address and close controls clickable", async ({ page }) => {
  const state = initialState();
  state.activeTab = "github";
  state.tabs.find(tab => tab.id === "github")!.splitWith = "wiki";
  await page.setViewportSize({ width: 480, height: 400 });
  await nativeShell(page, state);
  for (const pane of await page.locator(".page-pane").all()) {
    await expect(pane.locator(".browser-navigation")).toBeVisible();
    expect(await pane.locator("button").evaluateAll(buttons => buttons.every(button => {
      const rect = button.getBoundingClientRect();
      return rect.width >= 20 && button.contains(document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2));
    }))).toBe(true);
  }
  expect(await page.evaluate(() => window.__windowTest.chrome!.dragRegions.every(r => r.y + r.height <= 64))).toBe(true);
});

test("both address bars follow the native split seam during sidebar capture", async ({ page }) => {
  const state = initialState();
  state.activeTab = "github";
  state.tabs.find(tab => tab.id === "github")!.splitWith = "wiki";
  state.splitRatios = [{ left: "github", right: "wiki", ratio: 0.72 }];
  await nativeShell(page, state);
  const original = await page.locator(".pane-header .address-field").evaluateAll(nodes =>
    nodes.map(node => node.getBoundingClientRect().x));
  for (const width of [384, 480, 320]) {
    const available = 1280 - width - 4 - 2 - 8; // outer inset, borders and divider
    const leftWidth = Math.min(Math.floor(available * 0.72), available - 260);
    const headers = await page.evaluate(({ width, leftWidth }) => {
      window.__ERA_RECEIVE__!({ type: "sidebarResize", resizing: true, width, leftWidth });
      return [...document.querySelectorAll(".page-pane .pane-header")].map(node => {
        const r = node.getBoundingClientRect();
        return [r.x, r.width, node.querySelector(".address-field")!.getBoundingClientRect().x];
      });
    }, { width, leftWidth });
    expect(headers[0]!.slice(0, 2)).toEqual([width + 1, leftWidth]);
    expect(headers[1]!.slice(0, 2)).toEqual([width + leftWidth + 9, available - leftWidth]);
    headers.forEach((header, i) => expect(header[2]).not.toBe(original[i]));
  }
  await page.evaluate(() => window.__ERA_RECEIVE__!({ type: "sidebarResize", width: 240, resizing: false }));
  await expect.poll(() => page.locator(".pane-header .address-field").evaluateAll(nodes =>
    nodes.map(node => node.getBoundingClientRect().x))).toEqual(original);
});

test("titlebar hit regions follow sidebar resizing even when toolbar controls keep their sizes", async ({ page }) => {
  await nativeShell(page, initialState());
  const original = (await page.locator('.browser-navigation').boundingBox())!;
  for (const width of [360, 200, 300]) {
    await page.evaluate(width => window.__ERA_RECEIVE__!({ type: 'sidebarResize', width, resizing: true }), width);
    await expect.poll(async () => (await page.locator('.browser-navigation').boundingBox())!.x).toBe(width + 6);
    expect((await page.locator('.browser-navigation').boundingBox())!.width).toBe(original.width);
    await expect.poll(() => page.evaluate(() => {
      const regions = window.__windowTest.chrome!.dragRegions;
      return [...document.querySelectorAll('.browser-menu-trigger, .browser-navigation, .address-field, .window-controls')].every(element => {
        const control = element.getBoundingClientRect();
        return regions.every(region => region.x >= control.right || region.x + region.width <= control.left
          || region.y >= control.bottom || region.y + region.height <= control.top);
      });
    })).toBe(true);
  }
  await page.evaluate(() => window.__ERA_RECEIVE__!({ type: 'sidebarResize', width: 300, resizing: false }));
});

test("native gradients fill the outer frame and caption ink retains its own alpha", async ({ page }) => {
  const state = initialState();
  Object.assign(state.spaces[0]!, { hue: 0.62, brightness: 0.18, hue2: 0.95, brightness2: 0.58, angle: 125 });
  await nativeShell(page, state);
  const shell = page.locator('.browser-shell');
  await expect(shell).toHaveCSS('clip-path', 'none');
  await expect(shell).toHaveCSS('border-radius', '0px');
  expect(await shell.evaluate(e => getComputedStyle(e).backgroundImage)).toContain('linear-gradient');
  await expect(page.locator('.window-controls svg').first()).toHaveCSS('visibility', 'hidden');
  // Native hover and glyphs are layered over the live gradient, so neither
  // may arrive precomposited onto the space's single fallback color.
  await expect.poll(() => page.evaluate(() => window.__windowTest.chrome?.foreground[3])).toBe(158);
  expect(await page.evaluate(() => window.__windowTest.chrome?.hover[3])).toBe(20);
  await page.evaluate(() => document.documentElement.dataset.theme = 'dark');
  await page.evaluate(() => window.dispatchEvent(new Event('resize')));
  await expect.poll(() => page.evaluate(() => window.__windowTest.chrome?.foreground[3])).toBe(168);
  expect(await page.evaluate(() => window.__windowTest.chrome?.hover[3])).toBe(20);
});

test("the frame stays at 4px while navigation buttons clear the native resize strip", async ({ page }) => {
  await nativeShell(page, initialState());
  await page.setViewportSize({ width: 1280, height: 820 });
  const place = (selector: string) => page.locator(selector).boundingBox();
  await page.evaluate(() => document.documentElement.style.setProperty("--chrome-inset", "6px"));
  const titlebar = (await place(".titlebar"))!;
  const address = (await place(".address-field"))!;
  const navigation = (await place(".browser-navigation"))!;
  const content = (await place(".webview-slot"))!;
  expect(await place(".page-area")).toMatchObject({ y: 4, height: 812 });
  expect(titlebar).toMatchObject({ y: 5, height: 44 });
  expect(address.y).toBeGreaterThanOrEqual(6);
  expect(address.y + address.height).toBeLessThanOrEqual(content.y);
  expect(navigation.y).toBeGreaterThanOrEqual(6);
  expect(navigation.y + navigation.height).toBeLessThanOrEqual(content.y);
  expect(content.y).toBe(titlebar.y + titlebar.height);
  const buttons = await page.locator(".window-controls button").evaluateAll((nodes) =>
    nodes.map((button) => {
      const { y, height } = button.getBoundingClientRect();
      const icon = button.querySelector("svg")!.getBoundingClientRect();
      return { y, height, iconCenter: icon.y + icon.height / 2 };
    }),
  );
  expect(buttons.map(({ y, height }) => ({ y, height }))).toEqual([
    { y: 5, height: 44 },
    { y: 5, height: 44 },
    { y: 5, height: 44 },
  ]);
  const addressCenter = address.y + address.height / 2;
  for (const button of buttons) expect(Math.abs(button.iconCenter - addressCenter)).toBeLessThan(1);
  await page.evaluate(() => document.documentElement.style.setProperty("--chrome-inset", "0px"));
  expect(await place(".titlebar")).toEqual(titlebar);
  expect(await place(".address-field")).toEqual(address);
});

test("navigation and web content share one rounded page frame even for a saved borderless session", async ({ page }) => {
  await page.route("**/favicon.ico", route => route.abort());
  const state = initialState();
  state.borderless = true;
  await nativeShell(page, state);
  const titlebar = (await page.locator('.titlebar').boundingBox())!;
  const name = (await page.locator('.app-name').boundingBox())!;
  const sidebar = (await page.locator('.sidebar-track').boundingBox())!;
  const area = (await page.locator('.page-area').boundingBox())!;
  await expect(page.locator(".page-area > .page-pane > .titlebar + .webview-slot")).toHaveCount(1);
  expect(titlebar).toEqual({ x: 241, y: 5, width: 1034, height: 44 });
  const slot = (await page.locator(".webview-slot").boundingBox())!;
  expect(slot).toEqual({ x: titlebar.x, y: titlebar.y + titlebar.height, width: titlebar.width, height: 766 });
  expect(await page.evaluate(() => window.__windowTest.layout!.primary)).toMatchObject({
    ...slot, corners: [0, 0, 7, 7],
  });
  const logo = (await page.locator('.titlebar-identity .browser-menu-trigger .app-logo').boundingBox())!;
  expect(logo.x).toBe(10);
  expect(name.x).toBeGreaterThan(logo.x + logo.width);
  expect(sidebar).toMatchObject({ x: 0, y: 4, width: 240, height: 816 });
  const heading = (await page.locator('.sidebar-header .space-name').boundingBox())!;
  const favorites = (await page.locator('.favorites').boundingBox())!;
  expect(heading.y).toBeGreaterThanOrEqual(sidebar.y);
  expect(heading.y + heading.height).toBeLessThanOrEqual(favorites.y);
  await expect(page.locator('.sidebar .address-field, .sidebar .browser-navigation, .space-list .space-name')).toHaveCount(0);
  await expect(page.getByRole('button', { name: '折叠侧栏', exact: true })).toHaveCount(0);
  expect(area).toMatchObject({ x: 240, y: 4, width: 1036, height: 812 });
  expect(await page.locator('.page-area').evaluate(e => getComputedStyle(e).borderRadius)).toBe('8px');
  expect(await page.locator('.browser-shell').getAttribute('class')).not.toContain('borderless');
  const content = (await page.locator('.nt-home').boundingBox())!;
  expect(Math.abs(content.x + content.width / 2 - area.x - area.width / 2)).toBeLessThan(1);
});

test("split chrome aligns the panes and relocates native window buttons when the sidebar collapses", async ({ page }) => {
  const state = initialState();
  state.activeTab = "github";
  state.tabs.find((t) => t.id === "github")!.splitWith = "wiki";
  await nativeShell(page, state);
  const left = page.getByRole("region", { name: "左侧窗格" });
  const right = page.getByRole("region", { name: "右侧窗格" });
  const caption = page.locator(".window-controls");
  await expect(page.locator(".titlebar")).toHaveCount(0);
  expect((await left.boundingBox())!.y).toBe((await right.boundingBox())!.y);
  expect((await caption.boundingBox())!.y).toBe((await left.boundingBox())!.y);
  const expanded = (await caption.boundingBox())!;
  expect(expanded.x + expanded.width).toBe((await page.locator(".sidebar-track").boundingBox())!.width - 8);
  await expect.poll(() => page.evaluate(() => window.__windowTest.chrome?.anchorLeft)).toBe(true);

  await page.evaluate((state) => window.__ERA_RECEIVE__!({ type: "state", state }), { ...state, sidebarCollapsed: true, sidebarHidden: true });
  await page.setViewportSize({ width: 480, height: 400 });
  await expect(page.locator(".sidebar-track")).toHaveCSS("width", "0px");
  await expect.poll(() => page.evaluate(() => window.__windowTest.chrome?.anchorLeft)).toBe(false);
  const buttons = (await caption.boundingBox())!;
  const rightPane = (await right.boundingBox())!;
  expect(buttons.x).toBeGreaterThan(rightPane.x);
  expect(buttons.x + buttons.width).toBeLessThan(rightPane.x + rightPane.width);
  await expect.poll(() => page.evaluate(() => {
    const regions = window.__windowTest.chrome?.dragRegions ?? [];
    const controls = [...document.querySelectorAll(".pane-header [data-window-control], .window-controls")]
      .map(el => el.getBoundingClientRect()).filter(rect => rect.width && rect.height);
    return regions.length > 0 && regions.length <= 32 && regions.every(region => controls.every(control =>
      region.x >= control.right || region.x + region.width <= control.x
      || region.y >= control.bottom || region.y + region.height <= control.y));
  })).toBe(true);
  expect((await right.getByRole("button", { name: "关闭分屏" }).boundingBox())!.x).toBeLessThan(buttons.x);
});

test("only newly pinned extensions enter and their icons share navigation press feedback", async ({ page }) => {
  const state = initialState();
  state.extensionPins = [];
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await nativeShell(page, state);
  await page.evaluate(() => window.__ERA_RECEIVE__!({
    type: "extensionsState",
    extensions: {
      items: ["one", "two"].map(id => ({ id, name: id, enabled: true, hasPage: true, version: "1", source: "local" as const })),
      review: null, removal: null, popup: false, busy: false, progress: null, error: null,
    },
  }));
  const icons = page.locator(".pinned-extension .extension-icon");
  const pin = (ids: string[]) => page.evaluate(async state => {
    window.__ERA_RECEIVE__!({ type: "state", state });
    await new Promise(requestAnimationFrame);
    return [...document.querySelectorAll(".pinned-extension .extension-icon")].map(icon => {
      const animations = icon.getAnimations();
      animations.forEach(a => {
        a.currentTime = Number(a.effect!.getTiming().duration) * .55;
        if (new DOMMatrix(getComputedStyle(icon).transform).a <= 1) throw Error("missing spring overshoot");
        a.finish();
      });
      return animations.length;
    });
  }, { ...state, extensionPins: ids });
  expect(await pin(["one"])).toEqual([1]);
  expect(await pin(["one", "two"])).toEqual([0, 1]);
  const press = () => icons.first().evaluate(icon => {
    icon.closest("button")!.click();
    const animation = icon.getAnimations()[0];
    if (!animation) return;
    animation.currentTime = 55;
    const scale = new DOMMatrix(getComputedStyle(icon).transform).a;
    animation.finish();
    return scale;
  });
  expect(await press()).toBeCloseTo(.72, 1);
  const removal = await page.evaluate(async state => {
    const [first, second] = document.querySelectorAll<HTMLElement>(".pinned-extension");
    const start = first.getBoundingClientRect().x;
    window.__ERA_RECEIVE__!({ type: "state", state });
    await new Promise(requestAnimationFrame);
    const leave = second.getAnimations()[0]!;
    leave.pause();
    const at = (time: number) => {
      leave.currentTime = time;
      const style = getComputedStyle(second);
      return { x: first.getBoundingClientRect().x, opacity: Number(style.opacity), scale: Number(style.scale) };
    };
    const samples = { start, shrinking: at(75), closing: at(180), end: at(299) };
    leave.finish();
    return samples;
  }, { ...state, extensionPins: ["one"] });
  expect(removal.shrinking.x).toBeCloseTo(removal.start);
  expect(removal.shrinking.scale).toBeLessThan(1);
  expect(removal.shrinking.opacity).toBeGreaterThan(0);
  expect(removal.shrinking.opacity).toBeLessThan(1);
  expect(removal.closing.opacity).toBe(0);
  expect(removal.closing.x).toBeGreaterThan(removal.start);
  expect(removal.closing.x).toBeLessThan(removal.end.x);
  await expect(icons).toHaveCount(1);
  await page.emulateMedia({ reducedMotion: "reduce" });
  expect(await pin([])).toEqual([]);
  expect(await pin(["two"])).toEqual([0]);
  expect(await press()).toBeUndefined();
});

test("pinned extensions share the split sidebar row without reducing pane height", async ({ page }) => {
  const state = initialState();
  state.activeTab = "github";
  state.tabs.find(t => t.id === "github")!.splitWith = "wiki";
  state.extensionPins = ["one", "two", "three", "four"];
  state.sidebarWidth = 192;
  await page.setViewportSize({ width: 1440, height: 852 });
  await nativeShell(page, state);
  const panes = page.locator(".page-pane");
  const before = await panes.first().boundingBox();
  await page.evaluate(ids => window.__ERA_RECEIVE__!({
    type: "extensionsState",
    extensions: {
      items: ids.map(id => ({ id, name: id, enabled: true, hasPage: true, version: "1", source: "local" as const })),
      review: null, removal: null, popup: true, busy: false, progress: null, error: null,
    },
  }), state.extensionPins);
  await expect(page.locator(".split-window-chrome .pinned-extension")).toHaveCount(4);
  const row = (await page.locator(".titlebar-actions").boundingBox())!;
  const toggle = (await page.locator(".split-sidebar-top > button[aria-label='收起侧栏']").boundingBox())!;
  const menu = (await page.locator(".split-sidebar-top .browser-menu-trigger").boundingBox())!;
  expect(menu.x + menu.width).toBeLessThanOrEqual(toggle.x);
  expect(row.x).toBeGreaterThanOrEqual(toggle.x + toggle.width);
  expect(row.x + row.width).toBeLessThan(before!.x);
  expect(await page.locator(".titlebar-actions button").evaluateAll(buttons => buttons.every(button => {
    const box = button.getBoundingClientRect();
    return box.width >= 16 && button.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2));
  }))).toBe(true);
  for (const pane of await panes.all()) {
    const box = (await pane.boundingBox())!;
    expect(box.y).toBe(row.y);
    expect(box.height).toBe(before!.height);
    expect(box.y).toBe(852 - box.y - box.height);
  }
  await expect.poll(() => page.evaluate(() => window.__windowTest.chrome?.anchorLeft)).toBe(true);
  await expect.poll(() => page.evaluate(() => {
    const actions = document.querySelector(".titlebar-actions")!.getBoundingClientRect();
    return window.__windowTest.chrome?.dragRegions.every(r => r.x >= actions.right || r.x + r.width <= actions.left
      || r.y >= actions.bottom || r.y + r.height <= actions.top);
  })).toBe(true);
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), { ...state, sidebarWidth: 300 });
  await expect.poll(() => page.evaluate(() => {
    const pins = document.querySelector(".titlebar-actions .pinned-extensions")!.getBoundingClientRect();
    const buttons = document.querySelector(".window-controls")!.getBoundingClientRect();
    const x = (pins.right + buttons.left) / 2;
    return buttons.right === 292 && pins.right < buttons.left &&
      window.__windowTest.chrome?.dragRegions.some(r => r.x <= x && r.x + r.width >= x &&
        r.y <= buttons.top + 10 && r.y + r.height >= buttons.top + 10);
  })).toBe(true);
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), { ...state, sidebarCollapsed: true });
  await expect(panes.first().locator(".pinned-extensions")).toBeVisible();
  await expect.poll(() => page.evaluate(() => window.__windowTest.chrome?.anchorLeft)).toBe(false);
  expect((await panes.first().boundingBox())!.height).toBe(before!.height);
  await page.setViewportSize({ width: 600, height: 480 });
  await expect(panes.first().locator(".pinned-extensions")).toBeHidden();
  await expect(panes.first().locator(".address-field")).toBeVisible();
});

test("split captions shrink in place, spring back at the destination and reverse without sliding", async ({ page }) => {
  const single = initialState();
  single.activeTab = "github";
  const split = structuredClone(single);
  split.tabs.find(tab => tab.id === "github")!.splitWith = "wiki";
  await nativeShell(page, single);
  const maximize = page.locator(".window-controls button").nth(1);
  const start = (await maximize.boundingBox())!;
  await page.evaluate(() => {
    const animate = Element.prototype.animate;
    let moves = 0;
    Element.prototype.animate = function (...args: Parameters<Element["animate"]>) {
      const animation = animate.apply(this, args);
      if (this.matches(".window-controls")) {
        animation.pause();
        animation.currentTime = moves++ ? 0 : 40;
      }
      if (this.matches("[data-chrome-motion], [data-chrome-copy]")) {
        // Hold a presentation frame so the assertions don't depend on CPU timing.
        animation.pause();
        animation.currentTime = 40;
      }
      return animation;
    };
  });
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), split);
  const oldTitlebar = page.locator('[data-chrome-copy="titlebar"]');
  const leftHeader = page.locator('[data-chrome-motion="left-pane"]');
  const opacity = (element: import("@playwright/test").Locator) =>
    element.evaluate(node => Number(getComputedStyle(node).opacity));
  await expect(oldTitlebar).toBeAttached();
  await expect.poll(() => opacity(leftHeader)).toBeGreaterThan(0);
  const titlebarOpacity = await opacity(oldTitlebar);
  const leftOpacity = await opacity(leftHeader);
  expect(titlebarOpacity).toBeGreaterThan(0);
  expect(titlebarOpacity).toBeLessThan(1);
  expect(leftOpacity).toBeLessThan(1);
  await expect(page.locator(".chrome-outgoing")).toHaveAttribute("inert", "");
  await expect(page.getByRole("button", { name: "刷新" })).toHaveCount(2);
  expect(await page.evaluate(() => window.__windowTest.chrome?.anchorLeft)).toBe(true);
  const midway = (await maximize.boundingBox())!;
  expect(midway.x).toBeCloseTo(start.x, 1);
  const fading = await page.evaluate(() => window.__windowTest.chrome?.captionPresentation);
  expect(fading!.opacity).toBeGreaterThan(0);
  expect(fading!.opacity).toBeLessThan(1);
  expect(fading!.scale).toBeLessThan(1);
  expect(await page.evaluate(() => window.__windowTest.chrome?.maximize.x)).toBeCloseTo(midway.x);
  const samples = await maximize.evaluate(button => {
    const group = button.parentElement!;
    const move = group.getAnimations()[0]!;
    const at = (fraction: number) => {
      move.currentTime = Number(move.effect!.getTiming().duration) * fraction;
      const style = getComputedStyle(group);
      return { x: button.getBoundingClientRect().x, scale: Number(style.getPropertyValue("--caption-scale")), opacity: Number(style.opacity) };
    };
    const frames = [at(.299), at(.301), at(.68), at(.999)];
    move.currentTime = 40;
    return frames;
  });
  expect(samples[0].x).toBeCloseTo(start.x, 1);
  expect(samples[0].opacity).toBeLessThan(.02);
  expect(samples[1].opacity).toBeLessThan(.02);
  expect(samples[1].x).toBeLessThan((await page.locator(".sidebar-track").boundingBox())!.width);
  expect(samples[2].x).toBeCloseTo(samples[1].x);
  expect(samples[2].scale).toBeGreaterThan(1);
  expect(samples[3].scale).toBeCloseTo(1);
  const slot = (await page.locator(".webview-slot").first().boundingBox())!;
  expect(await page.evaluate(() => window.__windowTest.layout?.primary.y)).toBe(slot.y);

  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), single);
  const newTitlebar = page.locator('[data-chrome-motion="titlebar"]');
  await expect(newTitlebar).toBeAttached();
  expect((await maximize.boundingBox())!.x).toBeCloseTo(midway.x);
  expect(await opacity(page.locator(".window-controls"))).toBeCloseTo(fading!.opacity);
  const restart = await newTitlebar.evaluate(node => {
    const effect = node.getAnimations()[0]!.effect as KeyframeEffect;
    return Number(effect.getKeyframes()[0]!.opacity);
  });
  expect(restart).toBeCloseTo(titlebarOpacity);
  await expect(page.locator(".chrome-outgoing")).toHaveCount(1);
  await expect(page.getByRole("button", { name: "刷新" })).toHaveCount(1);
  expect(await page.evaluate(() => window.__windowTest.chrome?.anchorLeft)).toBe(false);
  await page.evaluate(() => {
    for (const animation of document.getAnimations()) {
      if ((animation.effect as KeyframeEffect).target?.matches("[data-chrome-motion], [data-chrome-copy], .window-controls")) animation.finish();
    }
  });
  await expect(page.locator(".chrome-outgoing")).toHaveCount(0);
  await expect(newTitlebar).toHaveCSS("opacity", "1");

  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect.poll(() => page.evaluate(() => window.__windowTest.reduceMotion)).toBe(true);
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), split);
  await expect.poll(() => leftHeader.evaluate(node => node.getAnimations()[0]?.effect?.getTiming().duration)).toBe(80);
  expect(await maximize.evaluate(node => node.parentElement!.getAnimations().length)).toBe(0);
});

test("sidebar motion reports both pane bounds in the same paint frame, including reversal", async ({ page }) => {
  const state = initialState();
  state.activeTab = "github";
  state.tabs.find((t) => t.id === "github")!.splitWith = "wiki";
  await nativeShell(page, state);
  await page.evaluate(() => {
    document.documentElement.style.setProperty("--motion-slide", "400ms");
    window.__windowTest.observer = new ResizeObserver(() => {
      document.querySelectorAll(".page-pane > .webview-slot").forEach((slot, index) => {
        const rect = slot.getBoundingClientRect();
        const layout = window.__windowTest.layout;
        const reported = index === 0 ? layout?.primary : layout?.secondary;
        window.__windowTest.samples.push({ expected: rect.width, reported: reported?.width ?? -1 });
      });
    });
    window.__windowTest.observer.observe(document.querySelector(".page-area")!);
  });
  const collapse = (collapsed: boolean) => page.evaluate((state) => {
    window.__ERA_RECEIVE__!({ type: "state", state });
  }, { ...state, sidebarCollapsed: collapsed });
  await collapse(true);
  // Reverse while the track is still moving, then complete both directions.
  await expect.poll(() => page.locator(".sidebar-track").evaluate((e) => e.getBoundingClientRect().width)).toBeLessThan(200);
  await collapse(false);
  await expect(page.locator(".sidebar-track")).toHaveCSS("width", "240px");
  await collapse(true);
  await expect(page.locator(".sidebar-track")).toHaveCSS("width", "0px");
  const samples = await page.evaluate(() => {
    window.__windowTest.observer?.disconnect();
    return window.__windowTest.samples;
  });
  expect(samples.length).toBeGreaterThan(6);
  expect(Math.max(...samples.map((s) => Math.abs(s.expected - s.reported)))).toBeLessThan(0.1);
});

test("split dragging updates both live pane bounds without opening an overlay", async ({ page }) => {
  const state = initialState();
  state.activeTab = "github";
  state.tabs.find((t) => t.id === "github")!.splitWith = "wiki";
  await nativeShell(page, state);
  const divider = page.getByRole("separator", { name: "调整分屏比例" });
  const start = (await divider.boundingBox())!;
  const before = await page.locator(".webview-slot").evaluateAll(slots => slots.map(s => s.clientWidth));
  await page.evaluate(() => window.__windowTest.overlays = []);
  // Grab the edge rather than the center: the first move must not jump.
  await page.mouse.move(start.x + 1, start.y + 100);
  await page.mouse.down();
  await page.mouse.move(start.x + 2, start.y + 100);
  await expect(page.locator('.page-area')).toHaveCSS('border-radius', '8px');
  await page.mouse.move(start.x + 8, start.y + 100);
  await expect(page.locator('.page-area')).toHaveCSS('border-radius', '8px');
  await expect(page.locator('.split .page-pane').first()).toHaveCSS('border-radius', '8px');
  await expect(page.locator('.page-area')).toHaveCSS('box-shadow', 'none');
  await expect.poll(() => page.evaluate(() => (window.__windowTest.layout as Layout & { liveResize: boolean })?.liveResize)).toBe(true);
  for (const delta of [7, 160, -220, 1200, -1200, 80]) {
    await page.mouse.move(start.x + 1 + delta, start.y + 100, { steps: 4 });
    const widths = await page.locator(".webview-slot").evaluateAll(slots => slots.map(s => s.getBoundingClientRect().width));
    await expect.poll(() => page.evaluate((widths) => {
      const layout = window.__windowTest.layout!;
      return Math.max(Math.abs(layout.primary.width - widths[0]!), Math.abs(layout.secondary!.width - widths[1]!));
    }, widths)).toBeLessThan(0.1);
    if (delta === 7) expect(Math.abs(widths[0]! - before[0]! - 7)).toBeLessThan(1);
    expect(Number(await divider.getAttribute("aria-valuenow"))).toBeGreaterThanOrEqual(20);
    expect(Number(await divider.getAttribute("aria-valuenow"))).toBeLessThanOrEqual(80);
    expect(await page.evaluate(() => window.__windowTest.overlays)).toEqual([]);
  }
  expect(await page.evaluate(() => window.__windowTest.splitCommits)).toEqual([]);
  await page.mouse.up();
  expect(await page.evaluate(() => window.__windowTest.splitCommits)).toMatchObject([
    { id: "github", other: "wiki" },
  ]);
  await expect(page.locator('.page-area')).toHaveCSS('border-radius', '8px');
  await expect.poll(() => page.evaluate(() => (window.__windowTest.layout as Layout & { liveResize: boolean })?.liveResize)).toBe(false);
  const settled = await divider.getAttribute("aria-valuenow");
  await page.mouse.move(start.x - 250, start.y + 100);
  await expect(divider).toHaveAttribute("aria-valuenow", settled!);
  expect(await page.evaluate(() => window.__windowTest.overlays)).toEqual([]);
});

test("split input submits the real viewport bounds before waiting for layout or paint", async ({ page }) => {
  const state = initialState();
  state.activeTab = "github";
  state.tabs.find((t) => t.id === "github")!.splitWith = "wiki";
  await nativeShell(page, state);
  const divider = page.getByRole("separator", { name: "调整分屏比例" });
  const start = (await divider.boundingBox())!;
  await page.mouse.move(start.x + 1, start.y + 100);
  await page.mouse.down();
  await page.evaluate(async () => {
    await new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
    window.__windowTest.layoutCount = 0;
    window.__windowTest.popupUpdates = 0;
    const divider = document.querySelector(".split-divider")!;
    for (let i = 0; i < 200; i++) {
      divider.dispatchEvent(new PointerEvent("pointermove", { clientX: 600 + i, clientY: 200, bubbles: true }));
      // Every move reaches the native bridge synchronously, before Vue or rAF.
      const left = window.__windowTest.layout!.primary;
      if (Math.abs(left.x + left.width - (599 + i)) > 0.1) throw Error('Native bounds lag behind input');
    }
  });
  expect(await page.evaluate(() => window.__windowTest.layoutCount)).toBe(200);
  expect(await divider.boundingBox()).toMatchObject({ x: 798 });
  expect(await page.evaluate(() => window.__windowTest.popupUpdates)).toBe(0);
  // A cancelled drag must stop receiving movement just like a normal release.
  await divider.dispatchEvent("pointercancel");
  await expect(page.locator('.page-area')).toHaveCSS('border-radius', '8px');
  await page.mouse.move(start.x - 200, start.y + 100);
  expect(await divider.boundingBox()).toMatchObject({ x: 798 });
  await page.mouse.up();
});

test("native split feedback updates the shell without sending a resize back while captured", async ({ page }) => {
  const state = initialState();
  state.activeTab = "github";
  state.tabs.find(t => t.id === "github")!.splitWith = "wiki";
  await nativeShell(page, state);
  const divider = page.getByRole('separator', { name: '调整分屏比例' });
  const guideOpacity = () => divider.evaluate(node => getComputedStyle(node, '::after').opacity);
  await expect.poll(guideOpacity).toBe('0');
  await divider.hover();
  await expect.poll(guideOpacity).toBe('1');
  expect(await divider.evaluate(node => getComputedStyle(node, '::after').height)).toBe('200px');
  await page.mouse.move(0, 0);
  await expect.poll(guideOpacity).toBe('0');
  await page.evaluate(() => window.__ERA_RECEIVE__!({ type: 'splitHover', visible: true }));
  await expect.poll(guideOpacity).toBe('1');
  await page.evaluate(() => window.__ERA_RECEIVE__!({ type: 'splitHover', visible: false }));
  await expect.poll(guideOpacity).toBe('0');
  await page.evaluate(() => {
    window.__windowTest.layoutCount = 0;
    window.__ERA_RECEIVE__!({ type: 'splitResize', id: 'github', other: 'wiki', ratio: 0.6, resizing: true });
  });
  await expect(divider).toHaveAttribute('aria-valuenow', '60');
  await expect.poll(guideOpacity).toBe('1');
  await expect(page.locator('.page-area')).toHaveCSS('border-radius', '8px');
  await expect(page.locator('.split .page-pane').first()).toHaveCSS('border-radius', '8px');
  expect(await page.evaluate(() => window.__windowTest.layoutCount)).toBe(0);
  await page.evaluate(() => window.__ERA_RECEIVE__!({ type: 'splitResize', id: 'github', other: 'wiki', ratio: 0.6, resizing: false, preferredRatio: 0.6 }));
  await expect.poll(guideOpacity).toBe('0');
  await expect(page.locator('.page-area')).toHaveCSS('border-radius', '8px');
  await expect.poll(() => page.evaluate(() => window.__windowTest.layoutCount)).toBe(1);
  await page.evaluate(() => window.__ERA_RECEIVE__!({ type: 'splitResize', id: 'github', other: 'wiki', ratio: 0.6, resizing: true }));
  await expect(page.locator('.page-area')).toHaveClass(/resizing/);
  state.tabs.find(t => t.id === 'github')!.splitWith = undefined;
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: 'state', state }), state);
  await expect(page.getByRole('separator', { name: '调整分屏比例' })).toHaveCount(0);
  await expect(page.locator('.page-area')).not.toHaveClass(/resizing/);
});

test("split preferences follow each pair through narrow windows, keyboard changes and swapping", async ({ page }) => {
  const state = initialState();
  const first = state.tabs.find(tab => tab.id === "github")!;
  first.splitWith = "wiki";
  state.tabs.push(
    { ...first, id: "pair-b-left", splitWith: "pair-b-right" },
    { ...first, id: "pair-b-right", splitWith: undefined },
  );
  state.activeTab = first.id;
  state.splitRatios = [
    { left: first.id, right: "wiki", ratio: 0.65 },
    { left: "pair-b-left", right: "pair-b-right", ratio: 0.35 },
  ];
  await nativeShell(page, state);
  const divider = page.getByRole("separator", { name: "调整分屏比例" });
  await expect(divider).toHaveAttribute("aria-valuenow", "65");
  await page.setViewportSize({ width: 700, height: 700 });
  await expect(divider).toHaveAttribute("aria-valuenow", "50");
  await page.setViewportSize({ width: 1280, height: 820 });
  await expect(divider).toHaveAttribute("aria-valuenow", "65");
  expect(await page.evaluate(() => window.__windowTest.splitCommits)).toEqual([]);
  state.activeTab = "pair-b-left";
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
  await expect(divider).toHaveAttribute("aria-valuenow", "35");
  await page.evaluate(() => window.__ERA_RECEIVE__!({
    type: "splitResize", id: "github", other: "wiki", ratio: 0.7, resizing: true,
  }));
  await expect(divider).toHaveAttribute("aria-valuenow", "35");
  await divider.press("ArrowRight");
  await expect(divider).toHaveAttribute("aria-valuenow", "40");
  const [commit] = await page.evaluate(() => window.__windowTest.splitCommits);
  expect(commit).toMatchObject({ id: "pair-b-left", other: "pair-b-right" });
  expect(commit.ratio).toBeCloseTo(0.4);
  state.splitRatios[1]!.ratio = commit.ratio;
  state.activeTab = "pair-b-right";
  state.tabs.at(-2)!.splitWith = undefined;
  state.tabs.at(-1)!.splitWith = "pair-b-left";
  await page.evaluate(state => window.__ERA_RECEIVE__!({ type: "state", state }), state);
  await expect(divider).toHaveAttribute("aria-valuenow", "60");
});

for (const mode of ["normal", "split", "right"]) {
  test(`Library translates the page and captions without changing their widths (${mode})`, async ({ page }) => {
    const state = initialState();
    state.sidebarWidth = 260;
    if (mode === "split") {
      state.activeTab = "github";
      state.tabs.find(t => t.id === "github")!.splitWith = "wiki";
    }
    if (mode === "right") state.settings!.sidebarRight = true;
    await nativeShell(page, state);
    const measure = () => page.evaluate(() => {
      const rects = [...document.querySelectorAll(".page-area, .page-pane > .webview-slot, .window-controls button")];
      const { layout, chrome } = window.__windowTest;
      return [...rects.map(el => el.getBoundingClientRect()), layout!.primary, chrome!.maximize]
        .map(({ x, width }) => ({ x, width }));
    });
    const start = await measure();
    const caption = page.locator(".window-controls svg").first();
    await expect(caption).toHaveCSS("visibility", "hidden");
    // Freeze each transition on its first frame so even slow test machines
    // exercise the ownership handoff and the actual moving glyphs.
    await page.evaluate(() => {
      document.querySelector(".sidebar-track")!.addEventListener("transitionrun", event => {
        if (event.target !== event.currentTarget || (event as TransitionEvent).propertyName !== "width") return;
        for (const el of document.querySelectorAll(".sidebar-track, .split-window-chrome")) {
          for (const animation of el.getAnimations()) {
            animation.pause();
            animation.currentTime = 55;
          }
        }
      });
    });
    const checkSlide = async () => {
      await expect(caption).toHaveCSS("visibility", "visible");
      await expect.poll(() => page.evaluate(() => document.querySelector(".sidebar-track")!
        .getAnimations().some(animation => animation.playState === "paused"))).toBe(true);
      expect(await page.evaluate(() => window.__windowTest.chrome!.webCaption)).toBe(true);
      const mid = await measure();
      const dx = mid[0].x - start[0].x;
      expect(Math.abs(dx)).toBeGreaterThan(1);
      expect(Math.abs(dx)).toBeLessThan(158);
      for (const [i, rect] of mid.slice(0, -2).entries()) {
        expect(rect.x - start[i].x).toBeCloseTo(dx, 1);
        expect(rect.width).toEqual(start[i].width);
      }
      await page.evaluate(() => {
        for (const el of document.querySelectorAll(".sidebar-track, .split-window-chrome")) {
          for (const animation of el.getAnimations()) animation.play();
        }
      });
      await expect(caption).toHaveCSS("visibility", "hidden");
      expect(await page.evaluate(() => window.__windowTest.chrome!.webCaption)).toBe(false);
    };
    await page.getByRole("button", { name: "资料库" }).click();
    await checkSlide();
    await expect(page.locator(".sidebar-track")).toHaveCSS("width", "418px");
    await expect(page.locator(".sidebar")).toHaveCSS("opacity", "0");
    await expect(page.getByRole("searchbox", { name: "搜索历史记录" })).toBeFocused();
    const delta = (mode === "right" ? -1 : 1) * (418 - 260);
    await expect.poll(measure).toEqual(start.map(({ x, width }) => ({ x: x + delta, width })));
    expect(await page.evaluate(() => window.__windowTest.layout!.sidebar)).toBeNull();
    await page.keyboard.press("Escape");
    await checkSlide();
    await expect(page.locator(".library-panel")).toHaveCount(0);
    await expect.poll(measure).toEqual(start);
  });
}
