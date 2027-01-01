<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import { TAB_PREVIEW } from "../../lib/tab-preview";
import { tooltipParts } from "../../lib/tooltip";
import { useBrowser } from "../../stores/browser";

const SHOW_DELAY = 480;
const VIEWPORT_MARGIN = 8;
const TARGET_GAP = 8;

// The two trusted WebViews share window coordinates, but only the popup
// paints above live pages. Keep hover tracking in the originating document.
const b = useBrowser();
const channel = b.nativePopup && window.__ERA_DRAG_CHANNEL__
  ? new BroadcastChannel(window.__ERA_DRAG_CHANNEL__ + ":tooltip") : null;
const sender = b.popupWindow ? null : channel;
type Tooltip = { text: string; rect: Pick<DOMRect, "left" | "top" | "bottom" | "width"> };
const local = shallowRef<Tooltip>();
const remote = shallowRef<Tooltip>();
if (channel && b.popupWindow) channel.onmessage = (event: MessageEvent<Tooltip | null>) => {
  remote.value = event.data ?? undefined;
};
const displayed = computed(() => sender ? undefined : local.value ?? remote.value);
const parts = computed(() => tooltipParts(displayed.value?.text ?? ""));
const bubble = ref<HTMLElement>();
let target: Element | undefined;
let showTimer: number | undefined;
let suppressed = false;
let observer: MutationObserver | undefined;
let pointerX = 0;
let pointerY = 0;

function clearShowTimer() {
  if (showTimer !== undefined) {
    clearTimeout(showTimer);
    showTimer = undefined;
  }
}

function findTarget(node: EventTarget | null) {
  if (!(node instanceof Element)) return;
  // A nested action (such as closing a tab) must not inherit the row's tooltip.
  const element = node.closest("[data-tooltip], button");
  if (!element?.getAttribute("data-tooltip")?.trim()) return;
  return element;
}

function updateTooltip() {
  const text = target?.getAttribute("data-tooltip");
  if (!target?.isConnected || !text?.trim()) return deactivate();
  if (target.hasAttribute("data-tooltip-overflow") && target.scrollWidth <= target.clientWidth) return deactivate();
  const { left, top, bottom, width } = target.getBoundingClientRect();
  local.value = { text, rect: { left, width, top, bottom } };
  sender?.postMessage(local.value);
}

function place() {
  const element = bubble.value;
  const rect = displayed.value?.rect;
  if (!element || !rect) return;
  // Linux stacks native page widgets above the shell without a popup WebView.
  const sidebar = b.linux ? target?.closest(".sidebar-track")?.getBoundingClientRect() : undefined;
  const minX = (sidebar?.left ?? 0) + VIEWPORT_MARGIN;
  const maxX = (sidebar?.right ?? document.documentElement.clientWidth) - VIEWPORT_MARGIN;
  if (sidebar) element.style.maxWidth = Math.min(300, maxX - minX) + "px";
  const width = element.offsetWidth;
  const height = element.offsetHeight;
  const viewportHeight = document.documentElement.clientHeight;
  const above = rect.top - TARGET_GAP - VIEWPORT_MARGIN;
  const below = viewportHeight - rect.bottom - TARGET_GAP - VIEWPORT_MARGIN;
  const placeBelow = above < height && (below >= height || below > above);
  const centeredTop = placeBelow ? rect.bottom + TARGET_GAP : rect.top - TARGET_GAP - height;
  const top = Math.max(VIEWPORT_MARGIN, Math.min(centeredTop, viewportHeight - VIEWPORT_MARGIN - height));
  const centeredLeft = rect.left + rect.width / 2 - width / 2;
  const left = Math.max(minX, Math.min(centeredLeft, maxX - width));
  const originX = Math.max(0, Math.min(width, rect.left + rect.width / 2 - left));
  element.style.left = `${Math.round(left)}px`;
  element.style.top = `${Math.round(top)}px`;
  element.style.transformOrigin = `${Math.round(originX)}px ${placeBelow ? 0 : Math.round(height)}px`;
}
watch(displayed, place, { flush: "post" });
watch(() => b.windowDeactivations, deactivate);

function clearTooltip() {
  if (local.value) sender?.postMessage(null);
  local.value = undefined;
}

function hide() {
  clearShowTimer();
  suppressed = true;
  clearTooltip();
}

function deactivate() {
  clearShowTimer();
  observer?.disconnect();
  observer = undefined;
  target = undefined;
  suppressed = false;
  clearTooltip();
}

function observe(element: Element) {
  observer?.disconnect();
  observer = new MutationObserver(() => {
    if (target !== element) return;
    const value = element.getAttribute("data-tooltip");
    if (!value?.trim()) {
      deactivate();
      return;
    }
    if (local.value && value !== local.value.text) updateTooltip();
  });
  observer.observe(element, { attributes: true, attributeFilter: ["data-tooltip"] });
}

function activate(element: Element) {
  if (element === target) return;
  deactivate();
  target = element;
  observe(element);
  // A preview clears the row tooltip when it opens. Give it time to do so.
  const delay = element.matches(".tab-row, .favorite-open") ? TAB_PREVIEW.delay + 50 : SHOW_DELAY;
  showTimer = window.setTimeout(() => {
    showTimer = undefined;
    if (target !== element || suppressed || !element.isConnected) return;
    updateTooltip();
  }, delay);
}

function onPointerOver(event: PointerEvent) {
  if (event.pointerType === "touch" || event.buttons) return;
  pointerX = event.clientX;
  pointerY = event.clientY;
  const element = findTarget(event.target);
  if (element) activate(element);
}

function onPointerOut(event: PointerEvent) {
  if (target && findTarget(event.relatedTarget) !== target) deactivate();
}

function onPointerMove(event: PointerEvent) {
  pointerX = event.clientX;
  pointerY = event.clientY;
  if (target && !target.isConnected) deactivate();
}

function dismiss() {
  if (target) hide();
}

function onKeyDown(event: KeyboardEvent) {
  if (event.key === "Escape") dismiss();
}

function onVisibilityChange() {
  if (document.hidden) deactivate();
}

function onWindowBlur() {
  deactivate();
}

function onWindowResize() {
  if (local.value) updateTooltip();
  else if (target) hide();
  else if (remote.value) place();
}

function onScroll() {
  if (!target) return;
  const under = document.elementFromPoint(pointerX, pointerY);
  if (!under || (under !== target && !target.contains(under))) deactivate();
  else hide();
}

onMounted(() => {
  document.addEventListener("pointerover", onPointerOver, true);
  document.addEventListener("pointerout", onPointerOut, true);
  document.addEventListener("pointermove", onPointerMove, true);
  document.addEventListener("pointerdown", dismiss, true);
  document.addEventListener("contextmenu", dismiss, true);
  document.addEventListener("scroll", onScroll, true);
  document.addEventListener("visibilitychange", onVisibilityChange);
  window.addEventListener("keydown", onKeyDown, true);
  window.addEventListener("blur", onWindowBlur);
  window.addEventListener("resize", onWindowResize);
});

onBeforeUnmount(() => {
  deactivate();
  channel?.close();
  document.removeEventListener("pointerover", onPointerOver, true);
  document.removeEventListener("pointerout", onPointerOut, true);
  document.removeEventListener("pointermove", onPointerMove, true);
  document.removeEventListener("pointerdown", dismiss, true);
  document.removeEventListener("contextmenu", dismiss, true);
  document.removeEventListener("scroll", onScroll, true);
  document.removeEventListener("visibilitychange", onVisibilityChange);
  window.removeEventListener("keydown", onKeyDown, true);
  window.removeEventListener("blur", onWindowBlur);
  window.removeEventListener("resize", onWindowResize);
});
</script>

<template>
  <Teleport to="body">
    <Transition name="app-tooltip">
      <div v-if="displayed" ref="bubble" class="app-tooltip" role="tooltip">
        <template v-for="(part, index) in parts" :key="index">
          <kbd v-if="part.kind === 'kbd'">{{ part.text }}</kbd>
          <template v-else>{{ part.text }}</template>
        </template>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.app-tooltip {
  position: fixed;
  z-index: 20000;
  width: max-content;
  max-width: min(300px, calc(100vw - 16px));
  padding: 4px 8px;
  border: 0;
  border-radius: 7px;
  background: var(--panel);
  color: var(--ink);
  box-shadow: 0 2px 8px rgb(0 0 0 / 0.12), 0 1px 2px rgb(0 0 0 / 0.06);
  font-size: 12px;
  font-weight: 450;
  line-height: 1.35;
  text-align: left;
  white-space: pre-line;
  overflow-wrap: anywhere;
  pointer-events: none;
  transform-origin: center bottom;
  will-change: transform, opacity;
}
.app-tooltip kbd { vertical-align: middle; }
:global(:root[data-theme="dark"]) .app-tooltip {
  box-shadow: 0 3px 10px rgb(0 0 0 / 0.28), 0 1px 2px rgb(0 0 0 / 0.16);
}
.app-tooltip-enter-active {
  transition: opacity 140ms ease-out, transform 220ms cubic-bezier(0.22, 1, 0.36, 1);
}
.app-tooltip-leave-active {
  transition: opacity 110ms ease-in, transform 150ms cubic-bezier(0.4, 0, 0.2, 1);
}
.app-tooltip-enter-from {
  opacity: 0;
  transform: scale(0.88);
}
.app-tooltip-leave-to {
  opacity: 0;
  transform: scale(0.94);
}
</style>
