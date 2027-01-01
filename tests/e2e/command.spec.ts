import { chooseBrowserMenuItem } from "./browser-menu";
import { expect, test } from "@playwright/test";

test("editing the address expands over its toolbar and follows the sidebar", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("tab", { name: "Wikipedia" }).click();
  const tabs = await page.getByRole("tab").count();
  for (const size of [{ width: 1280, height: 820 }, { width: 480, height: 400 }]) {
    await page.setViewportSize(size);
    await page.keyboard.press("Control+l");
    await expect(page.locator(".command-scrim")).toHaveCSS("opacity", "1");
    await expect(page.getByRole("combobox")).toHaveValue(/^https:\/\/en\.wikipedia\.org\/?$/);
    for (let i = 0; i < 2; i++) {
      await expect.poll(() => page.evaluate(() => {
        const address = document.querySelector(".address-bar")!.getBoundingClientRect();
        const input = document.querySelector(".command-input")!.getBoundingClientRect();
        const panel = document.querySelector(".command-panel")!.getBoundingClientRect();
        return Math.max(Math.abs(input.y + input.height / 2 - address.y - address.height / 2),
          Math.abs(panel.right - address.right - 2));
      })).toBeLessThan(1);
      const area = await page.locator(".page-area").boundingBox();
      const panel = await page.locator(".command-panel").boundingBox();
      expect(panel!.x).toBeGreaterThan(area!.x);
      expect(panel!.x + panel!.width).toBeLessThan((await page.locator(".window-controls").boundingBox())!.x);
      expect(panel!.y + panel!.height).toBeLessThan(area!.y + area!.height);
      await page.keyboard.press("Control+b");
      const sidebarWidth = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--sidebar-width").trim());
      await expect(page.locator(".sidebar-track")).toHaveCSS("width", i ? sidebarWidth : "0px");
    }
    await expect(page.locator(".preview-page h2")).toHaveText("Wikipedia");
    await page.keyboard.press("Escape");
    await expect(page.getByRole("combobox")).toHaveCount(0);
    expect(await page.getByRole("tab").count()).toBe(tabs);
    await expect(page.getByRole("tab", { name: "Wikipedia" })).toHaveAttribute("aria-selected", "true");
  }
});

test("address click keeps the selected URL still as suggestions expand", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/");
  await page.getByRole("tab", { name: "Wikipedia" }).click();
  const address = page.locator(".address-field");
  await address.click();
  const field = page.getByRole("combobox");
  await expect(field).toBeFocused();
  expect(await field.evaluate((el: HTMLInputElement) =>
    el.selectionStart === 0 && el.selectionEnd === el.value.length)).toBe(true);
  await expect(page.getByRole("option")).toHaveCount(2);
  await expect(page.getByRole("option").first()).toContainText("Wikipedia");
  await expect(page.locator(".command-results")).toHaveCSS("opacity", "1");
  await page.locator(".command-close").click();
  await expect(field).toHaveCount(0);
  await expect(address).toBeFocused();
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.keyboard.press("Control+l");
  await expect(field).toBeFocused();
  await expect(page.locator(".command-results")).toHaveCSS("transform", "none");
  await page.keyboard.press("Escape");
  await expect(field).toHaveCount(0);
});

test("editing a split address anchors to the pane that was clicked", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("tab", { name: "GitHub" }).click();
  await page.getByRole("tab", { name: "Wikipedia" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "在当前网页旁分屏" }).click();
  for (const name of ["右侧窗格", "左侧窗格"]) {
    const pane = page.getByRole("region", { name });
    const entry = pane.locator(".address-field");
    const host = await entry.locator(".address-host").innerText();
    await entry.click();
    await expect(page.getByRole("combobox")).toBeFocused();
    expect(await page.getByRole("combobox").inputValue()).toContain(host);
    const bounds = (await pane.boundingBox())!;
    const panel = (await page.locator(".command-panel").boundingBox())!;
    expect(panel.x).toBeGreaterThan(bounds.x);
    expect(panel.x + panel.width).toBeLessThan(bounds.x + bounds.width);
    await page.keyboard.press("Escape");
    await expect(page.getByRole("combobox")).toHaveCount(0);
  }
});

test("new command stays over the current page and dismisses outside the panel", async ({ page }) => {
  await page.goto("/");
  const entry = page.getByRole("button", { name: "搜索或输入地址", exact: true });
  await entry.click();
  await expect(page.getByRole("combobox")).toBeFocused();
  await page.locator(".command-scrim").click({ position: { x: 8, y: 8 } });
  await expect(page.getByRole("combobox")).toHaveCount(0);
  await expect(entry).toBeFocused();
  const selected = await page.getByRole("tab", { selected: true }).getAttribute("data-tab-id");
  await page.keyboard.press("Control+t");
  await expect(page.getByRole("combobox")).toHaveValue("");
  await entry.click();
  await expect(page.getByRole("combobox")).toBeFocused();
  await expect(page.getByRole("tab", { selected: true })).toHaveAttribute("data-tab-id", selected!);
  await chooseBrowserMenuItem(page, "工作区 Work");
  await expect(page.getByRole("combobox")).toHaveCount(0);
  await expect(page.locator(".sidebar-header .space-name")).toHaveText("Work");
});

test("tab searches one site and a named command runs", async ({ page }) => {
  await page.goto("/");
  await page.keyboard.press("Control+t");
  const field = page.getByRole("combobox");
  await field.fill("you");
  await expect(page.getByText("Search YouTube")).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(field).toHaveAttribute("placeholder", "Search YouTube");
  await field.fill("cats");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("tab", { selected: true })).toHaveAttribute("data-tooltip", /search_query=cats/);
  await page.keyboard.press("Control+t");
  await field.fill("settings");
  await page.keyboard.press("Enter");
  await expect(page.locator(".settings-page")).toBeVisible();
});
