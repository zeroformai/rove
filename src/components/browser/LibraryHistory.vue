<script setup lang="ts">
import { computed, ref, shallowRef, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import { historyBounds, type HistoryCursor, type HistoryPeriod, type HistoryVisit } from "../../lib/history";
import { host } from "../../lib/address";
import { siteLogos } from "../../lib/site-logos";
import Favicon from "../common/Favicon.vue";
import Icon from "../common/Icon.vue";

const props = defineProps<{ query: string; period: HistoryPeriod | null }>();
const b = useBrowser();
const entries = shallowRef<HistoryVisit[]>([]);
const cursor = ref<HistoryCursor | null>(null);
const loading = ref(false);
const failed = ref(false);
let ticket = "";

function request() {
  loading.value = true;
  failed.value = false;
  ticket = crypto.randomUUID();
  b.send({ type: "historyPage", ticket, query: props.query.trim(), sort: "date",
    before: cursor.value ?? undefined, ...historyBounds(props.period) });
}
watch([() => props.query, () => props.period, () => b.historyVersion], ([query], previous, cleanup) => {
  ticket = "";
  entries.value = [];
  cursor.value = null;
  failed.value = false;
  loading.value = true;
  const timer = setTimeout(request, query && query !== previous?.[0] ? 140 : 0);
  cleanup(() => clearTimeout(timer));
}, { immediate: true });
watch(() => b.historyReply, reply => {
  if (reply?.requestId !== ticket) return;
  loading.value = false;
  failed.value = !reply.page;
  if (!reply.page) return;
  entries.value = entries.value.concat(reply.page.entries);
  cursor.value = reply.page.next;
});

// Use only cached site icons. Browsing history must not contact past sites.
const icons = computed(() => {
  const cache = new Map(siteLogos);
  for (const site of [...b.state.tabs, ...b.state.closed, ...b.state.favorites, ...(b.state.pins ?? [])]) {
    if (site.favicon?.startsWith("data:image/")) cache.set(host(site.url), site.favicon);
  }
  return cache;
});
const days = computed(() => {
  const groups = new Map<string, HistoryVisit[]>();
  const today = new Date(), yesterday = new Date();
  yesterday.setDate(today.getDate() - 1);
  const format = new Intl.DateTimeFormat(b.language, { day: "numeric", month: "short", year: "numeric" });
  for (const item of entries.value) {
    const date = new Date(item.visited * 1000);
    const day = date.toDateString() === today.toDateString() ? b.t("今天")
      : date.toDateString() === yesterday.toDateString() ? b.t("昨天") : format.format(date);
    if (!groups.has(day)) groups.set(day, []);
    groups.get(day)!.push(item);
  }
  return groups;
});
function open(url: string) {
  b.libraryOpen = false;
  b.send({ type: "new", url });
}
</script>

<template>
  <section v-for="[day, visits] in days" :key="day">
    <h3>{{ day }}</h3>
    <button v-for="visit in visits" :key="visit.url" class="library-row" @click="open(visit.url)">
      <Favicon v-if="icons.has(host(visit.url))" :url="visit.url" :favicon="icons.get(host(visit.url))" />
      <Icon v-else name="globe" :size="16" />
      <span>{{ visit.title || host(visit.url) }}<small :data-tooltip="visit.url" data-tooltip-overflow>{{ visit.url.replace(/^https?:\/\//, '') }}</small></span>
    </button>
  </section>
  <p v-if="failed" role="status">{{ b.t("无法读取历史记录，请重试。") }}</p>
  <p v-else-if="!loading && !entries.length" role="status">
    {{ b.t(query || period ? "没有匹配的历史记录" : "访问过的网页会显示在这里。") }}
  </p>
  <button v-if="cursor" class="library-row" :disabled="loading" @click="request">{{ b.t("加载更多历史记录") }}</button>
</template>

<style scoped>
h3 { margin: 8px 6px 5px; font-size: 13px; color: var(--quiet); }
section + section { margin-top: 15px; }
</style>
