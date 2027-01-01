<script setup lang="ts">
import { computed } from "vue";
import { useBrowser } from "../../stores/browser";
import type { Tab } from "../../lib/types";
import { samePinnedUrl } from "../../lib/bookmarks";
import { isSettingsUrl } from "../../lib/settings";
import { isHistoryUrl } from "../../lib/address";
import { tabDisplayTitle, tabFreshness } from "../../lib/tab-meta";
import Favicon from "../common/Favicon.vue";
import Icon from "../common/Icon.vue";

const props = defineProps<{ tab: Tab; panes?: [Tab, Tab]; doomedIds?: ReadonlySet<string> }>();
const emit = defineEmits<{ menu: [event: MouseEvent, tab: Tab] }>();
const b = useBrowser();
const primary = computed(() => props.panes?.[0] ?? props.tab);
const previewed = computed(() => b.previewTarget === (props.tab.bookmarkId || props.tab.id));
const labels = computed(() => (props.panes ?? [props.tab]).map((tab) => {
  const sleeping = Boolean(b.asleep[tab.id]);
  const bookmark = tab.bookmarkId && b.savedBookmarks.get(tab.bookmarkId);
  const away = Boolean(bookmark && !tab.unloaded && !samePinnedUrl(bookmark.url, tab.url));
  return {
    tab,
    away,
    closeLabel: away ? b.t("返回固定网址") : tab.bookmarkId ? b.t("卸载") : b.t("关闭"),
    title: tabDisplayTitle(tab, b.language),
    tooltip: [sleeping && b.t("已休眠以节省内存"), tab.url !== "era://newtab" && tab.url].filter(Boolean).join(" · "),
    sleeping,
    audio: Boolean(b.audio[tab.id] || tab.muted),
    permission: b.permissionTabs.has(tab.id),
    doomed: props.doomedIds?.has(tab.id),
    fade: tabFreshness(tab.lastActivated, b.now),
  };
}));
const selected = computed(() => labels.value.some(({ tab }) => tab.id === b.state.activeTab));
const sleeping = computed(() => labels.value.some((label) => label.sleeping));
const title = computed(() => labels.value.map((label) => label.title).join(" / "));
const rowTitle = computed(() => props.panes
  ? labels.value.map(({ title, tooltip }) => tooltip ? `${title} · ${tooltip}` : title).join("\n")
  : labels.value[0].tooltip || undefined);
function unload(tab: Tab) {
  b.send(tab.bookmarkId ? { type: "bookmarkUnload", id: tab.bookmarkId } : { type: "close", id: tab.id });
}
function close({ tab, away }: { tab: Tab; away: boolean }) {
  if (away) b.send({ type: "bookmarkReset", id: tab.bookmarkId });
  else unload(tab);
}
function activate() {
  const tab = primary.value;
  if (tab.bookmarkId && (!props.panes || tab.unloaded)) b.send({ type: "bookmarkOpen", id: tab.bookmarkId });
  else b.send({ type: "activate", id: tab.id });
}
</script>

<template>
  <div
    class="tab-row"
    :data-tab-id="tab.id"
    :data-bookmark-id="tab.bookmarkId"
    :data-sleeping="sleeping || undefined"
    :class="{
      selected,
      'tab-row-split': panes,
      unloaded: primary.unloaded,
      sleeping,
      doomed: labels.every((label) => label.doomed),
    }"
    role="tab"
    :aria-label="`${panes ? b.t('分屏：{name}', { name: title }) : title}${labels.some((label) => label.permission) ? b.t('，有权限请求') : ''}`"
    :aria-selected="selected"
    :tabindex="selected ? 0 : -1"
    :data-tooltip="previewed ? undefined : rowTitle"
    :aria-describedby="previewed ? 'tab-hover-preview' : undefined"
    @mousedown.middle.prevent
    @auxclick.middle.prevent.stop="unload(primary)"
    @click="activate"
    @keydown.enter.self.prevent="activate"
    @contextmenu.prevent="emit('menu', $event, primary)"
  >
    <div class="tab-surface">
      <span
        v-for="label in labels"
        :key="label.tab.bookmarkId || label.tab.id"
        class="tab-label"
        :class="{ sleeping: label.sleeping, loading: label.tab.loading, unloaded: label.tab.unloaded, doomed: label.doomed }"
        :style="{ '--tab-freshness': label.fade }"
        @auxclick.middle.prevent.stop="unload(label.tab)"
        @contextmenu.prevent.stop="emit('menu', $event, label.tab)"
      >
        <span class="tab-picture">
          <Icon v-if="isSettingsUrl(label.tab.url)" name="settings" />
          <Icon v-else-if="isHistoryUrl(label.tab.url)" name="history" />
          <Favicon v-else :url="label.tab.url" :favicon="label.tab.favicon" />
        </span>
        <span class="tab-title">{{ label.title }}</span>
        <span v-if="label.tab.id === b.agentActiveTab" class="agent-badge">Agent</span>
        <span v-if="label.permission" class="tab-permission-dot" :data-tooltip="b.t('有权限请求')" aria-hidden="true" />
        <button
          v-if="label.audio"
          class="tab-audio"
          :class="{ muted: label.tab.muted }"
          :aria-label="`${label.tab.muted ? b.t('取消静音') : b.t('静音')} ${label.title}`"
          :data-tooltip="label.tab.muted ? b.t('取消静音标签页') : b.t('静音标签页')"
          @click.stop="b.toggleMute(label.tab)"
        >
          <Icon :name="label.tab.muted ? 'speakerMuted' : 'speaker'" :size="12" />
        </button>
        <button
          class="tab-close"
          :aria-label="`${label.closeLabel} ${label.title}`"
          :data-tooltip="label.away ? label.closeLabel : label.tab.bookmarkId ? b.t('卸载网页（保留固定项）') : undefined"
          :disabled="label.tab.unloaded"
          @click.stop="close(label)"
        >
          <Icon :name="label.away ? 'back' : 'close'" :size="panes ? 16 : 11" />
        </button>
      </span>
    </div>
  </div>
</template>

<style scoped>
.agent-badge {
  display: inline-flex;
  align-items: center;
  flex: none;
  gap: 4px;
  padding: 0 6px;
  color: white;
  background: #007aff;
  border-radius: 6px;
  font: 500 12px/20px "Segoe UI", sans-serif;
}
.agent-badge::before {
  content: "";
  width: 8px;
  height: 8px;
  border: 2px dotted currentColor;
  border-radius: 50%;
}
@media (prefers-reduced-motion: no-preference) {
  :root:not([data-reduce-motion="true"]) .agent-badge::before { animation: agent-spin 1.8s linear infinite; }
}
@keyframes agent-spin { to { transform: rotate(360deg); } }
.tab-permission-dot { flex: 0 0 6px; height: 6px; border-radius: 50%; background: var(--accent); }
</style>
