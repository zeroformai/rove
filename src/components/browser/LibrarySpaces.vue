<script setup lang="ts">
import { computed, ref, watch } from "vue";
import Paintbrush from "kubai-icons-vue/icons/paintbrush";
import { useBrowser } from "../../stores/browser";
import { frameOf } from "../../lib/space-look";
import { useAmbientScrollbar } from "../../lib/ambient-scrollbar";
import { pinFolderById, PIN_FOLDER_COLORS } from "../../lib/pin-folders";
import { sidebarTabRows, type TabRow } from "../../lib/tab-rows";
import { tabDisplayTitle } from "../../lib/tab-meta";
import type { PinFolder, Space, Tab } from "../../lib/types";
import Favicon from "../common/Favicon.vue";
import Icon from "../common/Icon.vue";
import SpaceGlyph from "../common/SpaceGlyph.vue";
import PinFolderIcon from "./PinFolderIcon.vue";
import { useSpaceDrag } from "../../lib/space-drag";

const props = defineProps<{ query: string }>();
const b = useBrowser();
const board = ref<HTMLElement>();
const trackScrollbar = useAmbientScrollbar();
const { press, drag, acknowledge } = useSpaceDrag(board);
const moving = computed(() => drag.value?.phase === "moving");
const lifted = computed(() => drag.value && drag.value.phase !== "committed" ? drag.value : undefined);
const title = (tab: Tab) => tabDisplayTitle(tab, b.language) || tab.url;
const key = (row: TabRow) => row.tab.bookmarkId ?? row.tab.id;
type Entry = { id: string; row: TabRow; folderId?: string } | { id: string; folder: PinFolder };
function column(space: Space) {
  const layout = b.state.pinLayouts?.[space.id];
  const pins = (b.state.pins ?? []).filter(pin => pin.spaceId === space.id).map(pin => {
    const live = b.liveBookmarks.get(pin.id);
    return { ...(live ?? { id: pin.id, spaceId: space.id, url: pin.url, splitWith: pin.splitWith, unloaded: true }),
      title: pin.title, favicon: live?.favicon ?? pin.favicon, pinned: true, bookmarkId: pin.id };
  });
  const tabs = b.state.tabs.filter(t => t.spaceId === space.id && !t.pinned && !t.bookmarkId);
  const rows = sidebarTabRows(pins, tabs, [], () => b.state.activeTab, pinFolderById(layout));
  const pinned = new Map(rows.pins.map(row => [key(row), row]));
  const entries: Entry[] = [];
  for (const id of layout?.root ?? pinned.keys()) {
    const folder = layout?.folders.find(f => f.id === id);
    if (folder) {
      entries.push({ id, folder });
      if (!folder.collapsed) for (const child of folder.pins) {
        const row = pinned.get(child);
        if (row) entries.push({ id: child, row, folderId: id });
      }
    } else {
      const row = pinned.get(id);
      if (row) entries.push({ id, row });
    }
  }
  const regular: Entry[] = rows.tabs.map(row => ({ id: key(row), row }));
  const frame = frameOf(space, b.state.theme, false);
  return { space, lists: [entries, regular], dark: (frame.theme ?? b.state.theme) === 'dark',
    style: { background: frame.background || undefined, '--grain': frame.grain * .18 } };
}
const saved = computed(() => b.state.spaces.filter(s => s.name.toLowerCase().includes(props.query.trim().toLowerCase())).map(column));
// Change only the projected order until release. Keep it through unrelated
// native updates until the host confirms the new slot.
const columns = computed(() => {
  const current = drag.value, drop = current?.drop;
  if (!current || !drop) return saved.value;
  const cards = saved.value.slice();
  const from = cards.findIndex(card => card.space.id === current.space);
  if (from < 0) return cards;
  if (!current.row) {
    cards.splice(drop.index, 0, ...cards.splice(from, 1));
    return cards;
  }
  const source = current.row.tab.bookmarkId ? 0 : 1;
  const target = drop.pinned ? 0 : 1;
  const at = cards[from].lists[source].findIndex(item => item.id === current.key);
  const to = cards.findIndex(card => card.space.id === drop.spaceId);
  if (at < 0 || to < 0) return cards;
  for (const i of new Set([from, to])) {
    const lists = cards[i].lists.map(list => list.slice());
    cards[i] = { ...cards[i], lists };
  }
  const [entry] = cards[from].lists[source].splice(at, 1);
  if ("row" in entry) cards[to].lists[target].splice(drop.index, 0, { ...entry, folderId: drop.folderId });
  return cards;
});
watch([saved, drag], ([cards, current]) => {
  if (current?.phase !== "committed" || !current.drop) return;
  const { spaceId, index, folderId } = current.drop;
  const at = cards.findIndex(card => card.space.id === spaceId);
  if (!current.row) {
    if (at === index) acknowledge();
  } else if (current.drop.pinned !== !!current.row.tab.bookmarkId) {
    // Crossing the divider replaces the tab key with a bookmark key or vice versa.
    if (current.drop.pinned ? b.state.tabs.some(t => t.id === current.key && t.bookmarkId)
      : !b.state.pins?.some(pin => pin.id === current.key)) acknowledge();
  } else {
    const entry = cards[at]?.lists[current.row.tab.bookmarkId ? 0 : 1][index];
    if (entry?.id === current.key && "row" in entry && entry.folderId === folderId) acknowledge();
    else if (folderId && b.state.pinLayouts?.[spaceId]?.folders.some(f => f.collapsed && f.id === folderId && f.pins.includes(current.key))) acknowledge();
  }
});
const menu = ref<string>();
function moveSpace(id: string, step: number) {
  const spaces = b.state.spaces;
  const target = spaces[spaces.findIndex(space => space.id === id) + step];
  if (target) b.send({ type: "spaceReorder", id, before: target.id, after: step > 0 });
  menu.value = undefined;
}
function dismissMenu(event: FocusEvent) {
  if (!(event.currentTarget as HTMLElement).contains(event.relatedTarget as Node | null)) menu.value = undefined;
}
watch(() => props.query, () => board.value?.scrollTo(0, 0), { flush: 'post' });
function select(id: string, row?: TabRow) {
  b.libraryOpen = false;
  const first = row?.panes?.[0] ?? row?.tab;
  b.send({ type: !first ? 'space' : first.bookmarkId ? 'bookmarkOpen' : 'activate', id: first?.bookmarkId ?? first?.id ?? id });
}
// The editor reads the active Space when it mounts. Wait for the host to switch.
const editing = ref<string>();
function edit(id: string) {
  if (id === b.space.id) b.toggleSpaceEditor(id);
  else {
    editing.value = id;
    b.send({ type: 'space', id });
  }
}
watch(() => b.space.id, id => {
  if (b.libraryOpen && editing.value === id) b.toggleSpaceEditor(id);
  editing.value = undefined;
});
function settings() {
  b.libraryOpen = false;
  b.openSettings('spaces');
}
function scroll(event: WheelEvent) {
  const el = board.value!;
  if (event.ctrlKey || event.shiftKey || event.deltaX || el.scrollWidth <= el.clientWidth) return;
  const list = (event.target as HTMLElement).closest('.space-pages');
  if (list && list.scrollHeight > list.clientHeight) return;
  event.preventDefault();
  el.scrollLeft += event.deltaY;
}
</script>

<template>
  <div class="space-board ambient-scrollbar" ref="board" :class="{ dragging: moving }" @wheel="scroll" @scroll.capture="trackScrollbar" @dragstart.prevent>
    <TransitionGroup :css="false" :move-class="moving && !drag?.row ? 'tab-move' : 'tab-drop-static'">
    <section v-for="{ space, lists, dark, style } in columns" :key="space.id" :data-space="space.id"
      :data-color="space.color" :style="style" :class="{ dark, 'space-source': lifted && !lifted.row && lifted.key === space.id }" class="space-column" :aria-label="space.name">
      <header>
        <button class="space-title" :aria-current="space.id === b.space.id" @click="select(space.id)">
          <SpaceGlyph v-if="space.icon" :icon="space.icon" :size="17" /><span>{{ space.name }}</span>
        </button>
        <button :aria-label="b.t('{name} · 编辑空间', { name: space.name })" :data-tooltip="b.t('编辑工作区')" @click="edit(space.id)">
          <Paintbrush :size="17" trigger="none" aria-hidden="true" />
        </button>
      </header>
      <div class="space-pages ambient-scrollbar">
        <TransitionGroup v-for="(entries, index) in lists" :key="index" tag="div" :css="false"
          :move-class="moving && drag?.row ? 'tab-move' : 'tab-drop-static'" :class="index ? 'space-tabs' : 'space-pins'">
          <template v-for="item in entries" :key="item.id">
            <button v-if="'folder' in item" class="space-folder pin-folder-toggle" :data-folder="item.id"
              :class="{ 'space-folder-target': lifted?.drop?.intoFolder === item.id }"
              :aria-expanded="!item.folder.collapsed"
              @click="b.send({ type: 'pinFolderCollapse', id: item.id, spaceId: space.id, collapsed: !item.folder.collapsed })">
              <PinFolderIcon :style="{ '--folder-color': item.folder.color && item.folder.color !== 'default' ? PIN_FOLDER_COLORS[item.folder.color].fill : undefined }" />
              <span>{{ item.folder.name }}</span>
            </button>
            <button v-else class="space-tab" :data-page="item.id" :data-parent="item.folderId"
              :class="{ 'space-source': lifted?.row && lifted.key === item.id,
                'space-gap': lifted?.row && lifted.key === item.id && (lifted.space !== space.id || !!lifted.row.tab.bookmarkId !== (index === 0)) }"
              :data-tooltip="(item.row.panes ?? [item.row.tab]).map(title).join('  |  ')"
              @pointerdown="press($event, space.id, item.row)" @click="select(item.id, item.row)">
              <span class="space-pane" v-for="tab in item.row.panes ?? [item.row.tab]" :key="tab.id">
                <Favicon :url="tab.url" :favicon="tab.favicon" /><span>{{ title(tab) }}</span>
              </span>
            </button>
          </template>
        </TransitionGroup>
      </div>
      <footer>
        <button class="space-grip" :aria-label="b.t('拖动{item}排序', { item: space.name })" :data-tooltip="b.t('拖动工作区调整顺序。')"
          @pointerdown="press($event, space.id)" @keydown.left.prevent="moveSpace(space.id, -1)" @keydown.right.prevent="moveSpace(space.id, 1)">
          <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M8 2v12M2 8h12M6 4l2-2 2 2M6 12l2 2 2-2M4 6 2 8l2 2M12 6l2 2-2 2"/>
          </svg>
        </button>
        <div class="space-options" @focusout="dismissMenu" @keydown.esc.prevent.stop="menu = undefined">
          <button :aria-label="b.t('工作区 {name}', { name: space.name })" :aria-expanded="menu === space.id"
            @click="menu = menu === space.id ? undefined : space.id"><Icon name="more" :size="17" /></button>
          <div v-if="menu === space.id" class="space-actions">
            <button @click="edit(space.id)"><Paintbrush :size="15" trigger="none" />{{ b.t('编辑工作区') }}</button>
            <button :disabled="b.state.spaces[0]?.id === space.id" @click="moveSpace(space.id, -1)">
              <Icon name="arrowLeft" />{{ b.t('前移{item}', { item: space.name }) }}
            </button>
            <button :disabled="b.state.spaces.at(-1)?.id === space.id" @click="moveSpace(space.id, 1)">
              <Icon name="arrow" />{{ b.t('后移{item}', { item: space.name }) }}
            </button>
            <button @click="settings"><Icon name="settings" />{{ b.t('工作区与外观') }}</button>
          </div>
        </div>
      </footer>
    </section>
    </TransitionGroup>
    <p v-if="!columns.length">{{ b.t('没有匹配的结果') }}</p>
    <button class="space-add" :aria-label="b.t('新建 Space')" :data-tooltip="b.t('新建 Space')" @click="b.openSpaceCreation()">
      <Icon name="plus" :size="17" />
    </button>
  </div>
</template>

<style scoped src="../../styles/library-spaces.css"></style>
