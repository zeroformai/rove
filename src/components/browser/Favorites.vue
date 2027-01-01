<script lang="ts">
// The two tab layouts mount separate grids. Reuse sampled icon colors so
// switching layouts doesn't synchronously read every favicon back from the GPU.
const palettes = shallowReactive(new Map<string, string[]>());
</script>

<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, shallowReactive, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import { faviconPalette, sameOrigin } from "../../lib/favicon";
import { host } from "../../lib/address";
import { siteLogos } from "../../lib/site-logos";
import { useTabDrag } from "../../lib/tab-drag";
import { MAX_FAVORITES } from "../../lib/favorites";
import type { Favorite } from "../../lib/types";
import Favicon from "../common/Favicon.vue";
import FavoriteMenu from "./FavoriteMenu.vue";
import Icon from "../common/Icon.vue";
const b = useBrowser();
const drag = useTabDrag()?.state;
const grid = ref<HTMLElement>();
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
const layoutAnimations = new Set<Animation>();
const tiles = computed(() => {
  const seen = new Set<string>();
  return b.state.favorites.filter(f => {
    const visible = !f.splitWith || !seen.has(f.splitWith);
    seen.add(f.id);
    return visible;
  });
});
const live = (f: Favorite) => b.liveBookmarks.get(f.id);
const favicon = (f: Favorite) => {
  const tab = live(f);
  // Newly selected sites should enter with their logo before a tab has loaded.
  return f.favicon || (tab && sameOrigin(tab.url, f.url) ? tab.favicon : undefined) || siteLogos.get(host(f.url));
};
const partner = (f: Favorite) => f.splitWith ? b.favoriteById.get(f.splitWith) : undefined;
const chosen = (f: Favorite) => !!b.active?.bookmarkId && (b.active.bookmarkId === f.id || b.active.bookmarkId === f.splitWith);
const iconSources = computed(() => new Set(b.state.favorites.map(favicon)));
watch(iconSources, sources => {
  for (const src of palettes.keys()) if (!sources.has(src)) palettes.delete(src);
}, { immediate: true });
function sampleIcon(event: Event) {
  const image = event.target;
  if (!(image instanceof HTMLImageElement)) return;
  const src = image.getAttribute("src");
  // Skip Favicon's cross-origin /favicon.ico fallback until the host supplies pixels.
  if (src && iconSources.value.has(src) && !palettes.has(src)) palettes.set(src, faviconPalette(image));
}
function borderColors(f: Favorite) {
  const other = partner(f);
  const [primary, secondary] = palettes.get(favicon(f) ?? "") ?? [];
  const paired = other && palettes.get(favicon(other) ?? "")?.[0];
  return { "--favorite-start": primary ?? paired, "--favorite-end": paired ?? secondary };
}
function open(f: Favorite, e: MouseEvent) {
  const target = e.currentTarget as HTMLElement;
  const other = partner(f);
  const id = other && e.clientX > target.getBoundingClientRect().left + target.clientWidth / 2 ? other.id : f.id;
  b.send({ type: "bookmarkOpen", id });
}
function showMenu(e: MouseEvent, favorite: Favorite) {
  b.contextMenu = { favorite, x: e.clientX, y: e.clientY };
}

function stopLayoutMotion() {
  for (const animation of layoutAnimations) animation.cancel();
  layoutAnimations.clear();
}
function canAnimate() {
  return b.animationOn("favorites") && !reducedMotion.matches && !b.settings.reduceMotion && !b.state.sidebarCollapsed && !b.sidebarResizing;
}
function stopIfNeeded() { if (!canAnimate()) stopLayoutMotion(); }
reducedMotion.addEventListener("change", stopIfNeeded);
watch([() => b.animationOn("favorites"), () => b.settings.reduceMotion, () => b.state.sidebarCollapsed, () => b.sidebarResizing], stopIfNeeded);
onBeforeUnmount(() => {
  reducedMotion.removeEventListener("change", stopIfNeeded);
  stopLayoutMotion();
});

function animateLayout(element: Element, frames: PropertyIndexedKeyframes) {
  const animation = element.animate(frames, { duration: 200, easing: "cubic-bezier(0.23, 1, 0.32, 1)", fill: "backwards" });
  layoutAnimations.add(animation);
  const forget = () => layoutAnimations.delete(animation);
  void animation.finished.then(forget, forget);
}

watch(() => b.settings.favoritesPerRow, async (_, __, onCleanup) => {
  const element = grid.value;
  if (!element || !canAnimate()) return;
  const before = element.getBoundingClientRect();
  const tilesBefore = Array.from(element.children, tile => ({ tile, rect: tile.getBoundingClientRect() }));
  stopLayoutMotion();
  let cancelled = false;
  onCleanup(() => { cancelled = true; });
  await nextTick();
  if (cancelled || grid.value !== element || !canAnimate()) return;

  // Measure the reflow before starting any animations. Tile widths interpolate
  // without stretching their icons, and the tab list follows the grid height.
  const after = element.getBoundingClientRect();
  const destinations = tilesBefore.filter(({ tile }) => tile.parentElement === element)
    .map(({ tile, rect }) => ({ tile, rect, target: tile.getBoundingClientRect() }));
  if (before.height !== after.height) animateLayout(element, { height: [`${before.height}px`, `${after.height}px`] });
  for (const { tile, rect, target } of destinations) {
    const x = rect.left - before.left - (target.left - after.left);
    const y = rect.top - before.top - (target.top - after.top);
    if (x || y || rect.width !== target.width) {
      animateLayout(tile, { translate: [`${x}px ${y}px`, "0px 0px"], width: [`${rect.width}px`, `${target.width}px`] });
    }
  }
});
</script>
<template>
  <div v-if="tiles.length || (drag?.dragging && !drag.folder)" ref="grid" class="favorites" :style="{gridTemplateColumns: b.settings.favoritesPerRow ? `repeat(${b.settings.favoritesPerRow}, minmax(0, 1fr))` : 'repeat(auto-fit, minmax(56px, 1fr))'}" :aria-label="b.t('常用网站')">
    <div v-for="f in tiles" :key="f.id" class="favorite-tile" :class="{ 'favorite-drag-source': drag?.dragging && drag.key === f.id }" :data-bookmark-id="f.id" @contextmenu.prevent="showMenu($event, f)" @mousedown.middle.prevent @auxclick.middle.prevent.stop="b.send({ type: 'bookmarkUnload', id: f.id })">
    <button class="favorite-open" @load.capture="sampleIcon"
      :data-tooltip="b.previewTarget === f.id ? undefined : f.title"
      :aria-describedby="b.previewTarget === f.id ? 'tab-hover-preview' : undefined"
      :aria-label="f.title"
      :class="{
        chosen: chosen(f),
        'favorite-loaded': live(f) || (partner(f) && live(partner(f)!)),
      }"
      @click="open(f, $event)"
    >
      <Favicon :url="f.url" :favicon="favicon(f)" /><Favicon v-if="partner(f)" :url="partner(f)!.url" :favicon="favicon(partner(f)!)" />
    </button>
    <span v-if="chosen(f)" class="favorite-outline" aria-hidden="true" :style="borderColors(f)" />
    <button v-if="live(f) || (partner(f) && live(partner(f)!))" class="favorite-close" :aria-label="b.t('卸载网页 {name}', { name: f.title })" :data-tooltip="b.t('卸载网页（保留常用网站）')" @click.stop="b.send({ type: 'bookmarkUnload', id: f.id })"><Icon name="close" :size="9" /></button>
    </div>
    <div v-if="drag?.overFavorites && drag.source && tiles.length && !b.settings.favoritesPerRow && b.state.favorites.length < MAX_FAVORITES"
      class="favorite-drag-slot" aria-hidden="true" />
    <div v-if="!tiles.length" class="favorite-drop-target">{{ b.t('常用网站') }}</div>
  </div>
  <FavoriteMenu v-if="!b.nativePopup" />
</template>
