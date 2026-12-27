import { useBrowser } from "../stores/browser";
import { SHORTCUTS, sameShortcut, shortcutFor, shortcutFromEvent } from "./settings";
export function browserKey(b: ReturnType<typeof useBrowser>, e: KeyboardEvent) {
  if (e.defaultPrevented || e.isComposing) return;
  if (b.quitOpen || b.extensions.popup) return;
  if (b.tabSwitcher) {
    const reverse = e.key === "ArrowLeft" || e.key === "ArrowUp";
    if (e.key === "Escape" || e.key === "Enter" || reverse || e.key === "ArrowRight" || e.key === "ArrowDown") {
      e.preventDefault();
      b.switchTab(e.key === "Escape" ? { action: "cancel" }
        : e.key === "Enter" ? { action: "commit" } : { action: "step", reverse });
      return;
    }
  }
  if (e.key === "Escape" && b.extensionMenuAnchor) {
    e.preventDefault();
    b.extensionMenuAnchor = undefined;
    return;
  }
  if (b.onboardingOpen) return;
  if (e.key === "Escape" && b.splitControls) {
    e.preventDefault();
    b.splitControls = undefined;
    return;
  }
  if (e.key === "Escape" && b.browserMenuOpen) {
    e.preventDefault();
    b.browserMenuOpen = false;
    return;
  }
  if (e.key === "Escape" && b.downloadsOpen) {
    e.preventDefault();
    b.closeDownloads();
    return;
  }
  if (e.key === "Escape" && b.permissionPrompt && !b.overlay) {
    e.preventDefault();
    b.send({ type: "permissionAnswer", id: b.permissionPrompt.id, allowed: null, remember: false });
    return;
  }
  if (e.key === "Escape" && b.libraryOpen) {
    e.preventDefault();
    b.libraryOpen = false;
    return;
  }
  if (e.key === "Escape" && b.findOpen) {
    e.preventDefault();
    b.closeFind();
    return;
  }
  if (e.key === "Escape" && b.reader.id && !b.peek && !b.overlay) {
    e.preventDefault();
    b.send({ type: "readerClose" });
    return;
  }
  if (e.key === "Escape" && b.agentActiveTab && !b.peek && !b.overlay && !e.ctrlKey && !e.altKey && !e.shiftKey) {
    e.preventDefault();
    b.send({ type: "codexStopSharing" });
    return;
  }
  // Ctrl+J opens/downloads panel, like Chrome. Fixed rather than a settings
  // binding, alongside page zoom, since it is a browser convention.
  if (e.ctrlKey && !e.altKey && !e.metaKey && e.key.toLowerCase() === "j") {
    e.preventDefault();
    b.toggleDownloads();
    return;
  }
  // Browser-standard page zoom. Kept outside the shortcut table because the
  // same action comes from Ctrl+= / Ctrl+Shift+= and the numpad, as in Chrome,
  // and Zigzag keeps Zoom in its View menu rather than a user binding.
  if (e.ctrlKey && !e.altKey && !e.metaKey) {
    if (e.key === "=" || e.key === "+") {
      e.preventDefault();
      b.zoom("in");
      return;
    }
    if (e.key === "-") {
      e.preventDefault();
      b.zoom("out");
      return;
    }
    if (e.key === "0") {
      e.preventDefault();
      b.zoom("reset");
      return;
    }
  }
  if (e.ctrlKey && !e.altKey && /^[1-9]$/.test(e.key)) {
    if (b.inPrivate) return;
    const space = b.state.spaces[Number(e.key) - 1];
    if (space) { e.preventDefault(); b.send({ type: "space", id: space.id }); }
    return;
  }
  const value = shortcutFromEvent(e);
  const action = value && SHORTCUTS.find((item) => sameShortcut(value, shortcutFor(item.id, b.settings)))?.id;
  if (!action && b.nativePopup && value?.ctrl && !value.alt && value.shift && value.key === 78) {
    e.preventDefault();
    if (!e.repeat) b.send({ type: "window", action: "inPrivate" });
    return;
  }
  if (!action && value?.ctrl && !value.alt && !value.shift && value.key === 72) {
    e.preventDefault();
    if (!e.repeat) b.openHistory();
    return;
  }
  if (!action && value?.ctrl && !value.alt && !value.shift && (value.key === 80 || value.key === 83)) {
    e.preventDefault();
    if (!e.repeat) b.outputPage(value.key === 80 ? "printPage" : "savePageAs");
    return;
  }
  if (!action || (action === "readAloud" && !b.settings.readAloudEnabled)) return;
  e.preventDefault();
  if (action === "address") b.openCommand("edit");
  else if (action === "new") b.openCommand();
  else if (action === "settings") b.openSettings();
  else if (action === "cycle" || action === "cyclePrevious") {
    const reverse = action === "cyclePrevious";
    if (e.key === "Tab" && e.ctrlKey && !e.altKey && !e.metaKey) b.switchTab({ action: "step", reverse });
    else b.cycle(reverse);
  }
  else if (action === "desk") b.deskOpen = !b.deskOpen;
  else if (action === "readAloud") {
    if (!e.repeat) b.toggleReadAloud();
  }
  else if (action === "swapSplit") {
    if (!e.repeat && !b.peek && !b.overlay && !b.tabSwitcher && b.active && b.splitPartner) {
      b.splitControls = undefined;
      b.send({ type: "swapSplit", id: b.active.id, other: b.splitPartner.id });
    }
  }
  else if (action === "copyScreenshot") {
    if (!e.repeat && !b.commandOpen && !b.deskOpen && !b.settingsOpen && !b.spaceFormOpen) b.screenshot(true);
  }
  else if (action === "find") {
    // A dialog owns the keyboard while it is up; otherwise ⌘F toggles, so
    // pressing it while typing in the bar closes it, as in Zigzag.
    if (b.commandOpen || b.deskOpen || b.settingsOpen) return;
    const field = document.activeElement;
    if (b.findOpen && field instanceof HTMLInputElement && field.closest(".find-bar")) b.closeFind();
    else b.openFind();
  } else b.send({ type: action });
}

export function browserKeyUp(b: ReturnType<typeof useBrowser>, e: KeyboardEvent) {
  if (b.tabSwitcher && e.key === "Control" && !e.ctrlKey) b.switchTab({ action: "commit" });
}
