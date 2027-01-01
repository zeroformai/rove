import { expect, test } from "@playwright/test";

test("Space indicators replace dots with the Space icon", async ({ page }) => {
  await page.route("**/favicon.ico", route => route.abort());
  await page.goto("/");
  const switches = page.locator(".space-indicators .space-switch");
  const dots = page.locator(".space-indicators .space-dot");
  const first = switches.first();
  const second = switches.nth(1);

  await expect(dots.first()).toBeChecked();
  await expect(first.locator(".space-dot-icon")).toHaveCount(0);
  expect(await dots.first().evaluate((element) => getComputedStyle(element, "::before").width)).toBe("8px");

  await dots.nth(1).click();
  await expect(page.locator(".sidebar-header .space-name")).toContainText("Work");
  await page.locator(".sidebar-header .space-name").click();
  await page.getByRole("button", { name: "选择图标", exact: true }).click();
  await page.getByRole("dialog", { name: "选择图标" }).getByRole("button", { name: "星", exact: true }).click();
  await expect(second.locator(".space-dot-icon")).toBeVisible();
  await expect(second.locator(".kubai-icon-star")).toHaveCount(1);
  await expect(second.locator(".space-dot-icon")).toHaveCSS("width", "15px");
  await expect(second.locator(".space-dot-icon")).toHaveCSS("opacity", "1");
  expect(await dots.nth(1).evaluate((element) => getComputedStyle(element, "::before").display)).toBe("none");
  await expect(first.locator(".space-dot-icon")).toHaveCount(0);
  expect(await dots.first().evaluate((element) => getComputedStyle(element, "::before").width)).toBe("8px");

  await page.keyboard.press("Escape");
  await expect(page.locator(".sidebar-editor-page")).toHaveCount(0);
  await dots.first().click();
  await expect(page.locator(".sidebar-header .space-name")).toContainText("Personal");
  await expect(second.locator(".space-dot-icon")).toHaveCSS("opacity", "0.66");
  await second.click();
  await expect(page.locator(".sidebar-header .space-name")).toContainText("Work");
  await expect(dots.nth(1)).toBeChecked();
});
