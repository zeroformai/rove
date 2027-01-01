<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import CommandBar from "./CommandBar.vue";
import Desk from "./Desk.vue";
import SettingsPanel from "./SettingsPanel.vue";
import Peek from "./Peek.vue";
import TabMenu from "./TabMenu.vue";
import PageContextMenu from "./PageContextMenu.vue";
import PinFolderMenu from "./PinFolderMenu.vue";
import FavoriteMenu from "./FavoriteMenu.vue";
import TabPreviewCard from "./TabPreviewCard.vue";
import TabSwitcher from "./TabSwitcher.vue";
import ErrorToast from "./ErrorToast.vue";
import FindBar from "./FindBar.vue";
import ReaderControls from "./ReaderControls.vue";
import StatusToast from "./StatusToast.vue";
import ActionToast from "./ActionToast.vue";
import DownloadsPanel from "./DownloadsPanel.vue";
import BrowserMenu from "./BrowserMenu.vue";
import QuitDialog from "./QuitDialog.vue";
import SplitControls from "./SplitControls.vue";
import PermissionPrompt from "./PermissionPrompt.vue";
import ExtensionDialog from "./ExtensionDialog.vue";
import ExtensionMenu from "./ExtensionMenu.vue";
import ScreenshotPreview from "./ScreenshotPreview.vue";
import TooltipLayer from "../common/TooltipLayer.vue";
import { browserKey, browserKeyUp } from "../../lib/browser-key";
import { shadowBleed, surfaceRegion } from "../../lib/popup-layer";
import { frameOf } from "../../lib/space-look";
const b = useBrowser();
watch(() => b.settings.reduceMotion, (value) => document.documentElement.dataset.reduceMotion = String(value), { immediate: true });
const area = computed(() => ({ left: b.popupArea.x + "px", top: b.popupArea.y + "px", width: b.popupArea.width + "px", height: b.popupArea.height + "px" }));
watch(() => frameOf(b.space, b.state.theme, false), (frame) => {
  const root = document.documentElement;
  root.dataset.theme = frame.theme ?? b.state.theme;
  root.dataset.color = frame.custom ? "custom" : b.space.color;
  if (frame.custom) {
    root.style.setProperty("--frame", frame.start);
    root.style.setProperty("--frame-h", String(frame.hue));
  } else {
    root.style.removeProperty("--frame");
    root.style.removeProperty("--frame-h");
  }
}, { immediate: true });
let observer: MutationObserver, resize: ResizeObserver, last = "", focusKey = "";
let lastTooltips = "";
let observedPreview: HTMLElement | null = null;
const key = (event: KeyboardEvent) => browserKey(b, event);
const keyUp = (event: KeyboardEvent) => browserKeyUp(b, event);
function dismissPreview() {
  if (b.hoverPreview) b.send({ type: "tabPreview", id: null, rect: null, ticket: b.hoverPreview.ticket });
}
function leavePermission(layer: Element) {
  (layer as HTMLElement).inert = true;
  const focused = document.activeElement;
  if (focused instanceof HTMLElement && layer.contains(focused)) focused.blur();
  layer.setAttribute("aria-hidden", "true");
}
// A single transparent surface avoids a moving HWND cutout trailing the
// sidebar half of the row. Only the two trusted views share this window's UUID.
const dragChannel = window.__ERA_DRAG_CHANNEL__ ? new BroadcastChannel(window.__ERA_DRAG_CHANNEL__) : null;
let dragItem: HTMLElement | undefined;
let dragId: number;
if (dragChannel) dragChannel.onmessage = ({ data }) => {
  if (data.html) {
    const template = document.createElement("template");
    template.innerHTML = data.html;
    const row = template.content.firstElementChild;
    if (!(row instanceof HTMLElement) || !row.matches(".tab-drag-item, .space-ghost")) return;
    dragItem?.remove();
    dragItem = row;
    dragId = data.id;
    document.body.append(row);
    if (data.scrollTop && row.matches(".space-column")) row.querySelector(".space-pages")!.scrollTop = data.scrollTop;
    report();
    dragChannel.postMessage({ id: dragId });
  } else if (dragItem && data.id === dragId) {
    if (data.end) {
      dragItem.remove();
      dragItem = undefined;
      report();
    } else {
      dragItem.className = data.classes;
      dragItem.style.cssText = data.style;
    }
  }
};
function forwardWheel(event: WheelEvent) {
  if (!dragItem) return;
  const { deltaY, deltaMode, ctrlKey, metaKey, altKey, shiftKey } = event;
  dragChannel?.postMessage({ id: dragId, wheel: { deltaY, deltaMode, ctrlKey, metaKey, altKey, shiftKey } });
}
function report() {
  const modals = ".quit-scrim, .extension-dialog-scrim, .extension-menu-layer, .command-scrim, .settings-scrim, .menu-scrim, .desk, .downloads-layer, .browser-menu-layer, .tab-switcher-layer, .permission-layer";
  const surfaces = document.querySelectorAll<HTMLElement>(`${modals}, .peek-layer, .tab-hover-preview, .error-toast, .find-bar, .status-toast, .action-toast, .reader-controls, .reader-options-layer, .split-controls, .split-controls-dismiss`);
  const preview = document.getElementById("tab-hover-preview");
  if (preview !== observedPreview) {
    if (observedPreview) resize.unobserve(observedPreview);
    if (preview) resize.observe(preview, { box: "border-box" });
    observedPreview = preview;
  }
  const rect = (element: HTMLElement) => {
    const r = element.getBoundingClientRect();
    return { x: r.x, y: r.y, width: r.width, height: r.height };
  };
  // Keep the Peek hole covered until a leaving modal has painted its final frame.
  const modal = Boolean(document.querySelector(modals));
  const downloads = Boolean(document.querySelector(".downloads-layer"));
  const content = document.querySelector<HTMLElement>(".peek-content");
  const cutout = !modal && b.peek && b.peekPhase === "open" && content ? { ...rect(content), corners: [12, 12, 12, 12] } : null;
  const regions = dragItem ? [{ x: 0, y: 0, width: innerWidth, height: innerHeight }] : Array.from(surfaces, (element) => {
    const bounds = rect(element);
    // The native opacity layer is clipped to these regions; a shadow must have
    // room or the clip cuts it into a square-cornered halo.
    return surfaceRegion(bounds, element.classList.contains("reader-options-layer") ? 24 : shadowBleed(element.className));
  });
  const abovePeek = Array.from(document.querySelectorAll<HTMLElement>(".screenshot-preview, .screenshot-preview-actions"),
    element => surfaceRegion(rect(element), element.classList.contains("screenshot-preview") ? 24 : 12));
  const next = JSON.stringify({ regions, cutout, downloads, abovePeek });
  // Use unscaled layout bounds throughout the transition, including leave.
  // Keep the native input region inside the 8px gap to the hover target.
  const tooltips = Array.from(document.querySelectorAll<HTMLElement>(".app-tooltip"))
    .filter(element => element.style.left)
    .map(element => surfaceRegion({ x: element.offsetLeft, y: element.offsetTop,
      width: element.offsetWidth, height: element.offsetHeight }, 7));
  const nextTooltips = JSON.stringify(tooltips);
  const active = b.quitOpen ? "quit" : b.extensions.popup ? "extension" : b.extensionMenuAnchor ? "extensionsMenu" : b.commandOpen ? "command" : b.settingsOpen ? "settings" : b.deskOpen ? "desk" : b.contextMenu ? "menu" : b.browserMenuOpen ? "browserMenu" : b.pageContextMenu ? "pageMenu" : b.downloadsOpen ? "downloads" : b.permissionPrompt ? "permission" : b.tabSwitcher?.visible ? "tabSwitcher" : b.splitControls ? "splitControls" : b.findOpen ? "find" : "";
  const nextFocus = active === "permission" ? b.permissionPrompt?.id ?? active
    : active === "pageMenu" ? `pageMenu-${b.pageContextMenu?.ticket}` : active;
  const focus = Boolean(active && nextFocus !== focusKey);
  focusKey = nextFocus;
  if (next !== last || nextTooltips !== lastTooltips || focus) {
    const tooltipOnly = next === last && !focus;
    last = next;
    lastTooltips = nextTooltips;
    b.send({ type: "popupLayer", regions, cutout, abovePeek: [...abovePeek, ...tooltips], focus, downloads, tooltipOnly });
  }
  if (focus) {
    const selector = active === "pageMenu" ? ".page-context-menu"
      : active === "tabSwitcher" ? ".tab-switcher-panel" : active === "quit" ? ".quit-dialog" : active === "extension" ? ".extension-dialog [autofocus]" : active === "extensionsMenu" ? ".extension-menu-panel" : active === "command" ? ".command-panel input" : active === "settings" ? ".settings-panel input" : active === "desk" ? ".desk input" : active === "find" ? ".find-bar input" : active === "downloads" ? ".downloads-panel" : active === "browserMenu" ? ".browser-menu button:not(:disabled)" : active === "splitControls" ? ".split-controls button" : active === "permission" ? ".permission-layer:not([inert]) .permission-prompt" : ".context-menu input, .context-menu button, .pin-folder-editor input[type=text]";
    document.querySelector<HTMLElement>(selector)?.focus({ preventScroll: active === "pageMenu" || active === "menu" });
  }
}
onMounted(async () => {
  document.documentElement.dataset.native = "true";
  document.documentElement.dataset.popup = "true";
  window.addEventListener("keydown", key);
  window.addEventListener("keyup", keyUp);
  document.addEventListener("pointerdown", dismissPreview, true);
  document.addEventListener("wheel", dismissPreview, { capture: true, passive: true });
  resize = new ResizeObserver(report);
  resize.observe(document.documentElement);
  document.addEventListener("wheel", forwardWheel, { capture: true, passive: true });
  observer = new MutationObserver(records => {
    if (records.some(record => record.target !== dragItem)) report();
  });
  observer.observe(document.body, { childList: true, subtree: true, attributes: true });
  await document.fonts.ready;
  await nextTick();
  report();
});
onBeforeUnmount(() => {
  dragChannel?.close();
  dragItem?.remove();
  document.removeEventListener("wheel", forwardWheel, true);
  observer?.disconnect(); resize?.disconnect();
  window.removeEventListener("keydown", key);
  window.removeEventListener("keyup", keyUp);
  document.removeEventListener("pointerdown", dismissPreview, true);
  document.removeEventListener("wheel", dismissPreview, true);
});
</script>
<template>
  <div class="popup-page-area" :style="area"><Peek /><CommandBar /><FindBar /><StatusToast /><ActionToast /></div>
  <Desk /><SettingsPanel /><TabMenu /><FavoriteMenu /><PinFolderMenu /><BrowserMenu /><TabPreviewCard /><ErrorToast /><DownloadsPanel />
  <PageContextMenu v-if="b.pageContextMenu" :key="b.pageContextMenu.ticket" :menu="b.pageContextMenu" />
  <ReaderControls />
  <ScreenshotPreview v-if="b.screenshotPreview" :key="b.screenshotPreview.ticket" :preview="b.screenshotPreview" />
  <SplitControls />
  <TabSwitcher />
  <Transition name="bubble" :css="b.animationOn('permission')" @before-leave="leavePermission" appear>
    <PermissionPrompt v-if="b.permissionPrompt" :key="b.permissionPrompt.id" :prompt="b.permissionPrompt" />
  </Transition>
  <ExtensionMenu />
  <ExtensionDialog v-if="b.extensions.popup && !b.quitOpen" />
  <QuitDialog v-if="b.quitOpen" />
  <TooltipLayer />
</template>
