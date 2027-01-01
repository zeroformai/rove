<script setup lang="ts">
import {
  computed,
  defineAsyncComponent,
  nextTick,
  onBeforeUnmount,
  onMounted,
  ref,
  watch,
} from "vue";
import { useBrowser } from "../../stores/browser";
import { pageClip } from "../../lib/page-clip";
import type { Rect, Tab } from "../../lib/types";
import Icon from "../common/Icon.vue";
import Peek from "./Peek.vue";
import InPrivatePage from "./InPrivatePage.vue";
import NewTabPage from "./NewTabPage.vue";
import PageToolbar from "./PageToolbar.vue";
import PinnedExtensions from "./PinnedExtensions.vue";
import SplitControls from "./SplitControls.vue";
import { isSettingsUrl } from "../../lib/settings";
import { isHistoryUrl } from "../../lib/address";
import { pageDirection, type PageDirection } from "../../lib/page-motion";
import { clampSplitRatio, splitRatio } from "../../lib/split-layout";
const SettingsPage = defineAsyncComponent(() => import("./SettingsPage.vue"));
const HistoryPage = defineAsyncComponent(() => import("./HistoryPage.vue"));
const props = defineProps<{ sidebarRight: boolean; switchingSide: boolean; deferLayout: boolean }>();
const emit = defineEmits<{ sidebarClosed: [] }>();
const b = useBrowser(),
  primary = ref<HTMLElement>(),
  secondary = ref<HTMLElement>(),
  leftPane = ref<HTMLElement>(),
  rightPane = ref<HTMLElement>(),
  divider = ref<HTMLElement>(),
  container = ref<HTMLElement>(),
  ratio = ref(0.5),
  preferredRatio = ref(0.5),
  resizing = ref(false),
  swapping = ref(false),
  sidebarMotion = ref(false);
const other = computed(() => b.splitPartner);
// WebView2 paints outside Vue. Put a snapshot under the glass in each native
// slot so the blur samples the same part of the page as the live viewport.
const lastDropSide = ref<"left" | "right">();
const showBackdrop = computed(() => b.native && !!lastDropSide.value);
watch(() => b.tabSplitGuide, (side) => {
  if (!side) return;
  if (b.native && !lastDropSide.value) b.send({ type: "thumbnails" });
  lastDropSide.value = side;
});
watch(() => b.dragging, (dragging) => {
  if (!dragging) lastDropSide.value = undefined;
});
const ro = new ResizeObserver(layout);
let finishResize: ((commit?: boolean) => void) | undefined;
let paneAnimations: Animation[] = [];
let reported: { primary: Rect; secondary: Rect | null; sidebar: Rect | null } | undefined;
// Use the same rounded, minimum-clamped seam as the native pages. Apply it
// in the sidebar input callback, before the next ResizeObserver notification.
watch(() => b.sidebarResize, update => {
  const left = update?.leftWidth;
  const style = leftPane.value?.style;
  if (update?.resizing && other.value && typeof left === "number" && Number.isFinite(left) && left > 0)
    style?.setProperty("flex-basis", `${left}px`);
  else style?.removeProperty("flex-basis");
}, { flush: "sync" });
// Zigzag's native ResizeHandle owns the real frames while dragging. This event
// only keeps the shell headers and fallback content in step with native input.
watch(() => b.splitResize, (update) => {
  if (!update || update.id !== b.active?.id || update.other !== other.value?.id) return;
  resizing.value = update.resizing;
  if (update.resizing) displayRatio(update.ratio);
  else if (update.preferredRatio !== undefined) preferredRatio.value = update.preferredRatio;
});
watch([() => b.active?.id, () => b.active?.splitWith], ([left, right], [previousLeft, previousRight]) => {
  finishResize?.();
  resizing.value = false;
  b.splitControls = undefined;
  const panes = [leftPane.value, rightPane.value];
  const swap = Boolean(left && right && left === previousRight && right === previousLeft);
  const from = swap && !b.native ? panes.map(pane => pane?.getBoundingClientRect()).reverse() : [];
  paneAnimations.forEach(animation => animation.cancel());
  paneAnimations = [];
  swapping.value = swap;
  if (!swap) return;
  void nextTick(() => {
    if (b.active?.id !== left || other.value?.id !== right) return;
    swapping.value = false;
    if (b.native || !b.animationOn("splitSwap") || b.settings.reduceMotion || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    panes.forEach((pane, index) => {
      const start = from[index];
      if (!pane || !start) return;
      const end = pane.getBoundingClientRect();
      const x = start.x - end.x, y = start.y - end.y;
      const side = Math.sign(x);
      const frames = Array.from({ length: 13 }, (_, frame) => {
        const t = frame / 12;
        const slide = t ** 3 * (t * (6 * t - 15) + 10);
        const lift = Math.sin(Math.PI * t) ** 2;
        return { transform: `translate(${x * (1 - slide)}px, ${y * (1 - slide) + side * 24 * lift}px) perspective(900px) rotateY(${side * 9 * lift}deg) scale(${1 - 0.068 * lift})` };
      });
      paneAnimations.push(pane.animate(frames, { duration: 360 }));
    });
  });
});
const savedRatio = computed(() => splitRatio(b.state, b.active?.id, other.value?.id));
watch([() => b.active?.id, () => other.value?.id, savedRatio], ([, , value]) => {
  preferredRatio.value = value;
}, { immediate: true });
watch([resizing, () => b.overlay, () => b.peek, () => b.sidebarResizing], ([dragging, overlay, peek, sidebar]) => {
  if (dragging || overlay || peek || sidebar) b.splitControls = undefined;
});
watch(() => b.splitClick, toggleSplitControls);
function positionSplitControls() {
  if (!divider.value || !b.active || !other.value) return;
  const { x, y, width, height } = divider.value.getBoundingClientRect();
  const center = { x: x + width / 2, y: y + height / 2, gap: width, id: b.active.id, other: other.value.id };
  if (b.splitControls?.x !== center.x || b.splitControls?.y !== center.y || b.splitControls?.gap !== width) b.splitControls = center;
}
function toggleSplitControls() {
  if (b.splitControls) b.splitControls = undefined;
  else if (!resizing.value && !b.overlay && !b.peek) positionSplitControls();
}
function paneMotion(tab: () => Tab | undefined) {
  // Zero still fades. An absent direction skips Vue's enter and leave hooks.
  const direction = ref<PageDirection | undefined>(0);
  watch([() => b.space.id, () => tab()?.id, () => tab()?.url], ([space, id], [oldSpace, oldId]) => {
    if (id === oldId) {
      direction.value = b.animationOn("page") ? 0 : undefined;
    } else if (!b.animationOn("tabSwitch")) {
      direction.value = undefined;
    } else {
      direction.value = pageDirection(b.state.tabs.filter(item => item.spaceId === space), oldId, id, space !== oldSpace);
    }
  });
  return direction;
}
const primaryDir = paneMotion(() => b.active);
const secondaryDir = paneMotion(() => other.value);
function availableSplitWidth() {
  return (container.value?.clientWidth ?? 0) - (divider.value?.offsetWidth ?? 0);
}
function displayRatio(value: number) {
  if (value === ratio.value) return;
  ratio.value = value;
  container.value?.style.setProperty("--split-ratio", String(value));
}
function commitSplitRatio(id: string, partner: string, value: number) {
  if (b.active?.id !== id || other.value?.id !== partner) return;
  preferredRatio.value = value;
  b.send({ type: "splitRatio", id, other: partner, ratio: value });
}
function adjustSplitRatio(direction: -1 | 1) {
  const id = b.active?.id, partner = other.value?.id;
  const width = availableSplitWidth();
  if (!id || !partner || width <= 0 || resizing.value) return;
  const current = clampSplitRatio(preferredRatio.value, width);
  const next = clampSplitRatio(current + direction * 0.05, width);
  if (next !== current) commitSplitRatio(id, partner, next);
}
function slotRect(e: HTMLElement) {
  const frame = other.value ? e.parentElement! : container.value!;
  return pageClip(e.getBoundingClientRect(), frame.getBoundingClientRect(), getComputedStyle(frame));
}
// The native popup has its own document. Send the actual address position,
// including changes from split panes, pinned extensions and the sidebar.
function positionCommand() {
  if (b.commandMode !== "edit") return;
  const pane = other.value && b.commandTabId === other.value.id ? rightPane.value : leftPane.value;
  const bar = pane?.querySelector(".address-bar")?.getBoundingClientRect();
  if (!pane || !bar) return;
  const bounds = pane.getBoundingClientRect();
  // Expand toward the navigation buttons on small panes, keeping window
  // controls and the action group to the right of the address unobstructed.
  const right = Math.min(bar.right + 2, bounds.right - 8);
  const x = Math.max(bounds.left + 8, Math.min(bar.left - 2, right - 320));
  const width = Math.max(0, right - x);
  const height = 46;
  const y = Math.max(2, bar.top + (bar.height - height) / 2);
  const prev = b.commandAnchor;
  if (!prev || x !== prev.x || y !== prev.y || width !== prev.width)
    b.commandAnchor = { x, y, width, height };
}
watch([() => b.commandOpen, () => b.commandMode, () => b.commandTabId], positionCommand, { flush: "sync" });
function layout() {
  // A native webview would otherwise cover the shrinking welcome page.
  if (props.deferLayout) return;
  // Native sidebar capture owns the HWNDs and renderer viewports. Feedback
  // changes only the shell; sending its intermediate bounds back creates a loop.
  if (resizing.value || b.sidebarResize?.resizing) return;
  if (!primary.value || !container.value) return;
  if (other.value) {
    const width = availableSplitWidth();
    if (width > 0) displayRatio(Math.floor(width * clampSplitRatio(preferredRatio.value, width)) / width);
  }
  if (b.splitControls) positionSplitControls();
  const card = container.value.getBoundingClientRect();
  if (b.commandOpen) positionCommand();
  // Find, Peek and the new-tab command overlay start below the toolbar.
  const top = primary.value.getBoundingClientRect().top;
  const popup = { x: card.x + container.value.clientLeft, y: top, width: container.value.clientWidth,
    height: Math.max(0, card.bottom - container.value.clientTop - top) };
  if (popup.x !== b.popupArea.x || popup.y !== b.popupArea.y || popup.width !== b.popupArea.width || popup.height !== b.popupArea.height)
    b.popupArea = popup;

  // ResizeObserver runs after layout and before paint. Report this frame's
  // geometry now; another rAF leaves native pages one frame behind the sidebar.
  reported = {
    sidebar: (() => {
      const r = !b.libraryOpen && !sidebarMotion.value && !b.state.sidebarCollapsed && document.querySelector('.sidebar-resize-handle')?.getBoundingClientRect();
      return r ? { x: r.x, y: r.y, width: r.width, height: r.height } : null;
    })(),
    primary: slotRect(primary.value),
    secondary: secondary.value ? slotRect(secondary.value) : null,
  };
  b.send({
    type: "layout",
    ...reported,
    viewport: { width: innerWidth, height: innerHeight },
    liveResize: resizing.value || b.sidebarResizing,
    sidebarMotion: sidebarMotion.value,
  });
}
function resizeSidebar(delta: number) {
  if (!reported) return layout();
  const primary = { ...reported.primary, x: reported.primary.x + (props.sidebarRight ? 0 : delta) };
  let secondary = reported.secondary;
  if (secondary) {
    const total = primary.width + secondary.width;
    const gap = secondary.x - reported.primary.x - primary.width;
    const width = Math.max(0, total - delta);
    primary.width = Math.floor(width * clampSplitRatio(preferredRatio.value, width));
    if (width > 0) displayRatio(primary.width / width);
    secondary = { ...secondary, x: primary.x + primary.width + gap, width: width - primary.width };
  } else primary.width = Math.max(0, primary.width - delta);
  reported = { primary, secondary, sidebar: reported.sidebar ? { ...reported.sidebar, x: reported.sidebar.x + (props.sidebarRight ? -delta : delta) } : null };
  b.send({ type: 'layout', ...reported, liveResize: true, viewport: { width: innerWidth, height: innerHeight } });
}
defineExpose({ layout, resizeSidebar });
let sidebarGeneration = 0;
watch([() => b.settings.horizontalTabs, () => b.state.sidebarCollapsed, () => props.switchingSide, () => props.sidebarRight], () => {
  const ticket = ++sidebarGeneration;
  const track = container.value?.parentElement?.querySelector(".sidebar-track");
  // Reading the running CSS transition also flushes its new target. Retargeting
  // a transition keeps its current width when the shortcut reverses mid-flight.
  const motion = track?.getAnimations().find(animation =>
    animation instanceof CSSTransition && animation.transitionProperty === "width");
  if (!motion && props.switchingSide) {
    emit("sidebarClosed");
    return;
  }
  sidebarMotion.value = Boolean(motion);
  layout();
  if (motion) void motion.finished.catch(() => {}).then(() => {
    if (ticket !== sidebarGeneration) return;
    // Continue the same native motion through the edge change.
    if (props.switchingSide) {
      emit("sidebarClosed");
      return;
    }
    sidebarMotion.value = false;
    layout();
  });
}, { flush: "post" });
watch(
  [
    () => props.deferLayout,
    () => b.active?.id,
    () => b.active?.splitWith,
    () => b.pinnedExtensions.length,
    () => b.sidebarResizing,
    () => b.libraryOpen,
    () => b.linux && b.findOpen,
    preferredRatio,
    resizing,
  ],
  () => { if (!resizing.value) layout(); },
  { flush: "post" },
);
onMounted(() => {
  if (container.value) ro.observe(container.value);
  layout();
  window.addEventListener("resize", layout);
});
// Library moves the page without resizing it. The track remounts on layout changes.
watch([container, () => b.settings.horizontalTabs], ([area, horizontal], _, cleanup) => {
  if (!area || horizontal) return;
  const track = area.parentElement?.querySelector(".sidebar-track");
  if (!track) return;
  ro.observe(track);
  cleanup(() => ro.unobserve(track));
}, { flush: "post" });
onBeforeUnmount(() => {
  sidebarGeneration++;
  finishResize?.();
  paneAnimations.forEach(animation => animation.cancel());
  ro?.disconnect();
  window.removeEventListener("resize", layout);
});
function resize(e: PointerEvent) {
  const id = b.active?.id, partner = other.value?.id;
  if (e.button !== 0 || !id || !partner) return;
  e.preventDefault();
  const handle = e.currentTarget as HTMLElement;
  finishResize?.();
  const grabOffset = e.clientX - handle.getBoundingClientRect().x;
  const area = container.value!;
  const card = area.getBoundingClientRect();
  const primaryRect = slotRect(primary.value!);
  const secondaryRect = slotRect(secondary.value!);
  const gap = handle.offsetWidth;
  const width = availableSplitWidth();
  let draggedRatio: number | undefined;
  handle.setPointerCapture(e.pointerId);
  // Pointer capture keeps dragging over native pages without covering them.
  // Only the live viewport bounds change; no overlay or thumbnail is needed.
  handle.onpointermove = (ev) => {
    if (width <= 0) return;
    if (!resizing.value) {
      if (Math.abs(ev.clientX - e.clientX) < 4) return;
      resizing.value = true;
    }
    const next = (ev.clientX - card.x - area.clientLeft - grabOffset) / width;
    // Match Zigzag's minimumPaneWidth and floor the shared edge once.
    const clamped = clampSplitRatio(next, width);
    const leftWidth = Math.floor(width * clamped);
    const displayed = leftWidth / width;
    if (displayed !== ratio.value) draggedRatio = clamped;
    displayRatio(displayed);
    // Resize real controllers in the input event, before waiting for Vue/layout
    // or a paint callback. Native keeps only the latest pending dimensions.
    b.send({ type: 'layout', liveResize: true,
      viewport: { width: innerWidth, height: innerHeight },
      primary: { ...primaryRect, width: leftWidth },
      secondary: { ...secondaryRect, x: primaryRect.x + leftWidth + gap, width: width - leftWidth },
    });
  };
  const finish = (commit = false) => {
    finishResize = undefined;
    resizing.value = false;
    handle.onpointermove = null;
    handle.onpointerup = null;
    handle.onpointercancel = null;
    handle.onlostpointercapture = null;
    if (handle.hasPointerCapture(e.pointerId)) handle.releasePointerCapture(e.pointerId);
    if (commit && draggedRatio !== undefined) commitSplitRatio(id, partner, draggedRatio);
  };
  finishResize = finish;
  handle.onpointerup = (ev) => {
    const click = !resizing.value && Math.abs(ev.clientX - e.clientX) < 4 && Math.abs(ev.clientY - e.clientY) < 4;
    finish(true);
    if (click) toggleSplitControls();
  };
  handle.onpointercancel = handle.onlostpointercapture = () => finish(true);
}
</script>
<template>
  <main
    ref="container"
    class="page-area"
    :inert="b.spaceFormOpen"
    :aria-hidden="b.spaceFormOpen ? true : undefined"
    :class="{ split: other, resizing: resizing || b.sidebarResizing, 'sidebar-motion-preview': sidebarMotion && !b.native && b.animationOn('sidebarBlur'), 'linux-find': b.linux && b.findOpen }"
    :style="{ '--split-ratio': ratio }"
  >
    <div ref="leftPane" class="page-pane" :role="other ? 'region' : undefined" :aria-label="other ? b.t('左侧窗格') : undefined">
      <slot name="titlebar" />
      <PageToolbar v-if="other && b.active" :pane="b.active" data-chrome-motion="left-pane">
        <PinnedExtensions v-if="b.settings.horizontalTabs || b.state.sidebarCollapsed" />
        <button v-if="!b.inPrivate"
          class="icon-button"
          :data-tooltip="b.t('固定分屏组合')"
          :aria-label="b.t('固定分屏组合')"
          @click="!b.active.pinned && b.send({ type: 'pin' })"
        >
          <Icon name="toolbarPin" :size="20" />
        </button>
      </PageToolbar>
      <div ref="primary" class="webview-slot" :data-page-dir="primaryDir">
        <Transition name="page" :css="!swapping && primaryDir !== undefined">
        <SettingsPage v-if="!b.inPrivate && b.active && isSettingsUrl(b.active.url)" :key="`settings:${b.active.id}`" :tab-id="b.active.id" :url="b.active.url" />
        <HistoryPage v-else-if="!b.inPrivate && b.active && isHistoryUrl(b.active.url)" :key="`history:${b.active.id}`" :tab-id="b.active.id" />
        <component :is="b.inPrivate ? InPrivatePage : NewTabPage"
          v-else-if="b.active?.url === 'era://newtab' || !b.active"
          :key="`newtab:${b.active?.id || 'empty'}`"
          :tab-id="b.active?.id"
        />
        <div v-else-if="!b.native" :key="`preview:${b.active.id}:${b.active.url}`" class="preview-page">
          <Icon name="globe" :size="28" />
          <h2>{{ b.active.title }}</h2>
          <p>{{ b.t('在 Windows 应用中打开真实网页') }}</p>
          <small>{{ b.active.url }}</small>
        </div>
        <img v-else-if="showBackdrop && b.thumbnails[b.active.id]" class="split-drop-backdrop"
          :src="b.thumbnails[b.active.id]" alt="" draggable="false" />
        </Transition>
      </div>
    </div>
    <template v-if="other"
      ><div
        ref="divider"
        class="split-divider"
        :class="{ 'is-hovered': b.splitHovered, 'is-dragging': resizing, 'is-expanded': b.splitControls }"
        role="separator"
        :aria-label="b.t('调整分屏比例')"
        aria-orientation="vertical"
        :aria-valuenow="Math.round(ratio * 100)"
        tabindex="0"
        :aria-description="b.t('拖动调整比例，单击显示分屏操作')"
        @keydown.enter.prevent="toggleSplitControls"
        @keydown.space.prevent="toggleSplitControls"
        @pointerdown="resize"
        @keydown.left.prevent="adjustSplitRatio(-1)"
        @keydown.right.prevent="adjustSplitRatio(1)"
      />
      <div ref="rightPane" class="page-pane" role="region" :aria-label="b.t('右侧窗格')">
        <PageToolbar :pane="other" data-chrome-motion="right-pane" />
        <div ref="secondary" class="webview-slot" :data-page-dir="secondaryDir">
          <Transition name="page" :css="!swapping && secondaryDir !== undefined">
          <SettingsPage v-if="!b.inPrivate && isSettingsUrl(other.url)" :key="`settings:${other.id}`" :tab-id="other.id" :url="other.url" />
          <HistoryPage v-else-if="!b.inPrivate && isHistoryUrl(other.url)" :key="`history:${other.id}`" :tab-id="other.id" />
          <component :is="b.inPrivate ? InPrivatePage : NewTabPage" v-else-if="other.url === 'era://newtab'" :key="`newtab:${other.id}`" :tab-id="other.id" />
          <div
            v-else-if="!b.native"
            :key="`preview:${other.id}:${other.url}`"
            class="preview-page"
          >
            <Icon name="globe" :size="28" />
            <h2>{{ other.title }}</h2>
            <small>{{ other.url }}</small>
          </div>
          <img v-else-if="showBackdrop && b.thumbnails[other.id]" class="split-drop-backdrop"
            :src="b.thumbnails[other.id]" alt="" draggable="false" />
          </Transition>
        </div>
      </div></template
    >
    <SplitControls v-if="!b.nativePopup" />
    <Transition v-if="b.dragging" :key="lastDropSide" name="split-drop" :css="b.animationOn('splitDrop')" appear>
      <div v-if="b.tabSplitGuide" class="split-drop-target" :data-side="b.tabSplitGuide">
        <span class="split-drop-label"><Icon name="split" :size="18" />{{ b.t('拖到这里，打开左右分屏') }}</span>
      </div>
    </Transition>
    <Peek v-if="!b.native" />
    <slot />
  </main>
</template>
