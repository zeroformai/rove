<script setup lang="ts">
import { useBrowser } from "../../stores/browser";
import { titlebarDragRegions } from "../../lib/window-chrome";
import Icon from "../common/Icon.vue";
import PinnedExtensions from "./PinnedExtensions.vue";
import PageToolbar from "./PageToolbar.vue";
import { nextTick, onMounted, onBeforeUnmount, ref, watch } from "vue";
const props = defineProps<{ split: boolean; reduceMotion: boolean }>();
const b = useBrowser();
const buttons = ref<HTMLElement>();
let previous: DOMRect | undefined;
let movement: Animation | undefined;
let frameId = 0;
function captureBounds() {
  previous = buttons.value?.getBoundingClientRect();
}
defineExpose({ captureBounds });

function stopMovement() {
  cancelAnimationFrame(frameId);
  movement?.cancel();
  movement = undefined;
}
function onResize() {
  // The translation was measured against the previous viewport.
  stopMovement();
  report();
}
function syncMovement() {
  // Transforms move the native caption hit targets without firing ResizeObserver.
  report();
  if (movement?.playState === "running") frameId = requestAnimationFrame(syncMovement);
}
watch([() => props.split, () => b.state.sidebarCollapsed, () => props.reduceMotion], () => {
  const from = previous;
  previous = undefined;
  stopMovement();
  const group = buttons.value;
  if (from?.width && from.height && group && !props.reduceMotion && !b.onboardingOpen) {
    const to = group.getBoundingClientRect();
    if (to.width && to.height) {
      const dx = from.x - to.x, dy = from.y - to.y;
      movement = group.animate([
        { transform: `translate(${dx}px, ${dy}px) scale(${from.width / to.width}, ${from.height / to.height})` },
        { transform: "none" },
      ], { duration: 180, easing: "cubic-bezier(0.23, 1, 0.32, 1)" });
    }
  }
  if (b.native) syncMovement();
}, { flush: "post" });
const maximize = ref<HTMLButtonElement>();
const header = ref<HTMLElement>();
let observer: ResizeObserver;
let paletteObserver: MutationObserver;
let paletteKey = "";
let palette: { background: number[]; hover: number[]; foreground: number[] };
let context: CanvasRenderingContext2D | null;
const controls = "[data-window-control]";
function dragSurfaces() {
  const shell = header.value?.closest(".browser-shell");
  return shell
    ? [...shell.querySelectorAll<HTMLElement>("[data-window-drag]")]
    : header.value ? [header.value] : [];
}
function report() {
  if (!b.native || !maximize.value) return;
  const shell = maximize.value.closest('.browser-shell')!;
  const r = maximize.value.getBoundingClientRect(), style = getComputedStyle(shell);
  const frame = style.backgroundImage === "none"
    ? style.backgroundColor
    : style.getPropertyValue("--frame-gradient-start").trim();
  const hover = style.getPropertyValue(!props.split && !b.onboardingOpen ? "--separator" : "--hover").trim();
  const foreground = style.getPropertyValue("--icon").trim();
  const nextPalette = JSON.stringify([frame, hover, foreground]);
  if (nextPalette !== paletteKey) {
    if (!context) {
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = 1;
      context = canvas.getContext("2d", { willReadFrequently: true });
    }
    if (!context) return;
    const color = (fill: string) => {
      context!.clearRect(0, 0, 1, 1);
      context!.fillStyle = fill;
      context!.fillRect(0, 0, 1, 1);
      return [...context!.getImageData(0, 0, 1, 1).data];
    };
    palette = { background: color(frame), hover: color(hover), foreground: color(foreground) };
    paletteKey = nextPalette;
  }
  const actions = maximize.value.closest(".titlebar-actions")!;
  const caption = props.split || (movement && movement.playState !== "finished")
    ? [...actions.children].map(element => element.getBoundingClientRect())
    : [actions.getBoundingClientRect()];
  const dragRegions = dragSurfaces().flatMap(surface => {
    const bounds = surface.getBoundingClientRect();
    if (surface.matches(".split-sidebar-top, .sidebar .titlebar-identity")) {
      if (b.state.sidebarCollapsed) return [];
      const track = surface.closest(".sidebar-track")!.getBoundingClientRect();
      const right = Math.min(bounds.right, track.right);
      bounds.x = Math.max(bounds.x, track.left);
      bounds.width = Math.max(0, right - bounds.x);
    }
    if (!bounds.width || !bounds.height) return [];
    return titlebarDragRegions(bounds, [
      ...caption,
      ...[...surface.querySelectorAll(controls)].map(element => element.getBoundingClientRect()),
    ]);
  });
  b.send({
    type: "windowChrome",
    reduceMotion: props.reduceMotion,
    disableHoverMotion: !b.animationOn("hover"),
    maximize: { x: r.x, y: r.y, width: r.width, height: r.height },
    viewportWidth: innerWidth,
    anchorLeft: props.split && !b.state.sidebarCollapsed && !b.settings.sidebarRight,
    dragRegions,
    ...palette,
  });
}
function observeChrome() {
  if (!observer || !maximize.value) return;
  observer.disconnect();
  observer.observe(maximize.value);
  observer.observe(maximize.value.closest(".titlebar-actions")!);
  if (props.split) header.value?.querySelectorAll(".pinned-extensions").forEach(element => observer.observe(element));
  for (const surface of dragSurfaces()) {
    observer.observe(surface);
    surface.querySelectorAll(`.titlebar-identity, ${controls}`).forEach(element => observer.observe(element));
  }
  const track = header.value?.closest(".browser-shell")?.querySelector(".sidebar-track");
  if (track) observer.observe(track);
  report();
}
watch([() => props.split, () => b.onboardingOpen, () => b.settings.sidebarRight, () => b.pinnedExtensions.length], observeChrome, { flush: "post" });
watch(
  [() => b.state.theme, () => b.space.color, () => b.space.translucency, () => b.animationOn("hover")],
  async () => {
    await nextTick();
    report();
  },
);
onMounted(() => {
  window.addEventListener("resize", onResize);
  if (!b.native) return;
  observer = new ResizeObserver(report);
  const shell = maximize.value?.closest('.browser-shell');
  shell?.addEventListener("frame-background-change", report);
  paletteObserver = new MutationObserver(report);
  if (shell) paletteObserver.observe(shell, { attributes: true, attributeFilter: ['class', 'style'] });
  observeChrome();
});
onBeforeUnmount(() => {
  stopMovement();
  maximize.value?.closest('.browser-shell')?.removeEventListener("frame-background-change", report);
  observer?.disconnect();
  paletteObserver?.disconnect();
  window.removeEventListener("resize", onResize);
});
</script>
<template>
  <header ref="header" class="window-chrome" :class="split ? 'split-window-chrome' : 'titlebar'"
    :data-window-drag="split ? undefined : ''">
    <div v-if="b.onboardingOpen" class="titlebar-identity"><span class="app-name">Rove</span></div>
    <PageToolbar v-if="!split && !b.onboardingOpen" data-chrome-motion="titlebar" />
    <div class="titlebar-actions">
      <PinnedExtensions v-if="!split || !b.state.sidebarCollapsed" />
      <div ref="buttons" class="window-controls" :class="{ 'caption-motion': !reduceMotion }">
        <button :aria-label="b.t('最小化')" :title="b.t('最小化')"
          @click="b.send({ type: 'window', action: 'minimize' })">
          <Icon name="minimize" :size="20" />
        </button>
        <button ref="maximize" :aria-label="b.t('最大化或还原')" :title="b.t('最大化或还原')"
          @click="b.send({ type: 'window', action: 'maximize' })">
          <Icon name="maximize" :size="20" :class="{ 'caption-restore': b.windowMaximized }" />
        </button>
        <button class="window-close" :aria-label="b.t('关闭窗口')" :title="b.t('关闭窗口')"
          @click="b.send({ type: 'window', action: 'close' })">
          <Icon name="close" :size="20" />
        </button>
      </div>
    </div>
  </header>
</template>
