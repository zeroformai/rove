import { expect, test } from "@playwright/test";
import { chooseBrowserMenuItem } from "./browser-menu";

for (const name of ["创建 Space", "取消", "完成"]) {
  test(`Space form animates the ${name} button on press and respects reduced motion`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "no-preference" });
    await page.goto("/");
    if (name === "完成") {
      await page.locator(".sidebar-header .space-name").click();
    } else {
      await chooseBrowserMenuItem(page, "新建 Space");
      await page.getByRole("textbox", { name: "工作区名称", exact: true }).fill("Projects");
    }

    const button = page.locator(".space-form-actions").getByRole("button", { name, exact: true });
    await button.hover();
    await page.mouse.down();
    await expect(button).toHaveCSS("transition-property", /scale/);
    await expect(button).toHaveCSS("scale", "0.97");
    await page.emulateMedia({ reducedMotion: "reduce" });
    await expect(button).toHaveCSS("scale", "none");
    await page.mouse.up();
    await expect(page.locator(".space-form")).toHaveCount(0);
    await expect(page.locator(".sidebar-header .space-name")).toHaveText(name === "创建 Space" ? "Projects" : "Personal");
  });
}
