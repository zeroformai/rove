import { expect, test, type Page } from "@playwright/test";

async function createFolder(page: Page, name: string) {
  await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
  await page.getByRole("textbox", { name: "文件夹名称" }).fill(name);
  await page.getByRole("button", { name: "创建文件夹" }).click();
  return page.getByRole("button", { name, exact: true });
}

const folderRows = (page: Page, name: string) => page.getByRole("tablist", { name: `${name}内的固定标签` });
const root = (page: Page) => page.locator(".pinned-tabs");

test.beforeEach(async ({ page }) => {
  await page.route("**/favicon.ico", (route) => route.abort());
  await page.goto("/");
});

test("only truncated folder names need a tooltip", async ({ page }) => {
  const short = await createFolder(page, "项目");
  const name = "长文件夹名称".repeat(8);
  const long = await createFolder(page, name);
  await short.locator("span").hover();
  await page.waitForTimeout(600);
  await expect(page.locator(".app-tooltip")).toHaveCount(0);
  await long.locator("span").hover();
  await expect(page.locator(".app-tooltip")).toHaveText(name);
});

test("folders accept a drop while collapsed and can be renamed or dissolved without losing pins", async ({ page }) => {
  await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "新建文件夹" });
  const input = editor.getByRole("textbox", { name: "文件夹名称" });
  await expect(input).toBeFocused();
  await expect(editor.getByRole("button", { name: "创建文件夹" })).toBeDisabled();
  await input.fill("项目");
  await editor.locator('[data-tooltip="天蓝色"]').click();
  await expect(editor.getByRole("radio", { name: "天蓝色" })).toBeChecked();
  await editor.getByRole("button", { name: "创建文件夹" }).click();
  const folder = page.getByRole("button", { name: "项目", exact: true });
  await expect(folder.locator(".pin-folder-icon")).toHaveAttribute("data-color", "sky");
  const pin = root(page).locator('[data-bookmark-id="pin-wiki"]');
  const liveId = await pin.getAttribute("data-tab-id");
  await folder.click();
  await expect(folder).toHaveAttribute("aria-expanded", "false");
  await pin.dragTo(folder);
  await expect(pin).toHaveCount(0);
  await folder.click();
  await expect(folderRows(page, "项目").getByRole("tab", { name: "Wikipedia" })).toHaveAttribute("data-tab-id", liveId!);

  await page.getByRole("button", { name: "项目的文件夹操作" }).click();
  await page.getByRole("menuitem", { name: "编辑文件夹" }).click();
  await expect(page.getByRole("radio", { name: "天蓝色" })).toBeChecked();
  await page.locator('[data-tooltip="紫色"]').click();
  await page.getByRole("button", { name: "取消" }).click();
  await expect(folder.locator(".pin-folder-icon")).toHaveAttribute("data-color", "sky");

  await page.getByRole("button", { name: "项目的文件夹操作" }).click();
  await page.getByRole("menuitem", { name: "编辑文件夹" }).click();
  await page.getByRole("textbox", { name: "文件夹名称" }).fill("参考");
  await page.locator('[data-tooltip="青绿色"]').click();
  await page.getByRole("button", { name: "保存修改" }).click();
  await expect(page.getByRole("button", { name: "参考", exact: true }).locator(".pin-folder-icon")).toHaveAttribute("data-color", "teal");
  await expect(folderRows(page, "参考").getByRole("tab", { name: "Wikipedia" })).toBeVisible();

  await page.getByRole("button", { name: "参考的文件夹操作" }).click();
  await page.getByRole("menuitem", { name: "解散文件夹" }).click();
  await expect(root(page).locator(".pin-folder")).toHaveCount(0);
  await expect(pin).toHaveAttribute("data-tab-id", liveId!);
});

test("the folder editor supports keyboard color selection with reduced motion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "新建文件夹" });
  const input = editor.getByRole("textbox", { name: "文件夹名称" });
  await expect(input).toBeFocused();
  await expect(editor).toHaveCSS("animation-name", "none");
  await input.press("Tab");
  const defaultColor = editor.getByRole("radio", { name: "默认" });
  await expect(defaultColor).toBeFocused();
  await defaultColor.press("ArrowRight");
  const yellow = editor.getByRole("radio", { name: "黄色" });
  await expect(yellow).toBeChecked();
  await expect(editor.locator("input:checked + .folder-color-bubble")).toHaveCSS("animation-name", "none");
  await yellow.press("Escape");
  await expect(editor).toHaveCount(0);
});

test("folders reorder among root pins and their contents can move by drag or menu", async ({ page }) => {
  const first = await createFolder(page, "第一组");
  const second = await createFolder(page, "第二组");
  const github = root(page).locator(':scope > [data-bookmark-id="pin-github"]');
  await second.dragTo(github, { targetPosition: { x: 40, y: 4 } });
  await expect(root(page).locator(":scope > .pin-folder").first()).toContainText("第二组");
  await expect(root(page).locator(":scope > :is(.tab-row, .pin-folder)").first()).toHaveClass("pin-folder");

  await github.click({ button: "right" });
  await page.getByRole("menuitem", { name: "移至文件夹…" }).click();
  await page.getByRole("menuitem", { name: "第一组", exact: true }).click();
  await expect(folderRows(page, "第一组").getByRole("tab", { name: "GitHub" })).toBeVisible();
  await folderRows(page, "第一组").getByRole("tab", { name: "GitHub" }).dragTo(second);
  await expect(folderRows(page, "第二组").getByRole("tab", { name: "GitHub" })).toBeVisible();
  await folderRows(page, "第二组").getByRole("tab", { name: "GitHub" }).dragTo(page.locator("[data-pin-root-target]"));
  await expect(root(page).locator(':scope > [data-bookmark-id="pin-github"]')).toBeVisible();
  await expect(first).toBeVisible();
});

test("folder covers reverse mid-transition and respect reduced motion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  const folder = await createFolder(page, "动画");
  const cover = folder.locator(".pin-folder-icon .front");
  const open = await cover.evaluate(el => getComputedStyle(el).transform);
  await expect(folder).toHaveAttribute("aria-expanded", "true");
  const midway = await folder.evaluate(button => {
    const front = button.querySelector(".front")!;
    (button as HTMLElement).click();
    return new Promise<string>(resolve => requestAnimationFrame(() => {
      const motion = front.getAnimations().find(a => a instanceof CSSTransition && a.transitionProperty === "transform")!;
      motion.currentTime = Number(motion.effect!.getTiming().duration) / 2;
      const value = getComputedStyle(front).transform;
      (button as HTMLElement).click();
      resolve(value);
    }));
  });
  expect(midway).not.toBe(open);
  await expect(cover).toHaveCSS("transform", open);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await folder.click();
  await expect(folder).toHaveAttribute("aria-expanded", "false");
  await expect(cover).toHaveCSS("transform", "matrix(1, 0, 0, 1, 0, 0)");
  expect(await cover.evaluate(el => el.getAnimations().length)).toBe(0);
});
