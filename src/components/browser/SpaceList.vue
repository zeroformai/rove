<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import { shareSnapshot } from "../../lib/state-snapshot";
import { useAmbientScrollbar } from "../../lib/ambient-scrollbar";
import type { Tab } from "../../lib/types";
import Icon from "../common/Icon.vue";
import PinnedTabs from "./PinnedTabs.vue";
import TabList from "./TabList.vue";
import { tabIsFaded } from "../../lib/tab-meta";
import { sidebarTabRows } from "../../lib/tab-rows";
import { pinFolderById } from "../../lib/pin-folders";

const props = defineProps<{ spaceId: string; savedScroll?: number; horizontal?: boolean }>();
const emit = defineEmits<{ menu: [event: MouseEvent, tab: Tab]; scroll: [id: string, top: number] }>();
const b = useBrowser(), list = ref<HTMLElement>();
const space = computed(() => b.state.spaces.find((s) => s.id === props.spaceId));
const pages = computed(() => b.state.tabs.filter((t) => t.spaceId === props.spaceId));
const agentTab = computed(() => {
  const id = b.agentActiveTab;
  return id ? pages.value.find((tab) => tab.id === id && (tab.pinned || tab.bookmarkId)) : undefined;
});
const grouped = computed(() => {
  const regular: Tab[] = [], favorites: Tab[] = [];
  for (const tab of pages.value) {
    if (tab.bookmarkId && b.favoriteById.has(tab.bookmarkId)) favorites.push(tab);
    else if (!tab.pinned) regular.push(tab);
  }
  return { regular, favorites };
});
const tabs = computed(() => grouped.value.regular);
const pins = computed<Tab[]>((previous) => shareSnapshot(previous, (b.state.pins || []).filter((f) => f.spaceId === props.spaceId)
  .map((f) => {
    const live = b.liveBookmarks.get(f.id);
    return { ...(live || { id: f.id, spaceId: props.spaceId, url: f.url, splitWith: f.splitWith, unloaded: true }), title: f.title, favicon: live?.favicon || f.favicon, pinned: true, bookmarkId: f.id };
  })));
const folders = computed(() => pinFolderById(b.state.pinLayouts?.[props.spaceId]));
const rows = computed<ReturnType<typeof sidebarTabRows>>((previous) => {
  const agentId = agentTab.value?.id;
  const outsideAgentGroup = (list: Tab[]) => agentId ? list.filter((tab) => tab.id !== agentId) : list;
  return sidebarTabRows(
    outsideAgentGroup(pins.value),
    outsideAgentGroup(tabs.value),
    outsideAgentGroup(grouped.value.favorites),
    () => b.state.activeTab,
    folders.value,
    previous,
  );
});
const trackScrollbar = useAmbientScrollbar();
function onScroll(event: Event) {
  trackScrollbar(event);
  emit("scroll", props.spaceId, list.value?.scrollTop ?? 0);
}
onMounted(() => {
  if (list.value && props.savedScroll !== undefined) list.value.scrollTop = props.savedScroll;
});
onBeforeUnmount(() => {
  if (list.value && !props.horizontal) emit("scroll", props.spaceId, list.value.scrollTop);
});

// Zigzag's Clear button: step one closes faded tabs, step two the other tabs,
// step three the tab being looked at and its split partner. This copy only
// previews the step; the host owns the actual close and its Undo batch.
const clearPlan = computed(() => {
  const current = tabs.value.find((tab) => tab.id === b.state.activeTab);
  const partner = current
    ? current.splitWith || b.state.tabs.find((tab) => tab.splitWith === current.id)?.id
    : undefined;
  const others = tabs.value.filter((tab) => tab.id !== current?.id && tab.id !== partner);
  const faded = others.filter((tab) => tabIsFaded(tab.lastActivated, b.now) && !b.audio[tab.id]);
  if (faded.length) return { ids: faded.map((tab) => tab.id), faded: true };
  if (others.length) return { ids: others.map((tab) => tab.id), faded: false };
  const ids = current
    ? [current.id, ...(partner && tabs.value.some((tab) => tab.id === partner) ? [partner] : [])]
    : [];
  return { ids, faded: false };
});
// Clear only arms after it has been visible for a moment, so brushing the tab
// list never wipes it (Zigzag rearms after each step too).
const previewing = ref(false), armed = ref(false);
let armTimer: ReturnType<typeof setTimeout> | undefined;
function arm() {
  clearTimeout(armTimer);
  armed.value = false;
  armTimer = setTimeout(() => (armed.value = true), 350);
}
/** Focus can arrive between hover and click; it must not disarm that click. */
function focusClear() {
  if (!armed.value) arm();
  previewing.value = true;
}
function disarm() {
  clearTimeout(armTimer);
  armed.value = false;
  previewing.value = false;
}
function stepClear() {
  if (!armed.value) return;
  b.send({ type: "clearStep" });
  arm();
}
// For a few seconds after a batch close the same spot offers Zigzag's Undo
// instead of Clear, so the action and its reversal live in one place.
const undoActive = computed(() => b.undoAvailable);
const doomedIds = computed(() => previewing.value && !undoActive.value ? new Set(clearPlan.value.ids) : undefined);
const clearLabel = computed(() =>
  undoActive.value ? "Undo" : clearPlan.value.faded ? "Clear Old" : "Clear",
);
watch(undoActive, (active) => {
  if (active) {
    clearTimeout(armTimer);
    armed.value = false;
    previewing.value = false;
  }
});
function enterClear() {
  if (undoActive.value) return;
  arm();
  previewing.value = true;
}
function clickClear() {
  if (undoActive.value) {
    b.undoBatch();
    disarm();
    return;
  }
  stepClear();
}
</script>

<template>
  <section ref="list" :class="horizontal ? 'horizontal-space' : 'space-list'" :data-space-id="spaceId" :aria-label="space?.name" @scroll="onScroll">
    <PinnedTabs v-if="!b.inPrivate" :space-id="spaceId" :rows="rows.pins" :agent-tab="agentTab" :doomed-ids="doomedIds" @menu="(e, t) => emit('menu', e, t)" />
    <div v-if="!horizontal" class="section-label">
      <span>Tabs</span>
      <span class="section-label-end">
        <button
          v-if="tabs.length || undoActive"
          class="clear-tabs"
          :class="{ armed: armed && !undoActive, undo: undoActive }"
          :aria-label="undoActive ? b.t('撤销刚才关闭的标签页') : b.t(clearPlan.faded ? '关闭 {count} 个旧标签页' : '关闭 {count} 个标签页', { count: clearPlan.ids.length })"
          :data-tooltip="undoActive ? b.t('撤销刚才的批量关闭（4 秒内）') : clearPlan.faded ? b.t('先关闭很久没看的标签页；再次点击关闭其余') : b.t('关闭其他标签页；再次点击关闭当前页')"
          @pointerenter="enterClear"
          @pointerleave="disarm()"
          @focus="focusClear"
          @blur="disarm()"
          @click="clickClear"
        >
          <Icon :name="undoActive ? 'history' : 'chevronDown'" :size="11" />
          {{ clearLabel }}
        </button>
        <span class="tab-count">{{ rows.tabs.length }}</span>
      </span>
    </div>
    <button v-if="!horizontal" class="new-tab" @click="b.openCommand()"><Icon name="plus" :size="16" /><span>New Tab</span><kbd v-if="b.shortcutLabel('new')">{{ b.shortcutLabel('new') }}</kbd></button>
    <TabList :rows="rows.tabs" :doomed-ids="doomedIds" :aria-label="b.t('标签页')" @menu="(e, t) => emit('menu', e, t)" />
  </section>
</template>
