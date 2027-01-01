<script setup lang="ts">
import { useBrowser } from "../../stores/browser";
import { titlebarDragRegions } from "../../lib/window-chrome";
import Icon from "../common/Icon.vue";
import PinnedExtensions from "./PinnedExtensions.vue";
import PageToolbar from "./PageToolbar.vue";
import { nextTick, onMounted, onBeforeUnmount, ref, shallowRef, watch } from "vue";
const props = defineProps<{ split: boolean; reduceMotion: boolean }>();
const b = useBrowser();
const buttons = ref<HTMLElement>();
const librarySlide = shallowRef<Animation>();
type CaptionFrame = { bounds: DOMRect; scale: number; opacity: number };
let previous: CaptionFrame | undefined;
let movement: Animation | undefined;
let frameId = 0;
function presentation(group: HTMLElement) {
  const style = getComputedStyle(group);
  return { scale: Number(style.getPropertyValue("--caption-scale")) || 1, opacity: Number(style.opacity) };
}
function captureBounds() {
  const group = buttons.value;
  if (group) previous = { bounds: group.getBoundingClientRect(), ...presentation(group) };
}
defineExpose({ captureBounds, report });

function stopMovement() {
  cancelAnimationFrame(frameId);
  movement?.cancel();
  movement = undefined;
}
function onResize() {
  // The old position was measured against the previous viewport.
  previous = undefined;
  stopMovement();
  report();
}
function syncMovement() {
  // Windows paints its own glyphs above the WebView.
  report();
  if (movement?.playState === "running") frameId = requestAnimationFrame(syncMovement);
}
function animateButtons(group: HTMLElement, from: CaptionFrame) {
  const old = from.bounds, to = group.getBoundingClientRect();
  if (!old.width || !old.height || !to.width || !to.height) return;
  const dx = old.x - to.x, dy = old.y - to.y;
  const moved = Math.max(Math.abs(dx), Math.abs(dy), Math.abs(old.width - to.width), Math.abs(old.height - to.height)) > .5;
  if (!moved && from.opacity === 1 && from.scale === 1) return;

  // The two frames at the same offset switch positions only while invisible.
  // If reversed before the switch, spring back from the current size in place.
  const frames: Keyframe[] = [];
  if (moved) {
    const hold = `translate(${dx}px, ${dy}px) scale(${old.width / to.width}, ${old.height / to.height})`;
    frames.push(
      { transform: hold, opacity: from.opacity, "--caption-scale": from.scale, easing: "ease-in" },
      { transform: hold, opacity: 0, "--caption-scale": .45, offset: .3 },
    );
  }
  return group.animate([
    ...frames,
    { transform: "none", opacity: moved ? 0 : from.opacity, "--caption-scale": moved ? .45 : from.scale,
      offset: moved ? .3 : 0, easing: "cubic-bezier(.2,.75,.3,1)" },
    { opacity: 1, "--caption-scale": 1.12, offset: moved ? .68 : .54, easing: "ease-in-out" },
    { "--caption-scale": .98, offset: moved ? .88 : .83, easing: "ease-out" },
    { "--caption-scale": 1 },
  ], { duration: moved ? 340 : 240 });
}
watch([() => props.split, () => b.state.sidebarCollapsed, () => props.reduceMotion], () => {
  const from = previous;
  previous = undefined;
  stopMovement();
  const group = buttons.value;
  if (from && group && !props.reduceMotion && !b.onboardingOpen) movement = animateButtons(group, from);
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
// During a Library slide, paint and hit-test the buttons in the same frame as
// the toolbar. Sending every intermediate position to the layered HWND lags.
watch([() => b.libraryOpen, () => b.librarySpaces], () => {
  if (!b.native || b.linux) return;
  const track = header.value?.closest(".browser-shell")?.querySelector(".sidebar-track");
  const slide = track?.getAnimations().find(animation =>
    animation instanceof CSSTransition && animation.transitionProperty === "width");
  const wasSliding = !!librarySlide.value;
  librarySlide.value = slide;
  if (!slide) return report();
  if (!wasSliding) sendChrome();
  const finish = () => {
    // A reversal replaces the transition before the old one is cancelled.
    if (librarySlide.value !== slide) return;
    librarySlide.value = undefined;
    report();
  };
  void slide.finished.then(finish, finish);
}, { flush: "post" });
function report() {
  if (!librarySlide.value) sendChrome();
}
function sendChrome() {
  if (!b.native || !maximize.value) return;
  const shell = maximize.value.closest('.browser-shell')!;
  const r = maximize.value.getBoundingClientRect(), style = getComputedStyle(shell);
  const frame = style.backgroundImage === "none"
    ? style.backgroundColor
    : style.getPropertyValue("--frame-gradient-start").trim();
  const hover = style.getPropertyValue(!props.split && !b.onboardingOpen && !b.settings.horizontalTabs ? "--separator" : "--hover").trim();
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
  const animating = movement?.playState === "running" || movement?.playState === "paused";
  const caption = props.split || animating
    ? [...actions.children].map(element => element.getBoundingClientRect())
    : [actions.getBoundingClientRect()];
  const dragRegions = dragSurfaces().flatMap(surface => {
    const bounds = surface.getBoundingClientRect();
    if (surface.matches(".split-sidebar-top, .sidebar .titlebar-identity")) {
      if (b.state.sidebarCollapsed || b.libraryOpen) return [];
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
    webCaption: !!librarySlide.value,
    captionPresentation: animating ? presentation(buttons.value!) : undefined,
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
  <header ref="header" class="window-chrome" @transitionend.self="report" @transitioncancel.self="report" :class="split ? 'split-window-chrome' : 'titlebar'"
    :data-window-drag="split ? undefined : ''">
    <div v-if="b.onboardingOpen" class="titlebar-identity">
      <span class="app-logo" aria-hidden="true" />
      <span class="app-name">Rove</span>
    </div>
    <slot v-else-if="b.settings.horizontalTabs" />
    <PageToolbar v-else-if="!split" data-chrome-motion="titlebar" />
    <div class="titlebar-actions">
      <PinnedExtensions v-if="!b.settings.horizontalTabs && (!split || !b.state.sidebarCollapsed)" />
      <div ref="buttons" class="window-controls" :class="{ 'caption-motion': !reduceMotion, 'web-caption': librarySlide }">
        <button :aria-label="b.t('最小化')" :data-tooltip="b.t('最小化')"
          @click="b.send({ type: 'window', action: 'minimize' })">
          <Icon name="minimize" :size="20" />
        </button>
        <button ref="maximize" :aria-label="b.t('最大化或还原')" :data-tooltip="b.t('最大化或还原')"
          @click="b.send({ type: 'window', action: 'maximize' })">
          <Icon name="maximize" :size="20" :class="{ 'caption-restore': b.windowMaximized }" />
        </button>
        <button class="window-close" :aria-label="b.t('关闭窗口')" :data-tooltip="b.t('关闭窗口')"
          @click="b.send({ type: 'window', action: 'close' })">
          <Icon name="close" :size="20" />
        </button>
      </div>
    </div>
  </header>
</template>
