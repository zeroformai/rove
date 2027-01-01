import { expect, test } from "@playwright/test";
import type { Command } from "../../src/lib/types";

type LinuxUpdateWindow = Window & { updateCommands: Command[] };

test("Linux About downloads first and installs only after confirmation", async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as LinuxUpdateWindow;
    w.__ERA_NATIVE__ = true;
    w.__ERA_PLATFORM__ = "linux";
    w.__ERA_INITIAL_STATE__ = {
      spaces: [{ id: "personal", name: "Personal", color: "sky" }],
      activeSpace: "personal", activeTab: "settings",
      tabs: [{ id: "settings", spaceId: "personal", title: "设置", url: "rove://settings/about", pinned: false }],
      favorites: [], pins: [], theme: "dark", sidebarCollapsed: false, closed: [],
    };
    w.updateCommands = [];
    w.ipc = { postMessage(text) { w.updateCommands.push(JSON.parse(text)); } };
  });
  await page.goto("/");
  const check = page.getByRole("button", { name: "检查更新", exact: true });
  await expect(page.getByText("Linux / WebKitGTK", { exact: false })).toBeVisible();
  await expect(page.getByRole("combobox", { name: "更新来源" })).toHaveCount(0);
  await expect(check).toBeVisible();
  const offerId = "ae6821ea1f994111943d7f999b5b63f6";
  const status = (phase: string, message: string) => page.evaluate(
    data => window.dispatchEvent(new MessageEvent("message", { data })),
    { type: "updateStatus", phase, channel: "canary", source: "gitlab",
      message, version: "0.1.5-canary.50.2", offerId },
  );
  await status("downloading", "发现新版本，正在下载 Linux 更新…");
  const dialog = page.getByRole("alertdialog", { name: "更新并重启 Rove？" });
  await expect(check).toBeDisabled();
  await expect(dialog).toHaveCount(0);
  await status("ready", "更新已下载并校验，可以重启安装。");
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "稍后" }).click();
  const commands = () => page.evaluate(() =>
    (window as LinuxUpdateWindow).updateCommands.filter(command => command.type.startsWith("update")));
  expect(await commands()).toEqual([{ type: "updateCheck" }]);
  await page.getByRole("button", { name: "更新并重启…", exact: true }).click();
  await dialog.getByRole("button", { name: "确认更新并重启" }).click();
  expect(await commands()).toEqual([{ type: "updateCheck" }, { type: "updateInstall", offerId }]);
});
