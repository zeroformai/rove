<script setup lang="ts">
import { computed, nextTick, onMounted, onScopeDispose, ref, watch } from "vue";
import Archive from "kubai-icons-vue/icons/archive";
import Copy from "kubai-icons-vue/icons/copy";
import Heart from "kubai-icons-vue/icons/heart";
import Images from "kubai-icons-vue/icons/images";
import Paintbrush from "kubai-icons-vue/icons/paintbrush";
import Route from "kubai-icons-vue/icons/route";
import { useBrowser } from "../../stores/browser";
import { host } from "../../lib/address";
import { useAmbientScrollbar } from "../../lib/ambient-scrollbar";
import { downloadStatus, downloadType, formatBytes } from "../../lib/downloads";
import { tabDisplayTitle } from "../../lib/tab-meta";
import type { DownloadItem } from "../../lib/types";
import { historyBounds, type HistoryPeriod } from "../../lib/history";
import Favicon from "../common/Favicon.vue";
import Icon from "../common/Icon.vue";
import DownloadFileIcon from "./DownloadFileIcon.vue";
import LibraryHistory from "./LibraryHistory.vue";
import LibrarySpaces from "./LibrarySpaces.vue";

const b = useBrowser();
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
const sections = {
  tabs: { title: "标签页", icon: Route, search: "搜索全部标签页" },
  media: { title: "媒体", icon: Images, search: "搜索媒体" },
  downloads: { title: "下载", icon: null, search: "搜索下载" },
  extensions: { title: "扩展", icon: Paintbrush, search: "搜索扩展" },
  spaces: { title: "工作区", icon: Copy, search: "搜索工作区" },
  history: { title: "历史记录", icon: Archive, search: "搜索历史记录" },
  favorites: { title: "常用网站", icon: Heart, search: "搜索常用网站" },
};
type Section = keyof typeof sections;
const sectionOrder = Object.keys(sections) as Section[];
const navigation = sectionOrder.filter(key =>
  b.inPrivate ? key === "tabs" || key === "media" || key === "downloads" : key !== "favorites");
const active = ref<Section>(b.inPrivate ? "tabs" : "history");
// Drive Kubai's two poses from activation, independent of pointer hover and selection.
type RailIcon = Section | "back" | "edit";
const playing = ref<RailIcon>();
let iconTimer: number;
function playIcon(key: RailIcon) {
  clearTimeout(iconTimer);
  const replay = playing.value === key;
  playing.value = undefined;
  if (b.settings.reduceMotion || !b.animationOn("press") || reducedMotion.matches) return;
  const start = () => {
    playing.value = key;
    iconTimer = window.setTimeout(() => { playing.value = undefined; }, 360);
  };
  // Let a second click move back toward rest before playing the same action again.
  if (replay) iconTimer = window.setTimeout(start, 100);
  else start();
}
onScopeDispose(() => clearTimeout(iconTimer));

const search = ref<HTMLInputElement>();
const list = ref<HTMLElement>();
const trackScrollbar = useAmbientScrollbar();
const query = ref("");
const filterOpen = ref(false);
const done = ref<HTMLButtonElement>();
const selected = ref<string[]>([]);
const openFilterGroups = ref<string[]>([]);
const media = { image: "图片", video: "视频", audio: "音频" };
const periods = { today: "今天", week: "本周", month: "本月" };
const downloadStates = { finished: "已完成", inProgress: "正在下载", paused: "已暂停" };
type FilterGroup = { title: string; options: Record<string, string>; multiple?: boolean };
const filters = computed((): { title: string; groups: FilterGroup[] } | undefined => {
  switch (active.value) {
    case "history": return { title: "筛选历史记录", groups: [{ title: "访问时间", options: periods }] };
    case "media": return { title: "筛选媒体", groups: [{ title: "媒体类型", options: media, multiple: true }] };
    case "downloads": {
      const groups: FilterGroup[] = [
        { title: "文件类型", options: { ...media, document: "文档", archive: "压缩包", app: "应用" }, multiple: true },
        { title: "下载时间", options: periods },
      ];
      if (selected.value.some(key => key in downloadStates) || b.downloads.some(d => d.state !== "finished"))
        groups.push({ title: "下载状态", options: downloadStates });
      return { title: "筛选下载", groups };
    }
    case "extensions": return { title: "筛选扩展", groups: [{ title: "扩展状态", options: { on: "已启用", off: "已停用" } }] };
  }
});
const period = computed(() => selected.value.find((key): key is HistoryPeriod => key in periods) ?? null);
const fileTypes = computed(() => selected.value.filter(key => !(key in periods || key in downloadStates)));
function toggleFilter(group: FilterGroup, value: string) {
  const remaining = selected.value.filter(key => group.multiple ? key !== value : !(key in group.options));
  if (!selected.value.includes(value)) remaining.push(value);
  selected.value = remaining;
}
async function showFilters(open: boolean) {
  if (open && filters.value) openFilterGroups.value = filters.value.groups.slice(0, 1).map(group => group.title);
  filterOpen.value = open;
  await nextTick();
  (open ? done.value : search.value)?.focus({ preventScroll: true });
}
function toggleFilterGroup(title: string) {
  openFilterGroups.value = openFilterGroups.value.includes(title) ? [] : [title];
}
watch(filterOpen, (open, _, cleanup) => {
  if (!open) return;
  // Removing the last selected option can leave focus on the document.
  function escape(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.defaultPrevented) return;
    event.preventDefault();
    void showFilters(false);
  }
  window.addEventListener("keydown", escape, true);
  cleanup(() => window.removeEventListener("keydown", escape, true));
});
const movingDown = ref(false);
function retireCategory(element: Element) {
  (element as HTMLElement).inert = true;
  element.setAttribute("aria-hidden", "true");
}
watch(active, async (section, previous) => {
  b.librarySpaces = section === "spaces";
  movingDown.value = sectionOrder.indexOf(section) > sectionOrder.indexOf(previous);
  query.value = "";
  selected.value = [];
  filterOpen.value = false;
  if (section === "media") {
    b.send({ type: "thumbnails" });
    if (b.native && !b.linux) b.send({ type: "downloadThumbnails" });
  }
  if (section === "extensions") b.send({ type: "extensionsList" });
  await nextTick();
  search.value?.focus({ preventScroll: true });
});
watch([query, selected], () => list.value?.scrollTo({ top: 0, left: 0, behavior: "instant" }), { flush: "post" });
onMounted(() => search.value?.focus({ preventScroll: true }));

function matches(...fields: string[]) {
  return fields.join(" ").toLowerCase().includes(query.value.trim().toLowerCase());
}
const tabs = computed(() => b.state.tabs.filter(t => matches(tabDisplayTitle(t, b.language), t.url)));
const favorites = computed(() => b.state.favorites.filter(f => matches(f.title, f.url)));
const extensions = computed(() => b.extensions.items?.filter(e =>
  (!selected.value.length || e.enabled === selected.value.includes("on")) && matches(e.name)) ?? []);
const downloads = computed(() => {
  const { since, until } = historyBounds(period.value);
  const state = selected.value.find(key => key in downloadStates);
  return b.downloads.filter(d => {
    const time = d.finished ?? d.started;
    return (!state || d.state === state) && (since === undefined || time >= since) && (until === undefined || time < until)
      && (!fileTypes.value.length || fileTypes.value.includes(downloadType(d.filename) ?? "")) && matches(d.filename, d.url);
  });
});
function subtitle(item: DownloadItem) {
  if (item.state !== "finished" || item.exists === false) return downloadStatus(item, b.language);
  const time = new Date((item.finished ?? item.started) * 1000);
  return [formatBytes(item.total || item.received), host(item.url),
    time.toLocaleTimeString(b.language, { hour: "numeric", minute: "2-digit" })].filter(Boolean).join(" — ");
}
const mediaFiles = computed(() => b.downloads.filter(d => {
  const type = downloadType(d.filename);
  return type && type in media && (!selected.value.length || selected.value.includes(type)) && d.state === "finished"
    && d.exists !== false && matches(d.filename, d.url);
}));
const mediaTabs = computed(() => b.nowPlayingCards.filter(t =>
  (!selected.value.length || selected.value.includes(b.nowPlayingDetails.get(t.id)?.playback?.pictureInPicture ? "video" : "audio"))
  && matches(t.title, t.url)));
function select(type: "space" | "activate" | "bookmarkOpen", id: string) {
  b.libraryOpen = false;
  b.send({ type, id });
}
</script>

<template>
  <aside class="library-panel" :class="{ spaces: active === 'spaces' }" :aria-label="b.t('资料库')" @scroll.capture="trackScrollbar">
    <div class="library-rail">
      <div class="library-nav-scroll ambient-scrollbar">
        <nav :aria-label="b.t('资料库')">
          <span v-if="active !== 'favorites'" class="library-selection" aria-hidden="true"
            :style="{ '--index': navigation.indexOf(active) }" />
          <button v-for="key in navigation" :key="key" :aria-pressed="active === key" @click="active = key; playIcon(key)">
            <component v-if="sections[key].icon" :is="sections[key].icon" :size="30" trigger="none" :hover="playing === key" aria-hidden="true" />
            <svg v-else width="26" height="26" viewBox="0 0 26 26" fill="none" stroke="currentColor"
              stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <circle cx="13" cy="13" r="10.5"/>
              <path class="download-arrow" :class="{ playing: playing === 'downloads' }" d="M13 8.5v9m-3.5-3.6 3.5 3.6 3.5-3.6"/>
            </svg>
            {{ b.t(sections[key].title) }}
          </button>
        </nav>
      </div>
      <footer>
        <button :aria-label="b.t('返回')" :data-tooltip="b.t('返回')" @click="playIcon('back'); b.libraryOpen = false">
          <Icon name="arrowLeft" :size="18" class="library-back" :class="{ playing: playing === 'back' }" />
        </button>
        <template v-if="!b.inPrivate">
          <button :aria-label="b.t('编辑工作区')" :data-tooltip="b.t('编辑工作区')" @click="playIcon('edit'); b.toggleSpaceEditor(b.space.id)">
            <Paintbrush :size="17" trigger="none" :hover="playing === 'edit'" aria-hidden="true" />
          </button>
          <button :aria-label="b.t('常用网站')" :data-tooltip="b.t('常用网站')" :aria-pressed="active === 'favorites'" @click="active = 'favorites'; playIcon('favorites')">
            <svg class="library-heart" :class="{ playing: playing === 'favorites' }" width="16" height="16" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
              <path fill-rule="evenodd" d="M8 1a7 7 0 1 0 0 14A7 7 0 1 0 8 1Zm0 10.5C.8 7.2 6 3 8 6c2-3 7.2 1.2 0 5.5Z"/>
            </svg>
          </button>
        </template>
      </footer>
    </div>
    <div class="library-content">
      <Transition name="category" :css="!b.settings.reduceMotion && !reducedMotion.matches && b.animationOn('navigation')"
        :enter-from-class="movingDown ? 'category-above' : 'category-below'"
        :leave-to-class="movingDown ? 'category-below' : 'category-above'"
        @before-leave="retireCategory">
        <div :key="active" class="library-category" :class="{ 'spaces-category': active === 'spaces' }">
          <Transition name="filters-panel" mode="out-in" :css="!b.settings.reduceMotion && !reducedMotion.matches && b.animationOn('navigation')">
          <div v-if="filterOpen && filters" key="filters" class="library-filters ambient-scrollbar">
            <header>
              <strong>{{ b.t(filters.title) }}…</strong>
              <button v-if="selected.length" class="clear-filters" @click="selected = []">{{ b.t('清除筛选') }}</button>
              <button ref="done" @click="showFilters(false)">{{ b.t('完成') }}</button>
            </header>
            <section v-for="group in filters.groups" :key="group.title" class="library-filter-group">
              <button class="library-filter-group-title" :aria-expanded="openFilterGroups.includes(group.title)"
                @click="toggleFilterGroup(group.title)">{{ b.t(group.title) }}<Icon name="chevronDown" :size="15" /></button>
              <Transition name="filter-accordion" :css="!b.settings.reduceMotion && !reducedMotion.matches && b.animationOn('navigation')">
                <div v-if="openFilterGroups.includes(group.title)" class="library-filter-options" role="group" :aria-label="b.t(group.title)">
                  <button v-for="(label, key) in group.options" :key="key" :aria-pressed="selected.includes(key)"
                    @click="toggleFilter(group, key)">{{ b.t(label) }}</button>
                </div>
              </Transition>
            </section>
          </div>
          <div v-else key="tools" class="library-tools">
            <label>
              <Icon name="search" :size="16" />
              <input ref="search" type="search" :aria-label="b.t(sections[active].search)"
                :placeholder="b.t(sections[active].search) + '…'" v-model="query" />
            </label>
            <button v-if="filters" class="library-filter" :class="{ filtered: selected.length }" @click="showFilters(true)">
              <Icon name="filter" :size="16" />{{ b.t('筛选') }}<span v-if="selected.length">{{ selected.length }}</span>
            </button>
          </div>
          </Transition>
          <LibrarySpaces v-if="active === 'spaces'" :query="query" />
          <div v-else ref="list" class="library-list ambient-scrollbar">
            <LibraryHistory v-if="active === 'history'" :query="query" :period="period" />
            <template v-else-if="active === 'downloads'">
              <button v-for="d in downloads" :key="d.id" class="library-row" :data-tooltip="d.path"
                @click="d.state === 'finished' && d.exists !== false ? b.downloadAction('reveal', d.id) : b.toggleDownloads(true)">
                <DownloadFileIcon :filename="d.filename" />
                <span>{{ d.filename }}<small>{{ subtitle(d) }}</small></span>
              </button>
              <p v-if="!downloads.length">{{ b.t(query || selected.length ? '未找到匹配的下载' : '暂无下载') }}</p>
            </template>
            <template v-else-if="active === 'media'">
              <div class="library-grid">
                <button v-for="tab in mediaTabs" :key="tab.id" :data-tooltip="tab.title" :aria-label="tab.title" @click="select('activate', tab.id)">
                  <img v-if="b.thumbnails[tab.id]" :src="b.thumbnails[tab.id]" alt="" />
                  <span v-else>{{ tab.title }}</span>
                  <i><Icon name="play" /></i>
                </button>
                <button v-for="d in mediaFiles" :key="d.id" :data-tooltip="d.filename" :aria-label="d.filename" @click="b.downloadAction('open', d.id)">
                  <img v-if="b.downloadThumbnails[d.id]" :src="b.downloadThumbnails[d.id]" alt="" loading="lazy" />
                  <template v-else>
                    <DownloadFileIcon :filename="d.filename" /><span>{{ d.filename }}</span>
                  </template>
                </button>
              </div>
              <p v-if="!mediaFiles.length && !mediaTabs.length">{{ b.t(query || selected.length ? '没有匹配的结果' : '播放中的标签页和下载的媒体会显示在这里。') }}</p>
            </template>
            <template v-else-if="active === 'tabs'">
              <button class="library-row" @click="b.deskOpen = true"><Icon name="grid" />{{ b.t('全部标签页') }}</button>
              <button v-for="tab in tabs" :key="tab.id" class="library-row" @click="select('activate', tab.id)">
                <Favicon :url="tab.url" :favicon="tab.favicon" />
                <span>{{ tabDisplayTitle(tab, b.language) }}<small>{{ tab.url }}</small></span>
              </button>
              <p v-if="!tabs.length">{{ b.t('没有匹配的标签页') }}</p>
            </template>
            <template v-else-if="active === 'extensions'">
              <button v-for="item in extensions" :key="item.id" class="library-row" @click="b.openSettings('extensions')">
                <img v-if="item.icon" width="18" height="18" :src="item.icon" alt="" />
                <Icon v-else name="settings" />
                <span>{{ item.name }}<small>{{ item.version }} · {{ b.t(item.enabled ? '已启用' : '已停用') }}</small></span>
              </button>
              <button class="library-row" @click="b.openSettings('extensions')"><Icon name="settings" />{{ b.t('管理扩展') }}</button>
            </template>
            <template v-else>
              <button v-for="site in favorites" :key="site.id" class="library-row" @click="select('bookmarkOpen', site.id)">
                <Favicon :url="site.url" :favicon="site.favicon" /><span>{{ site.title }}<small>{{ site.url }}</small></span>
              </button>
              <p v-if="!favorites.length">{{ b.t(query ? '没有匹配的结果' : '暂时没有常用网站') }}</p>
            </template>
          </div>
        </div>
      </Transition>
    </div>
  </aside>
</template>

<style scoped src="../../styles/library.css"></style>
