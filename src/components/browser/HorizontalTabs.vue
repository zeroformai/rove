<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import { provideTabDrag } from "../../lib/tab-drag";
import type { Tab } from "../../lib/types";
import Icon from "../common/Icon.vue";
import SpaceGlyph from "../common/SpaceGlyph.vue";
import BrowserMenuTrigger from "./BrowserMenuTrigger.vue";
import Favorites from "./Favorites.vue";
import SpaceList from "./SpaceList.vue";
import TabMenu from "./TabMenu.vue";
import PinFolderMenu from "./PinFolderMenu.vue";

const b = useBrowser();
const bar = ref<HTMLElement>();
const viewport = ref<HTMLElement>();
const content = ref<HTMLElement>();
const drag = provideTabDrag(bar, true);
const overflow = ref(false);
const atStart = ref(true);
const atEnd = ref(true);

function showMenu(event: MouseEvent, tab: Tab) {
  b.contextMenu = { x: event.clientX, y: event.clientY, tab };
}
function syncScroll() {
  const el = viewport.value!;
  atStart.value = el.scrollLeft < 1;
  atEnd.value = el.scrollLeft + el.clientWidth >= content.value!.offsetWidth - 1;
}
function revealActive() {
  const el = viewport.value;
  if (!el || b.dragging) return;
  const active = el.querySelector<HTMLElement>(".tab-row.selected:not([inert]), .favorite-open.chosen, .pin-folder-active");
  if (!active) return;
  const bounds = el.getBoundingClientRect(), rect = active.getBoundingClientRect();
  if (rect.left < bounds.left - 0.5) el.scrollLeft += Math.round(rect.left - bounds.left);
  else if (rect.right > bounds.right + 0.5) el.scrollLeft += Math.round(rect.right - bounds.right);
}
function scroll(direction: number) {
  const el = viewport.value!;
  el.scrollLeft += direction * Math.max(96, el.clientWidth * .7);
}
function wheel(event: WheelEvent) {
  if (event.defaultPrevented || event.ctrlKey || event.metaKey || !overflow.value || !event.deltaY || Math.abs(event.deltaX) >= Math.abs(event.deltaY)) return;
  event.preventDefault();
  const el = viewport.value!;
  el.scrollLeft += event.deltaY * (event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? el.clientWidth : 1);
}
function navigate(event: KeyboardEvent) {
  if (event.altKey || event.ctrlKey || event.metaKey || !(event.target instanceof HTMLElement) || !event.target.matches('[role="tab"]')) return;
  if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
  const tabs = [...viewport.value!.querySelectorAll<HTMLElement>('[role="tab"]:not([inert])')];
  const i = tabs.indexOf(event.target);
  const next = event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1 : i + (event.key === "ArrowRight" ? 1 : -1);
  event.preventDefault();
  const target = tabs[(next + tabs.length) % tabs.length];
  target?.focus({ preventScroll: true });
  target?.click();
}

const observer = new ResizeObserver(() => {
  // Compare against the full track so showing the arrows cannot keep them visible.
  overflow.value = content.value!.offsetWidth > viewport.value!.parentElement!.clientWidth;
  revealActive();
  syncScroll();
});
onMounted(() => {
  observer.observe(viewport.value!);
  observer.observe(content.value!);
});
onBeforeUnmount(() => observer.disconnect());
// Let TransitionGroup finish measuring before changing the scroll offset.
watch([() => b.state.activeSpace, () => b.state.activeTab, () => b.active?.bookmarkId], () => nextTick(revealActive));
</script>

<template>
  <div ref="bar" class="horizontal-bar" data-window-control @pointerdown="drag.press" @lostpointercapture="drag.captureLost">
    <BrowserMenuTrigger />
    <div class="horizontal-track" @wheel="wheel">
      <button v-if="overflow" class="icon-button scroll-tabs" :aria-label="b.t('向左滚动')" :disabled="atStart" @click="scroll(-1)">
        <Icon name="chevronDown" :size="14" />
      </button>
      <div ref="viewport" class="horizontal-scroll" @scroll="syncScroll" @keydown="navigate" :inert="b.spaceFormOpen">
        <div ref="content" class="horizontal-content">
          <div class="horizontal-workspace">
            <span v-if="b.inPrivate" class="horizontal-space-name"><Icon name="shield" :size="16" />InPrivate</span>
            <button v-else class="horizontal-space-name" :data-tooltip="b.t('{name} · 编辑空间', { name: b.space.name })"
              @click="b.toggleSpaceEditor(b.space.id)">
              <SpaceGlyph v-if="b.space.icon" :icon="b.space.icon" :size="16" />
              <span>{{ b.space.name }}</span>
            </button>
            <Favorites v-if="!b.inPrivate" />
          </div>
          <SpaceList :key="b.space.id" horizontal :space-id="b.space.id" @menu="showMenu" />
        </div>
      </div>
      <button v-if="overflow" class="icon-button scroll-tabs" :aria-label="b.t('向右滚动')" :disabled="atEnd" @click="scroll(1)">
        <Icon name="chevronDown" :size="14" />
      </button>
    </div>
    <button class="icon-button horizontal-new-tab" :aria-label="b.t('新建标签页')" :data-tooltip="b.shortcutTitle(b.t('新建标签页'), 'new')" :disabled="b.spaceFormOpen" @click="b.openCommand()">
      <Icon name="plus" :size="18" />
    </button>
    <TabMenu v-if="!b.nativePopup" />
    <PinFolderMenu v-if="!b.nativePopup" />
  </div>
</template>
