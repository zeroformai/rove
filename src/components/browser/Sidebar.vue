<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import type { Tab } from "../../lib/types";
import Icon from "../common/Icon.vue";
import SpaceGlyph from "../common/SpaceGlyph.vue";
import Favorites from "./Favorites.vue";
import NowPlaying from "./NowPlaying.vue";
import UpdateNotice from "./UpdateNotice.vue";
import TabMenu from "./TabMenu.vue";
import PinFolderMenu from "./PinFolderMenu.vue";
import SpaceDeck from "./SpaceDeck.vue";
import WorkspaceSwitcher from "./WorkspaceSwitcher.vue";
import SpaceCreatePage from "./SpaceCreatePage.vue";
import SpaceEditor from "./SpaceEditor.vue";
import { provideTabDrag } from "../../lib/tab-drag";
import { SPACE_SWIPE, settleFrames, type SwipeSurface } from "../../lib/space-swipe";
const b = useBrowser();
const sidebar = ref<HTMLElement>();
const tabDrag = provideTabDrag(sidebar);
const spaceDeck = ref<InstanceType<typeof SpaceDeck>>();
const spaceName = ref<HTMLElement>();
const pageTrack = ref<HTMLElement>();
const editorSession = ref<{ id: number; creating: boolean }>();
const editorPull = ref(0);
const systemMotion = matchMedia("(prefers-reduced-motion: reduce)");
const editorBlocked = computed(() => b.browserMenuOpen || b.quitOpen || b.sidebarResizing || Boolean(b.peek || b.contextMenu));
let pageSlide: Animation | undefined;
let slideGeneration = 0, nextSession = 0;
let exitVelocity: number | undefined;
let pageWidth = 0;

function reducedMotion() { return !b.animationOn("spaceEditor") || systemMotion.matches || b.settings.reduceMotion; }
function presentedOffset(editing: boolean) {
  if (pageSlide && pageTrack.value) return new DOMMatrixReadOnly(getComputedStyle(pageTrack.value).transform).m41;
  return editing ? -pageWidth + editorPull.value : 0;
}
function stopPageSlide() {
  slideGeneration++;
  pageSlide?.cancel();
  pageSlide = undefined;
}
async function slidePage(from: number, velocity?: number) {
  stopPageSlide();
  const generation = slideGeneration;
  editorPull.value = 0;
  await nextTick();
  if (generation !== slideGeneration) return;
  const to = b.spaceFormOpen ? -pageWidth : 0;
  if (pageTrack.value && !reducedMotion() && !b.state.sidebarCollapsed && Math.abs(from - to) > 0.1) {
    const spring = velocity === undefined ? undefined : settleFrames(from - to, velocity, to);
    const slide = pageTrack.value.animate(spring?.frames ?? [
      { transform: `translateX(${from}px)` }, { transform: `translateX(${to}px)` },
    ], { duration: spring?.duration ?? SPACE_SWIPE.switchDuration, easing: spring ? "linear" : SPACE_SWIPE.ease, fill: "both" });
    pageSlide = slide;
    const startedAt = document.timeline.currentTime;
    if (startedAt !== null) slide.startTime = startedAt;
    try { await slide.finished; } catch { return; }
    if (generation !== slideGeneration) return;
    stopPageSlide();
  }
  if (!b.spaceFormOpen) editorSession.value = undefined;
}

function dismissEditor(restoreFocus: boolean) {
  b.closeSpaceEditor();
  if (restoreFocus) void nextTick(() => spaceName.value?.focus({ preventScroll: true }));
}
const editorSwipe: SwipeSurface = {
  geometry: () => ({ width: pageWidth, hasLeft: true, hasRight: false }),
  begin() {
    const shown = presentedOffset(true) + pageWidth;
    stopPageSlide();
    return shown;
  },
  move(pulled) { editorPull.value = reducedMotion() ? 0 : pulled; },
  settle(direction, velocity) {
    if (!b.spaceFormOpen) return;
    if (direction === -1) {
      exitVelocity = velocity;
      if (b.spaceCreation) {
        b.closeSpaceCreation();
        void nextTick(() => spaceName.value?.focus({ preventScroll: true }));
      } else dismissEditor(true);
    } else void slidePage(presentedOffset(true), velocity);
  },
};
function wheel(event: WheelEvent) {
  spaceDeck.value?.wheel(event, b.spaceFormOpen && !editorBlocked.value ? editorSwipe : undefined);
}
watch([() => b.spaceEditor, () => b.spaceCreation], ([id, draft], [previous, previousDraft]) => {
  const from = presentedOffset(Boolean(previous || previousDraft));
  const velocity = exitVelocity;
  exitVelocity = undefined;
  spaceDeck.value?.cancel();
  if (id || draft) editorSession.value = { id: ++nextSession, creating: Boolean(draft) };
  void slidePage(from, velocity);
}, { immediate: true });
watch(editorBlocked, (blocked) => { if (blocked) spaceDeck.value?.cancel(); });
function resetPageSlide() {
  stopPageSlide();
  editorPull.value = 0;
  if (!b.spaceFormOpen) editorSession.value = undefined;
}
watch(pageTrack, (track, _, onCleanup) => {
  pageWidth = track?.clientWidth ?? 0;
  if (!track) return;
  const observer = new ResizeObserver(() => {
    const width = track.clientWidth;
    if (width === pageWidth) return;
    pageWidth = width;
    spaceDeck.value?.cancel();
    resetPageSlide();
  });
  observer.observe(track);
  onCleanup(() => observer.disconnect());
}, { flush: "post" });
watch(reducedMotion, resetPageSlide);
onMounted(() => systemMotion.addEventListener("change", resetPageSlide));
onBeforeUnmount(() => {
  stopPageSlide();
  systemMotion.removeEventListener("change", resetPageSlide);
});
function showMenu(e: MouseEvent, tab: Tab) {
  b.contextMenu = {
    x: e.clientX,
    y: e.clientY,
    tab,
  };
}
</script>
<template>
  <aside ref="sidebar" class="sidebar" :data-sidebar-density="b.settings.sidebarDensity" :aria-label="b.t('浏览器侧栏')" @wheel="wheel"
    @pointerdown="tabDrag.press" @lostpointercapture="tabDrag.captureLost">
    <template v-if="b.splitPartner">
      <div class="split-sidebar-top" data-window-drag data-chrome-motion="sidebar-toolbar">
        <button class="icon-button" :aria-label="b.t('收起侧栏')" :title="b.shortcutTitle(b.t('收起侧栏'), 'sidebar')"
          data-window-control @click="b.send({ type: 'sidebar' })">
          <Icon name="sidebar" :size="14" />
        </button>
      </div>
    </template>
    <div v-else class="titlebar-identity" data-window-drag data-chrome-motion="app-name">
      <span class="app-name">Rove</span>
    </div>
    <div class="sidebar-pages">
      <div ref="pageTrack" class="sidebar-page-track" :style="{ transform: b.spaceFormOpen ? `translateX(calc(-100% + ${editorPull}px))` : undefined }">
        <div class="sidebar-tabs-page" :inert="b.spaceFormOpen" :aria-hidden="b.spaceFormOpen">
          <div class="sidebar-header">
            <h1 v-if="b.inPrivate" class="space-name"><Icon name="shield" :size="18" /><span>InPrivate</span></h1>
            <h1 v-else ref="spaceName" class="space-name editable" :class="{compact: !b.settings.largeSpaceNames}" :title="b.t('{name} · 编辑空间', { name: b.space.name })" role="button" tabindex="0" @click="b.toggleSpaceEditor(b.space.id)" @keydown.enter.prevent="b.toggleSpaceEditor(b.space.id)">
              <SpaceGlyph v-if="b.space.icon" :icon="b.space.icon" :size="b.settings.largeSpaceNames ? 22 : 13" />
              <span>{{ b.space.name }}</span>
            </h1>
          </div>
          <Favorites v-if="!b.inPrivate" />
          <SpaceDeck ref="spaceDeck" :blocked="b.inPrivate || b.overlay || Boolean(b.peek) || Boolean(b.contextMenu)" @menu="showMenu" />
          <NowPlaying />
          <UpdateNotice />
        </div>
        <div v-if="editorSession" :key="editorSession.id" class="sidebar-editor-page" :inert="!b.spaceFormOpen" :aria-hidden="!b.spaceFormOpen">
          <SpaceCreatePage v-if="editorSession.creating" />
          <SpaceEditor v-else :inactive="!b.spaceEditor" @dismiss="dismissEditor" />
        </div>
      </div>
    </div>
    <WorkspaceSwitcher /><TabMenu v-if="!b.nativePopup" /><PinFolderMenu v-if="!b.nativePopup" />
  </aside>
</template>

<style scoped>
.sidebar-pages {
  flex: 1;
  min-height: 0;
  overflow: clip;
}
.sidebar-page-track {
  position: relative;
  height: 100%;
}
.sidebar-tabs-page,
.sidebar-editor-page {
  position: absolute;
  inset-block: 0;
  width: 100%;
  display: flex;
  flex-direction: column;
}
.sidebar-tabs-page { left: 0; }
.sidebar-editor-page { left: 100%; }
</style>
